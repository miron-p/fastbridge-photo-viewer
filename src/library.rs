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
pub fn scan(path: PathBuf, ctx: egui::Context, recursive: bool) -> Receiver<Page> {
    let (tx, rx) = mpsc::sync_channel(3);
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
type Delivery = (PathBuf, Result<egui::ColorImage, String>);
#[derive(Default)]
pub struct Thumbs {
    pub pairs: crate::speed::Pairs,
    pub edits: crate::develop::Edits,
    entries: HashMap<PathBuf, Entry>,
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
    pub fn invalidate(&mut self, paths: &[PathBuf]) {
        for p in paths {
            if let Some(e) = self.entries.remove(p) {
                self.used -= e.cost;
            }
        }
        self.discard = self.busy.is_some();
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }
    pub fn get(&mut self, path: &Path) -> Option<&Tile> {
        self.tick += 1;
        let entry = self.entries.get_mut(path)?;
        entry.seen = self.tick;
        Some(&entry.tile)
    }
    pub fn put(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        img: Result<egui::ColorImage, String>,
    ) {
        let cost = img.as_ref().map_or(0, |i| i.pixels.len() * 4);
        if let Some(old) = self.entries.remove(&path) {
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
            path,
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
                        self.put(ctx, p, img);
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
        if self.busy.is_some() || self.entries.contains_key(&path) {
            return;
        }
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.discard = false;
        self.busy = Some(rx);
        let edits = self.edits.clone();
        let pair = self.pairs.get(&path).cloned();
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
            let img = if let Some(jpeg) = pair
                && edits.get(&path).is_none()
            {
                load(&jpeg).or_else(|_| load(&path))
            } else {
                load(&path)
            };
            let _ = tx.send((path, img));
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
        tx.send((PathBuf::from("stale.jpg"), Err("old".into())))
            .unwrap();
        t.poll(&egui::Context::default());
        assert!(!t.busy());
        assert_eq!(t.len(), 0);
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
