use crate::{decode, egui};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Page {
    pub files: Vec<PathBuf>,
    pub sidecars: Vec<PathBuf>,
    pub stamps: crate::index::Stamps,
    pub folders: Vec<PathBuf>,
    pub skipped: usize,
    pub done: bool,
    pub message: Option<String>,
    pub target: Option<PathBuf>,
}
// Let one full UI frame's worth of pages arrive before the first poll.
// Otherwise the last page races the UI and can cost a full extra frame.
pub const SCAN_PAGES_PER_FRAME: usize = 4;
pub fn scan(path: PathBuf, ctx: egui::Context, recursive: bool) -> Receiver<Page> {
    let (tx, rx) = mpsc::sync_channel(SCAN_PAGES_PER_FRAME);
    std::thread::spawn(move || {
        let send = |page| {
            let ok = tx.send(page).is_ok();
            ctx.request_repaint();
            ok
        };
        let mut page = Page::default();
        let dir = if path.is_file() {
            if !decode::supported(&path) {
                send(Page {
                    message: Some("Unsupported file type".into()),
                    done: true,
                    ..Page::default()
                });
                return;
            }
            page.target = Some(path.clone());
            path.parent().unwrap_or(Path::new("."))
        } else {
            &path
        };
        let mut stack = vec![dir.to_owned()];
        let mut last = Instant::now();
        while let Some(current) = stack.pop() {
            let entries = match std::fs::read_dir(&current) {
                Err(_) if current != dir => {
                    page.skipped += 1;
                    continue;
                }
                Ok(entries) => entries,
                Err(e) => {
                    send(Page {
                        message: Some(e.to_string()),
                        done: true,
                        ..Page::default()
                    });
                    return;
                }
            };

            for entry in entries {
                match entry.and_then(|e| {
                    let ty = e.file_type()?;
                    if ty.is_dir() && !visible_folder(&e) {
                        return Ok(None);
                    }
                    let p = e.path();
                    if ty.is_file()
                        && let Some(s) = e.metadata().ok().and_then(crate::index::stamp)
                    {
                        page.stamps.insert(p.clone(), s);
                    }
                    Ok(Some((ty, p)))
                }) {
                    Ok(Some((ty, p))) if ty.is_dir() => {
                        if recursive && !is_link(&p) {
                            stack.push(p.clone());
                        }
                        if current == dir {
                            page.folders.push(p);
                        }
                    }
                    Ok(Some((ty, p))) if ty.is_file() && decode::supported(&p) => {
                        page.files.push(p)
                    }
                    Ok(Some((ty, p))) if ty.is_file() && decode::extension(&p) == "xmp" => {
                        page.sidecars.push(p)
                    }
                    Err(_) => page.skipped += 1,
                    _ => {}
                }
                if page.files.len() + page.sidecars.len() + page.folders.len() >= 256
                    || last.elapsed() >= Duration::from_millis(45)
                {
                    if !send(std::mem::take(&mut page)) {
                        return;
                    }
                    last = Instant::now();
                }
            }
            if last.elapsed() >= Duration::from_millis(45) {
                if !send(std::mem::take(&mut page)) {
                    return;
                }
                last = Instant::now();
            }
        }
        page.done = true;
        send(page);
    });
    rx
}

// Use the attributes returned by directory enumeration, without probing each path.
#[cfg(windows)]
pub fn visible_folder(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
    !entry.file_name().as_encoded_bytes().starts_with(b".")
        && entry.metadata().is_ok_and(|m| {
            m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) == 0
        })
}
#[cfg(not(windows))]
pub fn visible_folder(entry: &std::fs::DirEntry) -> bool {
    !entry.file_name().as_encoded_bytes().starts_with(b".")
}

#[cfg(windows)]
pub fn is_link(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    path.symlink_metadata()
        .map_or(true, |m| m.file_attributes() & 0x400 != 0)
}
#[cfg(not(windows))]
pub fn is_link(path: &Path) -> bool {
    path.is_symlink()
}
const LIMIT: usize = 24 * 1024 * 1024;
type Tile = Result<egui::TextureHandle, String>;
struct Entry {
    tile: Tile,
    seen: u64,
    cost: usize,
    upgraded: u32,
}
// Cache identity includes the requested preview source, including when a
// missing or corrupt JPEG forces a RAW fallback. Borrow both paths for hot
// lookups instead of cloning PathBufs for every visible tile on every frame.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TileKey(PathBuf, Option<PathBuf>);
trait Identity {
    fn paths(&self) -> (&Path, Option<&Path>);
}
impl Identity for TileKey {
    fn paths(&self) -> (&Path, Option<&Path>) {
        (&self.0, self.1.as_deref())
    }
}
impl Identity for (&Path, Option<&Path>) {
    fn paths(&self) -> (&Path, Option<&Path>) {
        *self
    }
}
impl std::hash::Hash for TileKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.paths(), state);
    }
}
impl std::hash::Hash for dyn Identity + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.paths(), state);
    }
}
impl PartialEq for dyn Identity + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.paths() == other.paths()
    }
}
impl Eq for dyn Identity + '_ {}
impl<'a> std::borrow::Borrow<dyn Identity + 'a> for TileKey {
    fn borrow(&self) -> &(dyn Identity + 'a) {
        self
    }
}
const VIEW_BATCH: usize = 24;
const IDLE_BATCH: usize = 8;

