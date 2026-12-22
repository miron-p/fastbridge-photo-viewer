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
    entry
        .metadata()
        .is_ok_and(|m| m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) == 0)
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
const LIMIT: usize = 16 * 1024 * 1024;
type Tile = Result<egui::TextureHandle, String>;
struct Entry {
    tile: Tile,
    seen: u64,
    cost: usize,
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
type Delivery = (TileKey, Result<egui::ColorImage, String>);
#[derive(Default)]
pub struct Thumbs {
    pub pairs: crate::speed::Pairs,
    pub edits: crate::develop::Edits,
    entries: HashMap<TileKey, Entry>,
    used: usize,
    tick: u64,
    busy: Option<Receiver<Delivery>>,
    discard: bool,
}
pub fn tile(img: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img)
}
impl Thumbs {
    // Keep ownership of any in-flight job across directory changes. No
    // obsolete result enters the new cache or creates a second worker.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.used = 0;
        self.discard = self.busy.is_some();
    }
    // A second-pane refresh may follow an external edit or file replacement.
    // Visit only the bounded tile cache, even for a very large folder.
    pub fn invalidate_folder(&mut self, folder: &Path) {
        self.entries.retain(|key, entry| {
            if key.0.parent() == Some(folder) {
                self.used -= entry.cost;
                false
            } else {
                true
            }
        });
        self.discard = self.busy.is_some();
    }
    pub fn invalidate(&mut self, paths: &[PathBuf]) {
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
        self.discard = self.busy.is_some();
    }
    pub fn len(&self) -> usize {
        self.entries.len()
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
                seen: self.tick,
            },
        );
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok((p, img)) => {
                    self.busy = None;
                    if !self.discard && !self.entries.contains_key(&p) {
                        self.insert(ctx, p, img);
                    }
                    self.discard = false;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.busy = None,
                _ => {}
            }
        }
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
        let key = TileKey(path, pair);
        if self.busy.is_some() || self.entries.contains_key(&key) {
            return;
        }
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.discard = false;
        self.busy = Some(rx);
        let edits = self.edits.clone();
        std::thread::spawn(move || {
            let load = |path: &Path| {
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
                    crate::develop::edited_pixels(&path, r, 224, &Default::default())
                        .map(|i| crate::small_preview(&i))
                } else {
                    decode::browse(&path, 224, &Default::default(), &mut None)
                        .map(|p| p.0)
                        .or_else(|e| {
                            if decode::raw(&path) {
                                decode::load(&path, false)
                            } else {
                                Err(e)
                            }
                        })
                        .map(|i| i.thumbnail(224, 168).into_rgba8())
                };
                if let (Some(cache), Some(k), Ok(img)) = (&cache, &key, &img) {
                    cache.write(k, true, img, "", "");
                }
                img.as_ref().map(tile).map_err(Clone::clone)
            };
            let img = if let Some(jpeg) = &key.1
                && edits.get(&key.0).is_none()
            {
                load(jpeg).or_else(|_| load(&key.0))
            } else {
                load(&key.0)
            };
            let _ = tx.send((key, img));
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
    fn obsolete_thumbnail_never_repopulates_folder() {
        let mut t = Thumbs::default();
        let (tx, rx) = mpsc::sync_channel(1);
        t.busy = Some(rx);
        t.clear();
        assert!(t.busy());
        tx.send((TileKey(PathBuf::from("stale.jpg"), None), Err("old".into())))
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
        for i in 0..150 {
            t.put(
                &ctx,
                i.to_string().into(),
                Ok(egui::ColorImage::new([224, 168], egui::Color32::GRAY)),
            );
        }
        assert!(t.used <= LIMIT);
        assert!(t.get(Path::new("0")).is_none());
        assert!(t.get(Path::new("149")).is_some());
    }
}
