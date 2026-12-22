use crate::{
    Photo, decode,
    disk::{Cache, Key},
    egui, render,
};
use image::RgbaImage;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::Instant,
};

pub const DEFAULT_MIB: usize = 64;

// Only use on dedicated workers which never become foreground decoders.
// Windows background mode lowers I/O priority in addition to scheduling priority.
pub fn background_io() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        // The pseudo-handle always refers to this worker and needs no close.
        // Failure leaves normal scheduling in place.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
    }
}

// Keep fast cache hits serial. Two consecutive slow reads permit overlap,
// and two fast reads withdraw it. One outlier shouldn't shift the policy.
fn next_overlap(previous: u64, source: usize, millis: u128) -> u64 {
    match (source, millis) {
        (2, _) => 3,
        (1, 16..) => (previous + 1).min(3),
        (1, ..=9) => previous.saturating_sub(1),
        _ => previous,
    }
}
pub type Cancel = Arc<AtomicBool>;
pub fn stop(token: &Cancel) {
    token.store(true, Ordering::Relaxed)
}
pub fn cancelled(token: &Cancel) -> bool {
    token.load(Ordering::Relaxed)
}
#[derive(Default)]
struct Hot {
    entries: VecDeque<(Key, Photo)>,
    bytes: usize,
    limit: usize,
}
impl Hot {
    fn get(&mut self, key: &Key) -> Option<Photo> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        let hit = self.entries.remove(i)?;
        let p = hit.1.clone();
        self.entries.push_front(hit);
        Some(p)
    }
    fn put(&mut self, k: Key, p: &Photo) {
        if p.img.len() > self.limit {
            return;
        }
        if self.get(&k).is_some() {
            return;
        }
        self.bytes += p.img.len();
        // The tile is for the foreground only. Cloning the full Photo here
        // would duplicate up to 147 KiB before immediately dropping it.
        self.entries.push_front((
            k,
            Photo {
                img: p.img.clone(),
                detail: p.detail.clone(),
                metadata: p.metadata.clone(),
                dims: p.dims.clone(),
                thumb: None,
            },
        ));
        self.trim()
    }
    fn trim(&mut self) {
        while self.bytes > self.limit || self.entries.len() > 64 {
            if let Some((_, p)) = self.entries.pop_back() {
                self.bytes -= p.img.len()
            } else {
                break;
            }
        }
    }
}

struct Write {
    key: Key,
    img: Arc<RgbaImage>,
    thumb: Option<RgbaImage>,
    meta: String,
    dimensions: String,
    epoch: u64,
}
// Absorb short bursts without retaining multiple full-size Review images.
// The old single waiting slot already allowed one 2560×2560 RGBA buffer.
const WAITING_BYTES: usize = 2560 * 2560 * 4;

impl Write {
    fn bytes(&self) -> usize {
        self.img.len() + self.thumb.as_ref().map_or(0, |t| t.len())
    }
}

// Keep the original straight-alpha sRGB pixels for disk, before egui
// premultiplies the tile and before any display profile is applied.
fn make_tile(photo: &mut Photo) -> RgbaImage {
    let thumb = crate::small_preview(&photo.img);
    photo.thumb = Some(crate::library::tile(&thumb));
    thumb
}