// Visit contiguous blocks in different parts of a session. The last stripe
// runs backwards by block so End and dragging to the bottom benefit early.
// Each complete round takes one block from each stripe. Extra blocks in the
// last round belong to the first remainder stripes.
fn sweep_index(at: usize, len: usize) -> usize {
    const ORDER: [usize; 8] = [0, 7, 4, 2, 6, 1, 5, 3];
    let blocks = len / IDLE_BATCH;
    let block = at / IDLE_BATCH;
    if blocks < ORDER.len() {
        return at;
    }
    let rounds = blocks / ORDER.len();
    let extra = blocks % ORDER.len();
    // Shift the final stripe by the partial block so the very last
    // photograph is in its first batch, including non-multiple lengths.
    if block == blocks {
        return (blocks - rounds) * IDLE_BATCH + at % IDLE_BATCH;
    }
    let round = block / ORDER.len();
    let stripe = if round == rounds {
        block % ORDER.len()
    } else {
        ORDER[block % ORDER.len()]
    };
    let base = stripe * rounds + stripe.min(extra);
    let pos = if stripe == ORDER.len() - 1 {
        rounds - 1 - round
    } else {
        round
    };
    let shift = if stripe == ORDER.len() - 1 {
        len % IDLE_BATCH
    } else {
        0
    };
    (base + pos) * IDLE_BATCH + shift + at % IDLE_BATCH
}

#[cfg(any(test, windows, target_os = "linux"))]
fn thumbnail_pressure(working_mb: Option<f64>) -> bool {
    working_mb.is_none_or(|mb| mb >= 340.)
}

fn lanes(count: usize, heavy: usize, idle: bool, cores: usize, pressure: bool) -> usize {
    if pressure || cores < 3 || count == heavy {
        return 1;
    }
    let limit = if idle { 2 } else { (cores / 2).clamp(2, 6) };
    limit.min(count - heavy + usize::from(heavy > 0))
}