fn reserve_write(queued: &AtomicUsize, bytes: usize) -> bool {
    queued
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            n.checked_add(bytes).filter(|sum| *sum <= WAITING_BYTES)
        })
        .is_ok()
}
pub type Pairs = Arc<std::collections::HashMap<PathBuf, PathBuf>>;
#[derive(Clone)]
pub struct Store {
    pub pairs: Pairs,
    pub edits: crate::develop::Edits,
    pub disk: Option<Cache>,
    pub enabled: bool,
    pub edge: u32,
    memory: Arc<Mutex<Hot>>,
    writer: mpsc::SyncSender<Write>,
    queued: Arc<AtomicUsize>,
    dropped_writes: Arc<AtomicUsize>,
    epoch: Arc<AtomicU64>,
    pub counts: Arc<[AtomicU64; 3]>,
    overlap: Arc<AtomicU64>,
}
impl Store {
    pub fn new() -> Self {
        let disk = Cache::new();
        let (writer, rx) = mpsc::sync_channel::<Write>(8);
        let queued = Arc::new(AtomicUsize::new(0));
        let epoch = Arc::new(AtomicU64::new(0));
        if let Some(cache) = disk.clone() {
            let guard = epoch.clone();
            let waiting = queued.clone();
            std::thread::spawn(move || {
                // Keep the OS default scheduling priority. On a busy Windows
                // machine, lowering this worker's CPU priority can starve it
                // for seconds, filling the bounded queue and forcing another
                // decode on the next visit. Producers still never block.
                for w in rx {
                    waiting.fetch_sub(w.bytes(), Ordering::Relaxed);
                    if w.epoch == guard.load(Ordering::Acquire) {
                        cache.write(&w.key, false, &w.img, &w.meta, &w.dimensions);
                        let thumb_key = w.key.at(2560);
                        if w.epoch == guard.load(Ordering::Acquire)
                            && cache.read_payload(&thumb_key, true).is_none()
                        {
                            let thumb = w.thumb.unwrap_or_else(|| crate::small_preview(&w.img));
                            cache.write(&thumb_key, true, &thumb, "", "");
                        }
                    }
                }
            });
        }
        Self {
            disk,
            pairs: Default::default(),
            edits: Default::default(),
            edge: 1024,
            enabled: std::env::var_os("GRAINSTRIDE_NO_DISK").is_none(),
            writer,
            queued,
            dropped_writes: Default::default(),
            epoch,
            memory: Arc::new(Mutex::new(Hot {
                limit: DEFAULT_MIB << 20,
                ..Default::default()
            })),
            counts: Default::default(),
            overlap: Default::default(),
        }
    }
    fn enqueue(&self, mut job: Write) {
        // Keep the full-size Review case admissible even for square frames.
        if job.bytes() > WAITING_BYTES {
            job.thumb = None;
        }
        let bytes = job.bytes();
        if reserve_write(&self.queued, bytes) {
            if self.writer.try_send(job).is_ok() {
                return;
            }
            self.queued.fetch_sub(bytes, Ordering::Relaxed);
        }
        self.dropped_writes.fetch_add(1, Ordering::Relaxed);
    }
    pub fn write_pressure(&self) -> (usize, usize) {
        (
            self.queued.load(Ordering::Relaxed),
            self.dropped_writes.load(Ordering::Relaxed),
        )
    }
    pub fn bytes(&self) -> usize {
        self.memory.lock().unwrap().bytes
    }
    pub fn resize(&self, mib: usize) {
        let mut m = self.memory.lock().unwrap();
        m.limit = mib << 20;
        m.trim();
    }
    pub fn clear(&self, all: bool) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let mut m = self.memory.lock().unwrap();
        m.entries.clear();
        m.bytes = 0;
        drop(m);
        if all && let Some(cache) = self.disk.clone() {
            std::thread::spawn(move || cache.clear());
        }
    }
    pub fn prime_edit(&self, path: &Path, recipe: crate::develop::Recipe, photo: Photo) {
        if self.edits.get(path).as_ref() != Some(&recipe) {
            return;
        }
        let Some(key) = Cache::key(path).map(|k| k.at(self.edge).edited(Some(&recipe))) else {
            return;
        };
        if self.enabled && self.disk.as_ref().is_some_and(|cache| cache.allows(&key)) {
            self.enqueue(Write {
                key: key.clone(),
                img: photo.img.clone(),
                thumb: None,
                meta: photo.metadata.clone(),
                dimensions: format!("ADJUSTED|{}", photo.dims),
                epoch: self.epoch.load(Ordering::Acquire),
            });
        }
        self.memory.lock().unwrap().put(key, &photo);
    }
    pub fn read(
        &self,
        path: &Path,
        develop: bool,
        tile: bool,
        token: &Cancel,
    ) -> Result<Photo, String> {
        self.read_with_origin(path, develop, tile, token)
            .map(|(photo, _)| photo)
    }
    // A native loupe must inspect the exact file that produced the preview,
    // including the fallback when the matching JPEG is damaged.
    pub(crate) fn read_with_origin<'a>(
        &'a self,
        path: &'a Path,
        develop: bool,
        tile: bool,
        token: &Cancel,
    ) -> Result<(Photo, &'a Path), String> {
        if !develop
            && !self.pairs.is_empty()
            && let Some(jpeg) = self.pairs.get(path)
            && self.edits.get(path).is_none()
        {
            // Label the returned copy only. The cached JPEG also serves its own tile.
            let result = self
                .read_source(jpeg, false, tile, token, false)
                .map(|mut photo| {
                    photo.dims.insert_str(0, "JPEG preview · ");
                    photo
                });
            if result.is_ok() || cancelled(token) {
                return result.map(|p| (p, jpeg.as_path()));
            }
        }
        self.read_source(path, develop, tile, token, false)
            .map(|p| (p, path))
    }
    // A pressure-mode miss must never start an unsolicited RAW render.
    // Probe the same JPEG as Browse, leaving fallback to the foreground.
    pub(crate) fn cached_preview(&self, path: &Path, token: &Cancel) -> Option<Photo> {
        if let Some(jpeg) = self.pairs.get(path)
            && self.edits.get(path).is_none()
        {
            let mut p = self.read_source(jpeg, false, false, token, true).ok()?;
            p.dims.insert_str(0, "JPEG preview · ");
            return Some(p);
        }
        self.read_source(path, false, false, token, true).ok()
    }
    fn read_source(
        &self,
        path: &Path,
        develop: bool,
        tile: bool,
        token: &Cancel,
        cache_only: bool,
    ) -> Result<Photo, String> {
        let start = Instant::now();
        if develop && decode::raw(path) && self.edits.get(path).is_none() {
            return render(path, true, false, token);
        }
        let epoch = self.epoch.load(Ordering::Acquire);
        let edit = self.edits.get(path);
        let Some(key) = Cache::key(path).map(|k| k.at(self.edge).edited(edit.as_ref())) else {
            if cache_only {
                return Err("Preview not cached".into());
            }
            return crate::render_at(path, false, tile, token, self.edge);
        };
        let cached = self.memory.lock().unwrap().get(&key);
        let (mut photo, source) = if let Some(p) = cached {
            (p, 0)
        } else if self.enabled
            && let Some(cache) = &self.disk
            && let Some((img, metadata, dims)) = cache.read_payload(&key, false)
        {
            let Some((kind, dims)) = dims.split_once('|') else {
                if cache_only {
                    return Err("Preview not cached".into());
                }
                return crate::render_at(path, false, tile, token, self.edge);
            };
            (
                Photo {
                    img: Arc::new(img),
                    metadata,
                    dims: dims.into(),
                    detail: kind.into(),
                    thumb: None,
                },
                1,
            )
        } else {
            if cache_only {
                return Err("Preview not cached".into());
            }
            let photo = if let Some(r) = edit {
                crate::develop::edited_photo(path, r, self.edge, false, token)?
            } else {
                crate::render_at(path, false, false, token, self.edge)?
            };
            (photo, 2)
        };
        let thumb = (source == 2 && tile && !cancelled(token)).then(|| make_tile(&mut photo));
        if cancelled(token) || epoch != self.epoch.load(Ordering::Acquire) {
            return Err("Superseded".into());
        }
        if source != 0 {
            if !key.unchanged(path) {
                return Err("File changed during decode. Refresh to reload.".into());
            }
            if source == 2
                && self.enabled
                && self.disk.as_ref().is_some_and(|cache| cache.allows(&key))
            {
                self.enqueue(Write {
                    key: key.clone(),
                    img: photo.img.clone(),
                    thumb,
                    meta: photo.metadata.clone(),
                    dimensions: format!(
                        "{}|{}",
                        photo.detail.split("   /").next().unwrap_or("PREVIEW"),
                        photo.dims
                    ),
                    epoch,
                });
            }
            let mut m = self.memory.lock().unwrap();
            if self.epoch.load(Ordering::Acquire) == epoch {
                m.put(key, &photo);
            }
        }
        self.counts[source].fetch_add(1, Ordering::Relaxed);
        if source != 0 {
            let millis = start.elapsed().as_millis();
            let _ = self
                .overlap
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
                    Some(next_overlap(last, source, millis))
                });
        }
        if source != 2 {
            let kind = photo.detail.split("   /").next().unwrap_or("PREVIEW");
            photo.detail = format!(
                "{}   /   {}   /   {:.1} ms",
                kind,
                if source == 0 { "RAM" } else { "DISK" },
                start.elapsed().as_secs_f64() * 1000.
            );
        }
        Ok(photo)
    }
}
type PreviewJob = (PathBuf, Cancel, mpsc::Receiver<crate::Reply>);
pub struct Ahead {
    pub depth: usize,
    pub reverse: bool,
    attempted: Vec<PathBuf>,
    jobs: Vec<PreviewJob>,
    probe: Option<PreviewJob>,
}
impl Default for Ahead {
    fn default() -> Self {
        Self {
            depth: 2,
            reverse: false,
            attempted: vec![],
            jobs: vec![],
            probe: None,
        }
    }
}
impl Ahead {
    // A canceled prior selection may still be inside a blocking file read.
    // When the desired image is already in flight, swap its worker slot with
    // the canceled one instead of waiting for unrelated I/O. The retired
    // receiver continues counting toward the limit until its worker exits.
    pub fn promote(
        &mut self,
        path: &Path,
        generation: u64,
        busy: &mut Option<(u64, mpsc::Receiver<crate::Reply>)>,
    ) -> Option<Cancel> {
        if busy.as_ref().is_some_and(|(id, _)| *id == generation) {
            return None;
        }
        let (token, rx) = self.take(path)?;
        if let Some((_, old)) = busy.replace((generation, rx)) {
            self.jobs
                .push((PathBuf::new(), Arc::new(AtomicBool::new(true)), old));
        }
        Some(token)
    }
    pub fn selected(&mut self, old: usize, index: usize, paths: &[PathBuf], develop: bool) {
        if self.probe.is_some() {
            self.poll(true);
            if let Some((path, token, _)) = &self.probe
                && paths.get(index) == Some(path)
            {
                stop(token);
            }
        }
        let previous_direction = self.reverse;
        if old != index {
            self.reverse = if old.abs_diff(index) > 1 && old.abs_diff(index) + 1 == paths.len() {
                old == 0
            } else {
                index < old
            };
        }
        self.attempted.clear();
        for (p, c, _) in self.jobs.iter().chain(&self.probe) {
            if develop
                || (paths.get(index) != Some(p)
                    && (self.reverse != previous_direction
                        || !nearby(index, paths.len(), self.reverse, self.depth)
                            .any(|i| paths.get(i) == Some(p))))
            {
                stop(c);
            } else if !cancelled(c) {
                self.attempted.push(p.clone());
            }
        }
    }
    pub fn poll(&mut self, keep_ready: bool) {
        // Promote only completed cache hits. An unfinished probe or miss
        // cannot delay the foreground reader or report a broken photo.
        if let Some((path, token, rx)) = self.probe.take() {
            match rx.try_recv() {
                Ok(Ok(photo)) if keep_ready && !cancelled(&token) => {
                    let (tx, ready) = mpsc::channel();
                    let _ = tx.send(Ok(photo));
                    self.jobs.push((path, token, ready));
                }
                Err(mpsc::TryRecvError::Empty) => self.probe = Some((path, token, rx)),
                _ => {}
            }
        }
        // During rapid stepping retain ready replies for direct promotion. This
        // avoids spawning another worker to re-read the same hot entry.
        self.jobs.retain(|(_, c, rx)| {
            (keep_ready && self.depth <= 2 && !cancelled(c))
                || matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty))
        });
    }
    // Transfer the in-flight worker to the foreground so the next
    // prefetch can start before this decode finishes.
    pub fn take(&mut self, path: &Path) -> Option<(Cancel, mpsc::Receiver<crate::Reply>)> {
        let i = self
            .jobs
            .iter()
            .position(|(p, c, _)| p == path && !cancelled(c))?;
        let (_, c, rx) = self.jobs.swap_remove(i);
        Some((c, rx))
    }
    pub fn waiting(&self, path: &Path) -> bool {
        self.jobs.iter().any(|(p, c, _)| p == path && !cancelled(c))
    }
    pub fn cancel(&mut self) {
        for (_, c, _) in self.jobs.iter().chain(&self.probe) {
            stop(c);
        }
    }
    pub fn warm(
        &mut self,
        ctx: &egui::Context,
        store: &Store,
        paths: &[PathBuf],
        index: usize,
        pressure: bool,
        cache_only: bool,
    ) {
        if self.probe.is_some() || self.jobs.len() >= 2 || paths.len() < 2 || self.depth == 0 {
            return;
        }
        // Keep a single directional lookahead in Review even under pressure.
        // Two 2560px landscape previews would evict each other from 20 MiB.
        let depth = if pressure {
            self.depth.min(1)
        } else {
            self.depth
        };
        let Some(path) = nearby(index, paths.len(), self.reverse, depth)
            .map(|i| &paths[i])
            .find(|p| !self.attempted.contains(p))
            .cloned()
        else {
            return;
        };
        // Only overlap a second lookahead on Windows' scaled JPEG/RAW path,
        // with working-set headroom. Keep large and edited previews serial.
        if !self.jobs.is_empty() {
            #[cfg(not(windows))]
            return;
            #[cfg(windows)]
            // Allow two small reads up to just below the 320 MB trim point.
            // A 280 MB cutoff serialized most visits on some DX12 systems.
            // Never add a third reader or override active memory pressure.
            if store.overlap.load(Ordering::Relaxed) < 2
                || pressure
                || self.jobs.iter().any(|(_, c, _)| cancelled(c))
                || store.edge > 1024
                || !(decode::raw(&path)
                    || matches!(decode::extension(&path).as_str(), "jpg" | "jpeg"))
                || store.edits.contains(&path)
                || crate::bench::working_set().is_none_or(|mb| mb >= 315.)
            {
                return;
            }
        }
        self.attempted.push(path.clone());
        let ctx = ctx.clone();
        let store = store.clone();
        let (tx, rx) = mpsc::channel();
        let token = Cancel::default();
        if cache_only {
            self.probe = Some((path.clone(), token.clone(), rx));
            std::thread::spawn(move || {
                if !cancelled(&token)
                    && let Some(photo) = store.cached_preview(&path, &token)
                {
                    let _ = tx.send(Ok(photo));
                }
                drop(tx);
                ctx.request_repaint();
            });
            return;
        }
        self.jobs.push((path.clone(), token.clone(), rx));
        std::thread::spawn(move || {
            if !cancelled(&token) {
                let _ = tx.send(store.read(&path, false, true, &token));
            }

            ctx.request_repaint();
        });
    }
}
fn nearby(index: usize, n: usize, reverse: bool, depth: usize) -> impl Iterator<Item = usize> {
    (1..=depth.min(n.saturating_sub(1))).map(move |d| {
        if reverse {
            (index + n - d) % n
        } else {
            (index + d) % n
        }
    })
}
type InspectionJob<T> = (u64, Cancel, mpsc::Receiver<Result<T, String>>);
pub struct Inspection<T = RgbaImage> {
    pub edits: crate::develop::Edits,
    pub img: Option<T>,
    pub error: Option<String>,
    job: Option<InspectionJob<T>>,
}

impl<T> Default for Inspection<T> {
    fn default() -> Self {
        Self {
            edits: Default::default(),
            img: None,
            error: None,
            job: None,
        }
    }
}
impl Inspection {
    pub fn update(&mut self, ctx: &egui::Context, path: &Path, generation: u64) {
        self.update_with(
            ctx,
            path,
            generation,
            |_, _| None,
            image::DynamicImage::into_rgba8,
        );
    }
}
impl<T: Send + 'static> Inspection<T> {
    pub fn release(&mut self) {
        self.img = None;
        self.error = None;
        if let Some((_, cancel, rx)) = &self.job {
            stop(cancel);
            if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                self.job = None;
            }
        }
    }
    pub fn update_with(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        generation: u64,
        region: impl FnOnce(&Path, &Cancel) -> Option<T> + Send + 'static,
        finish: impl FnOnce(image::DynamicImage) -> T + Send + 'static,
    ) {
        if let Some((id, c, rx)) = &self.job {
            let result = rx.try_recv();
            if !matches!(result, Err(mpsc::TryRecvError::Empty)) {
                ctx.request_repaint();
            }
            match result {
                Ok(result) => {
                    if *id == generation && !cancelled(c) {
                        match result {
                            Ok(img) => self.img = Some(img),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.error = Some("Inspector stopped".into())
                }
                Err(_) => return,
            }
        }
        if self.img.is_some() || self.error.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let path = path.to_owned();
        let ctx = ctx.clone();
        let token = Cancel::default();
        self.job = Some((generation, token.clone(), rx));
        let edits = self.edits.clone();
        std::thread::spawn(move || {
            let img = if let Some(r) = edits.get(&path) {
                crate::develop::edited_image(&path, r, u32::MAX, &token)
            } else if let Some(detail) = region(&path, &token) {
                let _ = tx.send(Ok(detail));
                ctx.request_repaint();
                return;
            } else {
                decode::controlled(&path, false, &token).map(|(i, _)| i)
            }
            .and_then(|i| {
                if cancelled(&token) {
                    Err("Cancelled".into())
                } else {
                    Ok(finish(i))
                }
            });
            let _ = tx.send(img);
            ctx.request_repaint();
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn write_queue_allows_bursts_without_pinning_large_previews() {
        let queued = AtomicUsize::new(0);
        for _ in 0..4 {
            assert!(reserve_write(&queued, 4 << 20));
        }
        assert!(!reserve_write(&queued, 16 << 20));
        assert_eq!(queued.load(Ordering::Relaxed), 16 << 20);
        queued.fetch_sub(16 << 20, Ordering::Relaxed);
        assert!(reserve_write(&queued, WAITING_BYTES));
        assert!(!reserve_write(&queued, 1));
    }
    #[test]
    fn shared_thumbnail_keeps_straight_alpha_and_is_charged_only_to_writer() {
        let key = Cache::key(Path::new("Cargo.toml")).unwrap();
        let mut photo = Photo {
            img: Arc::new(RgbaImage::from_pixel(
                448,
                336,
                image::Rgba([189, 79, 45, 93]),
            )),
            metadata: String::new(),
            detail: String::new(),
            dims: String::new(),
            thumb: None,
        };
        let thumb = make_tile(&mut photo);
        assert_eq!(thumb.dimensions(), (224, 168));
        assert_eq!(thumb.get_pixel(0, 0).0, [189, 79, 45, 93]);
        assert_eq!(
            photo.thumb.as_ref().unwrap().pixels,
            crate::library::tile(&thumb).pixels
        );
        let write = Write {
            key: key.clone(),
            img: photo.img.clone(),
            thumb: Some(thumb),
            meta: String::new(),
            dimensions: String::new(),
            epoch: 0,
        };
        assert_eq!(write.bytes(), photo.img.len() + 224 * 168 * 4);
        let mut hot = Hot {
            limit: photo.img.len(),
            ..Default::default()
        };
        hot.put(key.clone(), &photo);
        assert!(hot.get(&key).unwrap().thumb.is_none());
        assert!(photo.thumb.is_some());
        assert_eq!(hot.bytes, photo.img.len());
    }
    #[test]
    fn hot_lru_counts_pixels_and_evicts_the_oldest() {
        let keys =
            ["Cargo.toml", "Cargo.lock", "src/main.rs"].map(|p| Cache::key(Path::new(p)).unwrap());
        let mut hot = Hot {
            limit: 32,
            ..Default::default()
        };
        let p = Photo {
            img: Arc::new(RgbaImage::new(2, 2)),
            metadata: String::new(),
            detail: String::new(),
            dims: String::new(),
            thumb: None,
        };
        hot.put(keys[0].clone(), &p);
        hot.put(keys[1].clone(), &p);
        assert!(Arc::ptr_eq(&hot.get(&keys[0]).unwrap().img, &p.img));
        hot.put(keys[2].clone(), &p);
        assert!(hot.get(&keys[1]).is_none());
        assert_eq!(hot.bytes, 32);
        hot.limit = 0;
        hot.trim();
        assert_eq!(hot.bytes, 0);
        assert!(hot.entries.is_empty());
    }
    #[test]
    fn cache_probe_never_decodes_or_substitutes_an_unedited_raw_for_a_pair() {
        let mut store = Store::new();
        store.enabled = false;
        let raw = PathBuf::from("Cargo.toml");
        let jpeg = PathBuf::from("Cargo.lock");
        let token = Cancel::default();
        let photo = Photo {
            img: Arc::new(RgbaImage::new(2, 2)),
            metadata: String::new(),
            detail: "TEST".into(),
            dims: "2 × 2".into(),
            thumb: None,
        };
        let put = |store: &Store, path: &Path| {
            let key = Cache::key(path).unwrap().at(store.edge);
            store.memory.lock().unwrap().put(key, &photo);
        };
        put(&store, &raw);
        assert!(store.cached_preview(&raw, &token).is_some());
        store.pairs = Arc::new([(raw.clone(), jpeg.clone())].into());
        assert!(store.cached_preview(&raw, &token).is_none());
        put(&store, &jpeg);
        let hit = store.cached_preview(&raw, &token).unwrap();
        assert_eq!(hit.dims, "JPEG preview · 2 × 2");
        assert_eq!(store.cached_preview(&jpeg, &token).unwrap().dims, "2 × 2");
        assert_eq!(store.counts[2].load(Ordering::Relaxed), 0);
        stop(&token);
        assert!(store.cached_preview(&raw, &token).is_none());
    }
    #[test]
    fn unfinished_or_missing_cache_probe_cannot_block_selection() {
        let paths = ["a", "b", "c"].map(PathBuf::from);
        let token = Cancel::default();
        let (tx, rx) = mpsc::channel();
        let mut ahead = Ahead {
            probe: Some((paths[1].clone(), token.clone(), rx)),
            ..Default::default()
        };
        ahead.selected(0, 1, &paths, false);
        assert!(cancelled(&token));
        assert!(ahead.take(&paths[1]).is_none());
        drop(tx);
        ahead.poll(true);
        assert!(ahead.probe.is_none() && ahead.jobs.is_empty());
    }
    #[test]
    fn reversal_cancels_speculation_and_discards_late_detail() {
        let paths = ["a", "b", "c"].map(PathBuf::from);
        let token = Cancel::default();
        let (_tx, rx) = mpsc::channel();
        let mut ahead = Ahead {
            jobs: vec![(paths[1].clone(), token.clone(), rx)],
            ..Default::default()
        };
        ahead.selected(0, 1, &paths, false);
        assert!(ahead.waiting(&paths[1]));
        ahead.selected(1, 0, &paths, false);
        assert!(ahead.reverse && cancelled(&token) && !ahead.waiting(&paths[1]));
        assert!(matches!(decode::controlled(&paths[0],true,&token),Err(e) if e=="Superseded"));
        let (tx, rx) = mpsc::channel();
        let mut detail = Inspection {
            job: Some((1, token, rx)),
            ..Default::default()
        };
        tx.send(Ok(RgbaImage::new(10, 10))).unwrap();
        detail.release();
        assert!(detail.job.is_none() && detail.img.is_none());
    }
    #[test]
    fn promote_prefetch_keeps_the_worker_and_cancel_token() {
        let token = Cancel::default();
        let (tx, rx) = mpsc::channel();
        let path = PathBuf::from("a.nef");
        let mut ahead = Ahead {
            jobs: vec![(path.clone(), token.clone(), rx)],
            ..Default::default()
        };
        tx.send(Err("late".into())).unwrap();
        ahead.poll(true);
        assert!(ahead.take(Path::new("other")).is_none());
        let (c, reply) = ahead.take(&path).unwrap();
        assert!(ahead.jobs.is_empty() && Arc::ptr_eq(&token, &c));
        assert!(matches!(reply.recv(),Ok(Err(e)) if e=="late"));
    }
    #[test]
    fn two_in_flight_jobs_can_be_promoted_in_order_or_cancelled() {
        let paths = ["a", "b", "c", "d"].map(PathBuf::from);
        let mut ahead = Ahead::default();
        let mut senders = Vec::new();
        for path in &paths[1..3] {
            let (tx, rx) = mpsc::channel();
            senders.push(tx);
            ahead.jobs.push((path.clone(), Cancel::default(), rx));
        }
        ahead.selected(0, 1, &paths, false);
        assert!(ahead.take(&paths[1]).is_some());
        assert!(ahead.waiting(&paths[2]));
        ahead.selected(1, 0, &paths, false);
        assert!(!ahead.waiting(&paths[2]));
        drop(senders);
        ahead.poll(false);
        assert!(ahead.jobs.is_empty());
    }
    #[test]
    fn direction_and_wrap() {
        assert_eq!(nearby(3, 5, false, 2).collect::<Vec<_>>(), [4, 0]);
        assert_eq!(nearby(0, 5, true, 3).collect::<Vec<_>>(), [4, 3, 2]);
        assert_eq!(nearby(0, 1, true, 2).count(), 0);
    }
    #[test]
    fn slow_cached_reads_overlap_until_recovered() {
        let one = next_overlap(0, 1, 80);
        assert!(one < 2);
        assert!(next_overlap(one, 1, 32) >= 2);
        assert_eq!(next_overlap(one, 1, 3), 0);
        let original = next_overlap(0, 2, 4);
        assert_eq!(next_overlap(original, 0, 1), original);
        assert!(next_overlap(next_overlap(original, 1, 7), 1, 6) < 2);
    }
    #[test]
    fn blocked_old_selection_does_not_delay_prefetched_reply() {
        let (old_tx, old) = mpsc::channel();
        let mut busy = Some((1, old));
        let (tx, rx) = mpsc::channel();
        let mut ahead = Ahead::default();
        let path = Path::new("next.jpg");
        ahead.jobs.push((path.to_owned(), Cancel::default(), rx));
        tx.send(Err("finished".into())).unwrap();
        assert!(ahead.promote(path, 1, &mut busy).is_none());
        assert!(ahead.promote(path, 2, &mut busy).is_some());
        let (generation, current) = busy.unwrap();
        assert_eq!(generation, 2);
        assert!(matches!(current.try_recv(),Ok(Err(e)) if e=="finished"));
        ahead.poll(true);
        assert_eq!(ahead.jobs.len(), 1);
        drop(old_tx);
        ahead.poll(true);
        assert!(ahead.jobs.is_empty());
    }
}