type Delivery = (TileKey, Result<egui::ColorImage, String>);
#[derive(Default)]
pub struct Thumbs {
    pub pairs: crate::speed::Pairs,
    pub edits: crate::develop::Edits,
    entries: HashMap<TileKey, Entry>,
    used: usize,
    tick: u64,
    busy: Option<Receiver<(Vec<Delivery>, bool)>>,
    heavy_batch: bool,
    upgrading: u32,
    upgrade_protected: std::collections::HashSet<TileKey>,
    idle: bool,
    sweep: usize,
    sweep_start: Option<usize>,
    cancel: crate::speed::Cancel,
    discard: bool,
}
pub fn tile(img: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img)
}
impl Thumbs {
    // Keep ownership of any in-flight job across directory changes. No
    // obsolete result enters the new cache or creates a second worker.
    pub fn clear(&mut self) {
        self.sweep = 0;
        self.entries.clear();
        self.used = 0;
        crate::speed::stop(&self.cancel);
        self.discard = self.busy.is_some();
    }
    // A second-pane refresh may follow an external edit or file replacement.
    // Visit only the bounded tile cache, even for a very large folder.
    pub fn invalidate_folder(&mut self, folder: &Path) {
        self.sweep = 0;
        self.entries.retain(|key, entry| {
            if key.0.parent() == Some(folder) {
                self.used -= entry.cost;
                false
            } else {
                true
            }
        });
        crate::speed::stop(&self.cancel);
        self.discard = self.busy.is_some();
    }
    pub fn invalidate(&mut self, paths: &[PathBuf]) {
        self.sweep = 0;
        // The small cache bounds this scan, even on a large batch edit.
        let mut changed: std::collections::HashSet<&Path> =
            paths.iter().map(PathBuf::as_path).collect();
        let paired: Vec<_> = self
            .entries
            .keys()
            .filter(|key| key.1.as_deref().is_some_and(|p| changed.contains(p)))
            .map(|key| key.0.clone())
            .collect();
        changed.extend(paired.iter().map(PathBuf::as_path));
        self.entries.retain(|key, entry| {
            if changed.contains(key.0.as_path()) {
                self.used -= entry.cost;
                false
            } else {
                true
            }
        });
        crate::speed::stop(&self.cancel);
        self.discard = self.busy.is_some();
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn lightweight(&self, path: &Path) -> bool {
        !self.edits.contains(path)
            && crate::speed::lightweight(self.pairs.get(path).map_or(path, |p| p.as_path()))
    }
    pub fn cancel_idle(&mut self) {
        if self.idle {
            self.jump();
        }
    }
    pub fn jump(&mut self) {
        if self.busy() {
            crate::speed::stop(&self.cancel);
            // An interrupted sweep can safely recheck the small current group.
            if let Some(start) = self.sweep_start.take() {
                self.sweep = self.sweep.min(start);
            }
            self.discard = true;
        }
    }
    pub fn neighbors(
        &self,
        files: &[PathBuf],
        window: std::ops::Range<usize>,
        reverse: bool,
        columns: usize,
    ) -> Vec<PathBuf> {
        // Keep the entire working set resident even with maximum-size RGBA tiles.
        let visible_cost: usize = files[window.clone()]
            .iter()
            .map(|path| {
                let pair = self.pairs.get(path).map(PathBuf::as_path);
                self.entries
                    .get(&(path.as_path(), pair) as &dyn Identity)
                    .map_or(224 * 168 * 4, |entry| entry.cost.max(224 * 168 * 4))
            })
            .sum();
        let room = LIMIT.saturating_sub(visible_cost) / (224 * 168 * 4);
        let count = room.min(window.len() * 2 + columns);
        let back = (0..window.start).rev();
        let ahead = window.end..files.len();
        let (primary, secondary) = if reverse {
            (back.len(), ahead.len())
        } else {
            (ahead.len(), back.len())
        };
        let n = primary.min(count.saturating_sub(columns.min(secondary).min(count / 3)));
        let index = 0..n + secondary.min(count - n);
        index
            .map(|i| {
                let offset = if i < n { i } else { i - n };
                if reverse == (i < n) {
                    window.start - 1 - offset
                } else {
                    window.end + offset
                }
            })
            .filter_map(|i| files.get(i))
            .filter(|path| {
                let pair = self.pairs.get(*path).map(PathBuf::as_path);
                !self
                    .entries
                    .contains_key(&(path.as_path(), pair) as &dyn Identity)
            })
            .take(8)
            .cloned()
            .collect()
    }
    pub fn heavy(&self) -> bool {
        self.busy() && self.heavy_batch
    }
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }
    pub fn get(&mut self, path: &Path) -> Option<&Tile> {
        let pair = if self.pairs.is_empty() {
            None
        } else {
            self.pairs.get(path).map(PathBuf::as_path)
        };
        Self::lookup(&mut self.entries, &mut self.tick, path, pair)
    }
    pub fn get_for(&mut self, path: &Path, pair: Option<&Path>) -> Option<&Tile> {
        Self::lookup(&mut self.entries, &mut self.tick, path, pair)
    }
    fn lookup<'a>(
        entries: &'a mut HashMap<TileKey, Entry>,
        tick: &mut u64,
        path: &Path,
        pair: Option<&Path>,
    ) -> Option<&'a Tile> {
        let entry = entries.get_mut(&(path, pair) as &dyn Identity)?;
        *tick += 1;
        entry.seen = *tick;
        Some(&entry.tile)
    }
    pub fn put(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        img: Result<egui::ColorImage, String>,
    ) {
        let pair = self.pairs.get(&path).cloned();
        self.insert(ctx, TileKey(path, pair), img)
    }
    fn insert(&mut self, ctx: &egui::Context, key: TileKey, img: Result<egui::ColorImage, String>) {
        let img = img.and_then(|tile| {
            if tile.pixels.len() > LIMIT / 4 {
                Err("Thumbnail exceeds cache budget".into())
            } else {
                Ok(tile)
            }
        });
        let cost = img.as_ref().map_or(0, |i| i.pixels.len() * 4);
        if let Some(old) = self.entries.remove(&key) {
            self.used -= old.cost;
        }
        while self.used + cost > LIMIT || self.entries.len() >= 512 {
            let Some(old) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.seen)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.used -= self.entries.remove(&old).unwrap().cost;
        }
        self.used += cost;
        self.tick += 1;
        self.entries.insert(
            key,
            Entry {
                tile: img.map(|i| {
                    ctx.load_texture(
                        "thumbnail",
                        crate::colour::texture(&i).unwrap_or(i),
                        Default::default(),
                    )
                }),
                cost,
                upgraded: 0,
                seen: self.tick,
            },
        );
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        // Drain ready chunks together instead of waiting a frame per worker.
        // Normal producer chunks contain at most four tiles, so checking the
        // threshold after each chunk allows at most 15 uploads in one poll.
        let mut uploaded = 0;
        while let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok((batch, finished)) => {
                    for (p, img) in batch {
                        if !self.discard && self.upgrading != 0 {
                            if let Some(entry) = self.entries.get_mut(&p) {
                                entry.upgraded = entry.upgraded.max(self.upgrading);
                                let old_cost = entry.cost;
                                let new_cost = img.as_ref().map_or(0, |i| i.pixels.len() * 4);
                                let visible_cost: usize = self
                                    .upgrade_protected
                                    .iter()
                                    .filter_map(|key| self.entries.get(key))
                                    .map(|entry| entry.cost.max(224 * 168 * 4))
                                    .sum();
                                let visible_after = visible_cost
                                    .saturating_sub(old_cost.max(224 * 168 * 4))
                                    .saturating_add(new_cost.max(224 * 168 * 4));
                                if img.is_ok()
                                    && new_cost > old_cost
                                    && visible_after <= LIMIT.saturating_sub(2 * 224 * 168 * 4)
                                {
                                    // Free stale neighbors, never the current viewport.
                                    while self.used - old_cost + new_cost > LIMIT {
                                        let victim = self
                                            .entries
                                            .iter()
                                            .filter(|(key, _)| {
                                                !self.upgrade_protected.contains(*key)
                                            })
                                            .min_by_key(|(_, entry)| entry.seen)
                                            .map(|(key, _)| key.clone());
                                        let Some(victim) = victim else {
                                            break;
                                        };
                                        self.used -= self.entries.remove(&victim).unwrap().cost;
                                    }
                                    if self.used - old_cost + new_cost <= LIMIT {
                                        self.insert(ctx, p.clone(), img);
                                        self.entries.get_mut(&p).unwrap().upgraded = self.upgrading;
                                        uploaded += 1;
                                    }
                                }
                            }
                        } else if !self.discard && !self.entries.contains_key(&p) {
                            self.insert(ctx, p, img);
                            uploaded += 1;
                        }
                    }
                    if finished {
                        self.upgrading = 0;
                        self.upgrade_protected.clear();
                        self.busy = None;
                        self.discard = false;
                        self.sweep_start = None;
                        break;
                    }
                    if uploaded >= 12 {
                        ctx.request_repaint();
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.upgrading = 0;
                    self.upgrade_protected.clear();
                    self.busy = None;
                    self.discard = false;
                    if let Some(start) = self.sweep_start.take() {
                        self.sweep = self.sweep.min(start);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
    // Upgrade only already visible, successfully loaded tiles. Attempts are
    // remembered even when an embedded preview is small or decoding fails.
    pub fn upgrade_visible(&mut self, ctx: &egui::Context, paths: &[PathBuf], edge: u32) -> bool {
        let edge = edge.min(512);
        if self.busy() || edge <= 224 {
            return false;
        }
        let key = paths.iter().find_map(|path| {
            let pair = self.pairs.get(path).cloned();
            let key = TileKey(path.clone(), pair);
            self.entries
                .get(&key)
                .filter(|entry| entry.tile.is_ok() && entry.upgraded < edge)
                .map(|_| key)
        });
        let Some(key) = key else {
            return false;
        };
        let edits = self.edits.clone();
        self.cancel = Default::default();
        let cancel = self.cancel.clone();
        self.idle = true;
        self.upgrading = edge;
        self.upgrade_protected = paths
            .iter()
            .map(|path| TileKey(path.clone(), self.pairs.get(path).cloned()))
            .collect();
        self.heavy_batch = !self.lightweight(&key.0);
        self.discard = false;
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let load = |path: &Path| {
                if let Some(edit) = edits.get(path) {
                    crate::develop::edited_pixels(path, edit, edge, &cancel)
                } else {
                    decode::browse(path, edge, &cancel, &mut None)
                        .map(|p| p.0.into_rgba8())
                        .or_else(|e| {
                            if decode::raw(path) && !crate::speed::cancelled(&cancel) {
                                decode::browser_fallback(path, edge, &cancel)
                                    .map(|p| p.0.into_rgba8())
                            } else {
                                Err(e)
                            }
                        })
                }
                .map(|img| {
                    let scale = (edge as f32 / img.width() as f32)
                        .min(edge as f32 / img.height() as f32)
                        .min(1.0);
                    let width = (img.width() as f32 * scale).round().max(1.0) as u32;
                    let height = (img.height() as f32 * scale).round().max(1.0) as u32;
                    tile(&image::imageops::thumbnail(&img, width, height))
                })
            };
            let img = if let Some(pair) = &key.1
                && edits.get(&key.0).is_none()
            {
                load(pair).or_else(|_| load(&key.0))
            } else {
                load(&key.0)
            };
            if !crate::speed::cancelled(&cancel) {
                let _ = tx.send((vec![(key, img)], false));
            }
            let _ = tx.send((Vec::new(), true));
            ctx.request_repaint();
        });
        true
    }
    pub fn request(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        cache: Option<crate::disk::Cache>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let pair = self.pairs.get(&path).cloned();
        self.request_for(ctx, path, cache, pair);
    }
    pub fn request_for(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        cache: Option<crate::disk::Cache>,
        pair: Option<PathBuf>,
    ) {
        self.begin(ctx, vec![TileKey(path, pair)], cache, false, false);
    }
    pub fn visible_batch(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        cache: Option<crate::disk::Cache>,
    ) {
        self.batch(ctx, paths, cache, false);
    }
    pub fn idle_batch(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        cache: Option<crate::disk::Cache>,
    ) {
        self.batch(ctx, paths, cache, true);
    }
    fn batch(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        cache: Option<crate::disk::Cache>,
        idle: bool,
    ) {
        if self.busy.is_some() {
            return;
        }
        let keys = paths
            .into_iter()
            .take(if idle { IDLE_BATCH } else { VIEW_BATCH })
            .map(|p| {
                let pair = self.pairs.get(&p).cloned();
                TileKey(p, pair)
            })
            .collect();
        self.begin(ctx, keys, cache, false, idle);
    }
    // A longer pause lets us prepare a session on disk. Do not upload
    // distant tiles or let them evict the rows by the current selection.
    #[cfg(test)]
    pub fn sweep_done(&self, len: usize) -> bool {
        self.sweep >= len && !self.busy()
    }
    pub fn warm_session(
        &mut self,
        ctx: &egui::Context,
        files: &[PathBuf],
        cache: crate::disk::Cache,
        pressure: bool,
    ) {
        if self.busy() || self.sweep >= files.len() {
            return;
        }
        let mut keys = Vec::new();
        let start = self.sweep;
        let end = files.len().min(self.sweep.saturating_add(64));
        while self.sweep < end && keys.len() < IDLE_BATCH {
            let path = &files[sweep_index(self.sweep, files.len())];
            self.sweep += 1;
            if self.edits.contains(path) || (pressure && !self.lightweight(path)) {
                continue;
            }
            let pair = self.pairs.get(path).cloned();
            if !self
                .entries
                .contains_key(&(path.as_path(), pair.as_deref()) as &dyn Identity)
            {
                keys.push(TileKey(path.clone(), pair));
            }
        }
        if !keys.is_empty() {
            self.begin(ctx, keys, Some(cache), true, true);
            self.sweep_start = Some(start);
        } else if self.sweep < files.len() {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
    }
    fn begin(
        &mut self,
        ctx: &egui::Context,
        mut keys: Vec<TileKey>,
        cache: Option<crate::disk::Cache>,
        disk_only: bool,
        idle: bool,
    ) {
        keys.retain(|key| !self.entries.contains_key(key));
        if self.busy.is_some() || keys.is_empty() {
            return;
        }
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.discard = false;
        self.idle = idle;
        let (heavy, light): (Vec<_>, Vec<_>) =
            keys.into_iter().partition(|k| !self.lightweight(&k.0));
        self.heavy_batch = !heavy.is_empty();
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        // Leave headroom for the transient memory used by concurrent decodes.
        #[cfg(any(windows, target_os = "linux"))]
        let pressure = thumbnail_pressure(crate::bench::working_set());
        #[cfg(not(any(windows, target_os = "linux")))]
        let pressure = false;
        let workers = lanes(
            heavy.len() + light.len(),
            heavy.len(),
            idle,
            cores,
            pressure,
        );
        self.cancel = Default::default();
        let cancel = self.cancel.clone();
        self.busy = Some(rx);
        let edits = self.edits.clone();
        std::thread::spawn(move || {
            // An embedded preview may be missing even on a nominally light
            // camera file. Serialize full RAW fallbacks across all lanes.
            let fallback = std::sync::Mutex::new(());
            let load = |path: &Path| {
                if crate::speed::cancelled(&cancel) {
                    return Err("Cancelled".into());
                }
                let edit = edits.get(&path);
                let key = cache
                    .as_ref()
                    .and_then(|_| crate::disk::Cache::key(&path))
                    .map(|k| k.edited(edit.as_ref()));
                if let (Some(cache), Some(k)) = (&cache, &key)
                    && let Some((img, _, _)) = cache.read(k, true)
                {
                    return Ok(tile(&img));
                }
                let img = if let Some(r) = edit {
                    crate::develop::edited_pixels(path, r, 224, &cancel)
                        .map(|i| crate::small_preview(&i))
                } else {
                    decode::browse(path, 224, &cancel, &mut None)
                        .map(|p| p.0)
                        .or_else(|e| {
                            if decode::raw(path) && !crate::speed::cancelled(&cancel) {
                                let _permit = fallback.lock().unwrap();
                                if crate::speed::cancelled(&cancel) {
                                    return Err(e);
                                }
                                decode::browser_fallback(path, 224, &cancel).map(|p| p.0)
                            } else {
                                Err(e)
                            }
                        })
                        .map(|i| i.thumbnail(224, 168).into_rgba8())
                };
                if !crate::speed::cancelled(&cancel)
                    && let (Some(cache), Some(k), Ok(img)) = (&cache, &key, &img)
                {
                    cache.write(k, true, img, "", "");
                }
                img.as_ref().map(tile).map_err(Clone::clone)
            };
            // One lane owns the large decoders. Other lanes steal small
            // images from a shared queue and deliver them independently.
            let light = std::sync::Mutex::new(light.into_iter());
            let work = |heavy: Vec<TileKey>| {
                if disk_only {
                    crate::speed::background_io();
                }
                let mut batch = Vec::new();
                let mut last = Instant::now();
                let mut first = true;
                let remaining = std::iter::from_fn(|| light.lock().unwrap().next());
                for key in heavy.into_iter().chain(remaining) {
                    if crate::speed::cancelled(&cancel) {
                        break;
                    }
                    let img = if let Some(jpeg) = &key.1
                        && edits.get(&key.0).is_none()
                    {
                        load(jpeg).or_else(|_| load(&key.0))
                    } else {
                        load(&key.0)
                    };
                    if crate::speed::cancelled(&cancel) {
                        break;
                    }
                    if disk_only {
                        continue;
                    }
                    batch.push((key, img));
                    // Deliver the first tile before reading another file. A
                    // fast cache hit must not wait behind the next slow decode
                    // just because it completed inside the batching window.
                    // Bound the work handed to a single UI poll even when
                    // cached tiles arrive faster than the time window expires.
                    if first || batch.len() >= 4 || last.elapsed() >= Duration::from_millis(5) {
                        if tx.send((std::mem::take(&mut batch), false)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                        first = false;
                        last = Instant::now();
                    }
                }
                if !batch.is_empty() && tx.send((batch, false)).is_ok() {
                    ctx.request_repaint();
                }
            };
            std::thread::scope(|scope| {
                for _ in 1..workers {
                    scope.spawn(|| work(Vec::new()));
                }
                work(heavy);
            });
            let _ = tx.send((Vec::new(), true));
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scan_pages_and_skips_unrelated_files() {
        let dir = std::env::temp_dir().join(format!("grainstride-scan-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut files = vec![];
        for i in 0..515 {
            let p = dir.join(format!("{i}.{}", if i == 514 { "txt" } else { "WebP" }));
            std::fs::File::create_new(&p).unwrap();
            files.push(p);
        }
        let pages: Vec<_> = scan(dir.clone(), Default::default(), false)
            .iter()
            .collect();
        for p in files {
            std::fs::remove_file(p).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
        assert!(pages.last().unwrap().done);
        assert!(pages.iter().all(|p| p.files.len() <= 256));
        assert_eq!(pages.iter().map(|p| p.files.len()).sum::<usize>(), 514);
    }
    #[test]
    #[ignore = "Requires FASTBRIDGE_FORMATS and a fresh isolated cache"]
    fn visible_grid_latency() {
        let path = PathBuf::from(std::env::var_os("FASTBRIDGE_FORMATS").unwrap());
        assert!(std::env::var_os("GRAINSTRIDE_CACHE_HOME").is_some());
        let mut files = decode::files(&path).unwrap();
        files.sort();
        assert!(!files.is_empty() && files.len() <= 64);
        let ctx = egui::Context::default();
        for pass in 0..2 {
            let cache = crate::disk::Cache::new().unwrap();
            let mut t = Thumbs::default();
            let mut first = None;
            let start = Instant::now();
            while t.len() < files.len() {
                let pending = files
                    .iter()
                    .filter(|p| t.get(p).is_none())
                    .take(VIEW_BATCH)
                    .cloned()
                    .collect();
                t.visible_batch(&ctx, pending, Some(cache.clone()));
                assert!(t.busy());
                while t.busy() {
                    assert!(start.elapsed() < Duration::from_secs(120));
                    t.poll(&ctx);
                    if t.len() > 0 {
                        first.get_or_insert_with(|| start.elapsed());
                    }
                    if t.busy() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            }
            println!(
                "grid pass={pass} count={} first={:?} all={:?}",
                t.len(),
                first.unwrap(),
                start.elapsed()
            );
            assert!(files.iter().all(|p| matches!(t.get(p), Some(Ok(_)))));
            let mut distant = Thumbs::default();
            while distant.sweep < files.len() {
                distant.warm_session(&ctx, &files, cache.clone(), false);
                while distant.busy() {
                    distant.poll(&ctx);
                    assert!(start.elapsed() < Duration::from_secs(120));
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            assert_eq!(distant.len(), 0);
            distant.clear();
            assert_eq!(distant.sweep, 0);
        }
    }

    #[test]
    fn sweep_reaches_both_ends_and_center_without_omissions() {
        for len in (0..=520).chain([999, 1000, 10003]) {
            let mut visited = vec![false; len];
            for at in 0..len {
                let index = sweep_index(at, len);
                assert!(!visited[index], "duplicate {index} at {at} for {len}");
                visited[index] = true;
            }
            assert!(visited.iter().all(|v| *v));
        }
        let first: Vec<_> = (0..24).map(|i| sweep_index(i, 500)).collect();
        assert_eq!(&first[..8], &(0..8).collect::<Vec<_>>());
        assert_eq!(&first[8..16], &(492..500).collect::<Vec<_>>());
        assert!((240..265).contains(&first[16]));
    }
    #[test]
    fn view_workers_respect_heavy_decoders_and_pressure() {
        assert!(!thumbnail_pressure(Some(339.9)));
        assert!(thumbnail_pressure(Some(340.)));
        assert!(thumbnail_pressure(None));
        assert_eq!(lanes(24, 0, false, 12, false), 6);
        assert_eq!(lanes(24, 0, false, 6, false), 3);
        assert_eq!(lanes(24, 0, true, 12, false), 2);
        assert_eq!(lanes(24, 24, false, 12, false), 1);
        assert_eq!(lanes(24, 23, false, 12, false), 2);
        assert_eq!(lanes(24, 0, false, 12, true), 1);
        assert_eq!(lanes(1, 0, false, 12, false), 1);
    }
    #[test]
    fn jumping_cancels_visible_work_and_interrupted_sweeps_resume() {
        let ctx = egui::Context::default();
        for idle in [false, true] {
            let mut t = Thumbs::default();
            let (tx, rx) = mpsc::channel();
            t.busy = Some(rx);
            t.idle = idle;
            t.sweep = 16;
            t.sweep_start = idle.then_some(8);
            t.cancel_idle();
            assert_eq!(crate::speed::cancelled(&t.cancel), idle);
            t.jump();
            assert!(crate::speed::cancelled(&t.cancel));
            assert_eq!(t.sweep, if idle { 8 } else { 16 });
            tx.send((
                vec![(TileKey("old.NEF".into(), None), Err("cancelled".into()))],
                false,
            ))
            .unwrap();
            tx.send((vec![], true)).unwrap();
            t.poll(&ctx);
            assert!(!t.busy());
            assert!(t.get(Path::new("old.NEF")).is_none());
        }
    }
    #[test]
    fn idle_scroll_targets_nearest_uncached_tiles_in_both_directions() {
        let files: Vec<PathBuf> = (0..500).map(|i| format!("{i}.jpg").into()).collect();
        let mut t = Thumbs::default();
        t.put(
            &egui::Context::default(),
            files[120].clone(),
            Err("bad".into()),
        );
        assert_eq!(t.neighbors(&files, 100..120, false, 5), files[121..129]);
        assert_eq!(t.neighbors(&files, 100..120, true, 5)[0], files[99]);
        assert_eq!(t.neighbors(&files, 480..500, false, 5)[0], files[479]);
        assert!(t.neighbors(&files, 0..200, false, 5).is_empty());
        assert!(t.neighbors(&files[..5], 0..5, false, 5).is_empty());
    }
    #[test]
    #[ignore = "Requires FASTBRIDGE_SESSION with at least 150 photos"]
    fn scrolling_session() {
        let path = PathBuf::from(std::env::var_os("FASTBRIDGE_SESSION").unwrap());
        let mut files = decode::files(&path).unwrap();
        files.sort();
        assert!(files.len() >= 150);
        let ctx = egui::Context::default();
        for predict in [false, true] {
            let mut t = Thumbs::default();
            let mut previous = 0;
            for position in [
                0, 24, 48, 72, 96, 72, 48, 288, 312, 336, 360, 384, 408, 432, 456, 476, 452, 428, 0,
            ] {
                let start = position * (files.len() - 24) / 476;
                let window = start..start + 24;
                let visible = &files[window.clone()];
                let now = Instant::now();
                let hits = visible
                    .iter()
                    .filter(|p| matches!(t.get(p), Some(Ok(_))))
                    .count();
                t.jump();
                let mut first = None;
                loop {
                    assert!(now.elapsed() < Duration::from_secs(60));
                    t.poll(&ctx);
                    if first.is_none() && visible.iter().any(|p| matches!(t.get(p), Some(Ok(_)))) {
                        first = Some(now.elapsed());
                    }
                    let missing: Vec<_> = visible
                        .iter()
                        .filter(|p| t.get(p).is_none())
                        .take(VIEW_BATCH)
                        .cloned()
                        .collect();
                    if missing.is_empty() {
                        break;
                    }
                    t.visible_batch(&ctx, missing, None);
                    std::thread::sleep(Duration::from_millis(1));
                }
                let elapsed = now.elapsed();
                println!(
                    "first,{predict},{start},{:.3}",
                    first.unwrap().as_secs_f64() * 1000.
                );
                assert!(visible.iter().all(|p| matches!(t.get(p), Some(Ok(_)))));
                println!(
                    "scroll,{predict},{start},{hits},{:.3},{:.2}",
                    elapsed.as_secs_f64() * 1000.,
                    crate::bench::working_set().unwrap_or_default()
                );
                // Model a half second reading captions, with a 150ms idle threshold.
                let pause = Instant::now();
                while pause.elapsed() < Duration::from_millis(500) {
                    t.poll(&ctx);
                    if predict && !t.busy() && pause.elapsed() >= Duration::from_millis(150) {
                        let queue = t.neighbors(&files, window.clone(), start < previous, 6);
                        if !queue.is_empty() {
                            t.idle_batch(&ctx, queue, None);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                previous = start;
            }
            t.cancel_idle();
            while t.busy() {
                t.poll(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    #[test]
    fn batch_poll_delivers_visible_tiles_together() {
        let mut t = Thumbs::default();
        let (tx, rx) = mpsc::sync_channel(1);
        t.busy = Some(rx);
        tx.send((
            (0..8)
                .map(|i| {
                    (
                        TileKey(format!("{i}.jpg").into(), None),
                        Err("unreadable".into()),
                    )
                })
                .collect(),
            true,
        ))
        .unwrap();
        t.poll(&egui::Context::default());
        assert_eq!(t.len(), 8);
        assert!(!t.busy());
    }
    #[test]
    fn polling_stops_after_bounded_chunks() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let (tx, rx) = mpsc::channel();
        t.busy = Some(rx);
        let mut n = 0;
        for size in [3, 4, 4, 4, 1] {
            let batch = (0..size)
                .map(|_| {
                    n += 1;
                    (TileKey(format!("{n}.jpg").into(), None), Err("bad".into()))
                })
                .collect();
            tx.send((batch, false)).unwrap();
        }
        tx.send((vec![], true)).unwrap();
        t.poll(&ctx);
        assert_eq!(t.len(), 15);
        assert!(t.busy());
        t.poll(&ctx);
        assert_eq!(t.len(), 16);
        assert!(!t.busy());
    }
    #[test]
    fn intermediate_delivery_keeps_worker_and_discards_stale_tail() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let (tx, rx) = mpsc::sync_channel(1);
        t.busy = Some(rx);
        let chunk = |path: &str| vec![(TileKey(path.into(), None), Err("bad".into()))];
        tx.send((chunk("first.jpg"), false)).unwrap();
        t.poll(&ctx);
        assert!(t.busy());
        assert_eq!(t.len(), 1);
        t.clear();
        assert!(crate::speed::cancelled(&t.cancel));
        tx.send((chunk("second.jpg"), false)).unwrap();
        t.poll(&ctx);
        assert!(t.busy());
        tx.send((chunk("last.jpg"), true)).unwrap();
        t.poll(&ctx);
        assert!(!t.busy());
        assert_eq!(t.len(), 0);
    }
    #[test]
    fn upgrade_attempts_preserve_tiles_and_do_not_repeat() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let path = PathBuf::from("tiny.png");
        let image = || egui::ColorImage::new([8, 8], egui::Color32::WHITE);
        t.put(&ctx, path.clone(), Ok(image()));
        let (tx, rx) = mpsc::channel();
        t.busy = Some(rx);
        t.upgrading = 400;
        tx.send((vec![(TileKey(path.clone(), None), Ok(image()))], true))
            .unwrap();
        t.poll(&ctx);
        assert_eq!(t.get(&path).unwrap().as_ref().unwrap().size(), [8, 8]);
        assert!(!t.upgrade_visible(&ctx, std::slice::from_ref(&path), 400));
        t.invalidate(std::slice::from_ref(&path));
        assert!(t.get(&path).is_none());
    }
    #[test]
    fn upgrade_promotes_visible_tile_by_evicting_stale_neighbor() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let path = PathBuf::from("visible.png");
        let key = TileKey(path.clone(), None);
        t.put(
            &ctx,
            path.clone(),
            Ok(egui::ColorImage::new([8, 8], egui::Color32::WHITE)),
        );
        t.put(
            &ctx,
            "stale.png".into(),
            Ok(egui::ColorImage::new([8, 8], egui::Color32::WHITE)),
        );
        // Simulate a full cache without allocating a large texture.
        let stale = TileKey("stale.png".into(), None);
        let extra = LIMIT - t.used;
        t.entries.get_mut(&stale).unwrap().cost += extra;
        t.used += extra;
        t.upgrade_protected.insert(key.clone());
        t.upgrading = 400;
        let (tx, rx) = mpsc::channel();
        t.busy = Some(rx);
        tx.send((
            vec![(
                key,
                Ok(egui::ColorImage::new([32, 32], egui::Color32::WHITE)),
            )],
            true,
        ))
        .unwrap();
        t.poll(&ctx);
        assert_eq!(t.get(&path).unwrap().as_ref().unwrap().size(), [32, 32]);
        assert!(t.get(Path::new("stale.png")).is_none());
        assert!(t.used <= LIMIT);
    }
    #[test]
    fn cancelled_upgrade_does_not_replace_or_mark_tile() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let path = PathBuf::from("photo.png");
        t.put(
            &ctx,
            path.clone(),
            Ok(egui::ColorImage::new([8, 8], egui::Color32::WHITE)),
        );
        let (tx, rx) = mpsc::channel();
        t.busy = Some(rx);
        t.idle = true;
        t.upgrading = 400;
        t.cancel_idle();
        tx.send((
            vec![(
                TileKey(path.clone(), None),
                Ok(egui::ColorImage::new([32, 32], egui::Color32::WHITE)),
            )],
            true,
        ))
        .unwrap();
        t.poll(&ctx);
        let entry = t.entries.get(&TileKey(path, None)).unwrap();
        assert_eq!(entry.upgraded, 0);
        assert_eq!(entry.tile.as_ref().unwrap().size(), [8, 8]);
    }
    #[test]
    fn obsolete_thumbnail_never_repopulates_folder() {
        let mut t = Thumbs::default();
        let (tx, rx) = mpsc::sync_channel(1);
        t.busy = Some(rx);
        t.clear();
        assert!(t.busy());
        tx.send((
            vec![(TileKey(PathBuf::from("stale.jpg"), None), Err("old".into()))],
            true,
        ))
        .unwrap();
        t.poll(&egui::Context::default());
        assert!(!t.busy());
        assert_eq!(t.len(), 0);
    }
    #[test]
    fn refreshing_one_folder_keeps_other_grids_cached() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let raw = PathBuf::from("second/a.NEF");
        t.put(&ctx, "main/a.NEF".into(), Err("retained".into()));
        let retained = t.used;
        t.put(&ctx, raw.clone(), Err("raw".into()));
        t.insert(
            &ctx,
            TileKey(raw.clone(), Some("second/a.JPG".into())),
            Err("cover".into()),
        );
        t.invalidate_folder(Path::new("second"));
        assert_eq!(t.used, retained);
        assert_eq!(t.len(), 1);
        assert!(t.get(Path::new("main/a.NEF")).is_some());
        assert!(t.get(&raw).is_none());
    }
    #[test]
    fn pane_overrides_share_lru_without_overwriting_main_tiles() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let raw = PathBuf::from("a.NEF");
        let jpg = PathBuf::from("a.JPG");
        t.pairs = std::sync::Arc::new([(raw.clone(), jpg.clone())].into());
        t.put(&ctx, raw.clone(), Err("paired".into()));
        t.insert(&ctx, TileKey(raw.clone(), None), Err("raw".into()));
        assert!(t.get_for(&raw, Some(Path::new("other.JPG"))).is_none());
        for i in 0..510 {
            t.put(&ctx, i.to_string().into(), Err("x".into()));
        }
        assert_eq!(t.get(&raw).unwrap().as_ref().err().unwrap(), "paired");
        t.put(&ctx, "extra".into(), Err("x".into()));
        assert_eq!(t.len(), 512);
        assert!(t.get_for(&raw, None).is_none());
        assert_eq!(
            t.get_for(&raw, Some(&jpg)).unwrap().as_ref().err().unwrap(),
            "paired"
        );
    }

    #[test]
    fn pane_worker_preserves_requested_pair_and_falls_back_to_real_raw() {
        let src = Path::new("samples/Nikon D40X.NEF");
        if !src.exists() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("fastbridge-dual-thumbs-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let raw = dir.join("test.NEF");
        std::fs::copy(src, &raw).unwrap();
        let jpg = dir.join("test.JPG");
        image::RgbImage::new(32, 8).save(&jpg).unwrap();
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let wait = |t: &mut Thumbs| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while t.busy() {
                assert!(Instant::now() < deadline);
                t.poll(&ctx);
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        t.request_for(&ctx, raw.clone(), None, Some(jpg.clone()));
        t.request(&ctx, raw.clone(), None);
        wait(&mut t);
        assert_eq!(t.len(), 1);
        assert!(t.get(&raw).is_none());
        let pair_size = t
            .get_for(&raw, Some(&jpg))
            .unwrap()
            .as_ref()
            .unwrap()
            .size();
        assert_eq!(pair_size[0], pair_size[1] * 4);
        t.request(&ctx, raw.clone(), None);
        t.pairs = std::sync::Arc::new([(raw.clone(), jpg.clone())].into());
        wait(&mut t);
        assert_eq!(t.len(), 2);
        let raw_size = t.get_for(&raw, None).unwrap().as_ref().unwrap().size();
        assert_ne!(pair_size, raw_size);
        assert_eq!(t.get(&raw).unwrap().as_ref().unwrap().size(), pair_size);
        t.invalidate(std::slice::from_ref(&jpg));
        assert_eq!((t.len(), t.used), (0, 0));
        std::fs::remove_file(&jpg).unwrap();
        t.request(&ctx, raw.clone(), None);
        wait(&mut t);
        assert_eq!(t.get(&raw).unwrap().as_ref().unwrap().size(), raw_size);
        t.request_for(&ctx, raw.clone(), None, None);
        t.invalidate(std::slice::from_ref(&raw));
        wait(&mut t);
        assert_eq!((t.len(), t.used), (0, 0));
        std::fs::remove_file(raw).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn thumbnail_budget_evicts_old_entries() {
        let ctx = egui::Context::default();
        let mut t = Thumbs::default();
        let capacity = LIMIT / (224 * 168 * 4);
        for i in 0..=capacity {
            t.put(
                &ctx,
                i.to_string().into(),
                Ok(egui::ColorImage::new([224, 168], egui::Color32::GRAY)),
            );
        }
        assert!(t.used <= LIMIT);
        assert!(t.get(Path::new("0")).is_none());
        assert!(t.get(Path::new(&capacity.to_string())).is_some());
    }
}
