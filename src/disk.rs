//! Disposable, versioned RGBA proxies. Cache failures never affect source files.
use std::{
    fs,
    hash::{Hash, Hasher},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};
const MAGIC: &[u8; 8] = b"GRAIN004";
// Long vector recipes can exceed the old 64 KiB cache identity limit.
const MAX_IDENTITY: usize = 512 * 1024;
const MAX_ENTRY: u64 = 28 * 1024 * 1024;

static SERIAL: AtomicU64 = AtomicU64::new(0);
#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    path: PathBuf,
    size: u64,
    modified: u128,
    edge: u32,
    revision: Option<String>,
}
impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.path.hash(h);
        self.size.hash(h);
        self.modified.hash(h);
        self.edge.hash(h);
        if let Some(r) = &self.revision {
            if self
                .path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dng"))
            {
                b"linear-dng-3".hash(h);
            }
            r.hash(h);
        }
    }
}
impl Key {
    pub fn unchanged(&self, path: &Path) -> bool {
        Cache::key(path).is_some_and(|k| {
            k.path == self.path && k.size == self.size && k.modified == self.modified
        })
    }
    pub fn at(mut self, edge: u32) -> Self {
        self.edge = edge;
        self
    }
    pub(crate) fn raw_hq(mut self, hq: bool) -> Self {
        if hq && self.revision.is_none() {
            self.revision = Some("camera-raw-hq-v1".into());
        }
        self
    }
    pub fn edited(mut self, r: Option<&crate::develop::Recipe>) -> Self {
        self.revision = r.map(|v| serde_json::to_string(v).expect("serializable recipe"));
        if r.is_some_and(|v| {
            (v.soft_tone && v.blacks > 0.) || (v.display_chroma && v.vibrance > 0.)
        }) && let Some(key) = self.revision.as_mut()
        {
            key.push_str("/tone-2");
        }
        self
    }
    // Deliver uses the processed RAW even when Browse displays a paired JPEG.
    // Keep these display-only pixels distinct from Browse and export data.
    pub(crate) fn delivery(
        self,
        recipe: &crate::develop::Recipe,
        id: crate::metadata::PhotoId,
    ) -> Self {
        let mut key = self.at(1600).edited(Some(recipe));
        if let Some(revision) = &mut key.revision {
            revision.push_str(&format!("/delivery-1/{id:?}"));
        }
        key
    }
    fn valid(&self) -> bool {
        self.unchanged(&self.path)
    }
}
#[derive(Clone)]
pub struct Cache {
    policy: std::sync::Arc<std::sync::RwLock<Policy>>,
    credit: std::sync::Arc<std::sync::Mutex<u64>>,
    root: PathBuf,
    limit: std::sync::Arc<AtomicU64>,
}
#[derive(Default)]
struct Policy {
    disabled: bool,
    excluded: Vec<PathBuf>,
}
impl Policy {
    fn allows(&self, path: &Path) -> bool {
        !self.disabled
            && (self.excluded.is_empty() || !self.excluded.iter().any(|dir| path.starts_with(dir)))
    }
}
fn owned(path: &Path) -> bool {
    path.extension().is_some_and(|s| s == "proxy")
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
impl Cache {
    pub fn new() -> Option<Self> {
        let base = std::env::var_os("GRAINSTRIDE_CACHE_HOME")
            .or_else(crate::portable::data)
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|p| {
                    PathBuf::from(p).join(if cfg!(target_os = "macos") {
                        "Library/Caches"
                    } else {
                        ".cache"
                    })
                })
            })?;
        let root = base.join("Grainstride").join("proxies-v3");
        fs::create_dir_all(&root).ok()?;
        let cache = Self {
            policy: Default::default(),
            credit: Default::default(),
            root,
            limit: std::sync::Arc::new(AtomicU64::new(
                std::env::var("GRAINSTRIDE_CACHE_BYTES")
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(3 << 30),
            )),
        };
        (cache.limit.load(Ordering::Relaxed) > 0).then_some(cache)
    }
    // Every clone (including workers already decoding) shares this gate.
    // Key paths are canonical, including Windows verbatim prefixes.
    pub(crate) fn set_policy(&self, enabled: bool, folders: &std::collections::HashSet<PathBuf>) {
        let excluded = folders
            .iter()
            .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
            .collect();
        *self.policy.write().unwrap_or_else(|e| e.into_inner()) = Policy {
            disabled: !enabled,
            excluded,
        };
    }
    pub(crate) fn allows(&self, k: &Key) -> bool {
        self.policy
            .read()
            .is_ok_and(|policy| policy.allows(&k.path))
    }
    pub fn set_budget(&self, gib: u64) {
        if std::env::var_os("GRAINSTRIDE_CACHE_BYTES").is_none() {
            self.limit.store(gib.clamp(1, 32) << 30, Ordering::Relaxed);
        }
        let cache = self.clone();
        std::thread::spawn(move || cache.prune());
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn key(path: &Path) -> Option<Key> {
        let path = fs::canonicalize(path).ok()?;
        let m = fs::metadata(&path).ok()?;
        if !m.is_file() {
            return None;
        }
        Some(Key {
            path,
            size: m.len(),
            edge: 2560,
            revision: None,
            modified: m
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_nanos(),
        })
    }
    fn file(&self, k: &Key, t: bool) -> PathBuf {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        k.hash(&mut h);
        t.hash(&mut h);
        self.root.join(format!("{:016x}.proxy", h.finish()))
    }
    pub(crate) fn remove_current(&self, k: &Key, t: bool) -> std::io::Result<()> {
        match fs::remove_file(self.file(k, t)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
    fn identity(k: &Key) -> Vec<u8> {
        format!(
            "{:?}\n{}\n{}\n{}{}",
            k.path,
            k.size,
            k.modified,
            k.edge,
            k.revision.as_deref().unwrap_or("")
        )
        .into_bytes()
    }
    pub fn read(&self, k: &Key, t: bool) -> Option<(image::RgbaImage, String, String)> {
        // The thumbnail worker just derived this key from the source.
        // Validate once more on a hit, after the potentially slow read.
        let hit = self.read_payload(k, t)?;
        k.valid().then_some(hit)
    }
    // Callers deriving a fresh Key and rechecking the source at completion
    // need no extra filesystem round trips inside this decoder.
    pub fn read_payload(&self, k: &Key, t: bool) -> Option<(image::RgbaImage, String, String)> {
        if !self.allows(k) {
            return None;
        }
        let mut f = fs::File::open(self.file(k, t)).ok()?;
        let len = f.metadata().ok()?.len();
        if !(32..=MAX_ENTRY).contains(&len) {
            return None;
        }
        let mut header = [0u8; 32];
        f.read_exact(&mut header).ok()?;
        if &header[..8] != MAGIC {
            return None;
        }
        let n = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as usize;
        let (w, h, a, b, c) = (n(8), n(12), n(16), n(20), n(24));
        if header[28] != u8::from(t) {
            return None;
        }
        let pixels = w.checked_mul(h)?.checked_mul(4)?;
        if w == 0
            || h == 0
            || w > k.edge as usize
            || h > k.edge as usize
            || (t && (w > 224 || h > 168))
            || a > MAX_IDENTITY
            || b > 1048576
            || c > 65536
        {
            return None;
        }
        let prefix = 32usize.checked_add(a)?.checked_add(b)?.checked_add(c)?;
        let packed = match header[29] {
            0 => false,
            1 if t || k.edge <= 1024 => true,
            _ => return None,
        };
        let payload = (len as usize).checked_sub(prefix)?;
        let total = prefix.checked_add(pixels)?;
        if (!packed && total as u64 != len) || (packed && payload > pixels) {
            return None;
        }
        let mut data = vec![0; a + b + c];
        f.read_exact(&mut data).ok()?;
        if data[..a] != Self::identity(k) {
            return None;
        }
        let metadata = String::from_utf8(data[a..a + b].to_vec()).ok()?;
        let dims = String::from_utf8(data[a + b..a + b + c].to_vec()).ok()?;
        let mut img = image::RgbaImage::new(w as u32, h as u32);
        if packed {
            let mut encoded = vec![0; payload];
            f.read_exact(&mut encoded).ok()?;
            crate::packed::decode(&encoded, &mut img)?;
        } else {
            f.read_exact(&mut img).ok()?;
        }
        Some((img, metadata, dims))
    }
    pub fn write(&self, k: &Key, t: bool, img: &image::RgbaImage, metadata: &str, dims: &str) {
        if !self.allows(k) {
            return;
        }
        let id = Self::identity(k);
        let compressed = if t || k.edge <= 1024 {
            crate::packed::encode(img).filter(|bytes| bytes.len() < img.len())
        } else {
            None
        };
        let pixels = compressed.as_deref().unwrap_or(img.as_raw());
        let len = 32 + id.len() + metadata.len() + dims.len() + pixels.len();
        if len as u64 > self.limit.load(Ordering::Relaxed).min(MAX_ENTRY)
            || id.len() > MAX_IDENTITY
            || metadata.len() > 1048576
            || dims.len() > 65536
            || !k.valid()
        {
            return;
        }
        let dest = self.file(k, t);
        let temp = self.root.join(format!(
            "{}.{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let Ok(mut f) = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        else {
            return;
        };
        let result = (|| -> std::io::Result<()> {
            // Issue one small write for the entire header and identity.
            // Keep the large pixel buffer separate to avoid copying it.
            let mut prefix = Vec::with_capacity(len - pixels.len());
            prefix.extend_from_slice(MAGIC);
            for v in [
                img.width(),
                img.height(),
                id.len() as u32,
                metadata.len() as u32,
                dims.len() as u32,
            ] {
                prefix.extend_from_slice(&v.to_le_bytes());
            }
            prefix.extend_from_slice(&[u8::from(t), u8::from(compressed.is_some()), 0, 0]);
            prefix.extend_from_slice(&id);
            prefix.extend_from_slice(metadata.as_bytes());
            prefix.extend_from_slice(dims.as_bytes());
            f.write_all(&prefix)?;
            f.write_all(pixels)?;
            f.flush()?;
            drop(f);
            if !self.allows(k) {
                return Err(std::io::Error::other("Caching disabled"));
            }
            fs::rename(&temp, &dest)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        if result.is_ok() {
            self.account(len as u64);
        }
    }
    // Budget on bytes rather than rescanning the entire directory for
    // every eight photos. Count replacements conservatively as new writes.
    // Charge clones together and periodically reconcile other processes.
    fn account(&self, bytes: u64) {
        let mut credit = self.credit.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(left) = credit.checked_sub(bytes) {
            *credit = left;
        } else {
            *credit = self.reconcile();
        }
    }
    pub fn prune(&self) {
        let mut credit = self.credit.lock().unwrap_or_else(|e| e.into_inner());
        *credit = self.reconcile();
    }
    fn reconcile(&self) -> u64 {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return 0;
        };
        let mut files: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !owned(&p) {
                    return None;
                }
                let m = e.metadata().ok()?;
                if !m.is_file() {
                    return None;
                }
                Some((m.modified().unwrap_or(UNIX_EPOCH), m.len(), p))
            })
            .collect();
        let mut size: u64 = files.iter().map(|f| f.1).sum();
        let limit = self.limit.load(Ordering::Relaxed);
        if size > limit {
            // Evict a small batch at the boundary to prevent a rescan
            // on every write once the cache reaches its target.
            let goal = limit.saturating_sub((limit / 32).min(96 << 20));
            files.sort_unstable_by_key(|f| f.0);
            for (_, len, p) in files {
                if size <= goal {
                    break;
                }
                if fs::remove_file(p).is_ok() {
                    size = size.saturating_sub(len);
                }
            }
        }
        limit.saturating_sub(size).min(128 << 20)
    }
    pub(crate) fn inventory(&self, clear: bool) -> String {
        let mut bytes = [0u64; 2];
        let mut skipped = 0;
        let Ok(entries) = fs::read_dir(&self.root) else {
            return "Cache unavailable".into();
        };
        for entry in entries.flatten() {
            if !owned(&entry.path()) || !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let mut h = [0; 29];
            if fs::File::open(entry.path())
                .and_then(|mut f| f.read_exact(&mut h))
                .is_err()
                || &h[..8] != MAGIC
                || h[28] > 1
            {
                skipped += 1;
                continue;
            }
            if clear && h[28] == 0 {
                if fs::remove_file(entry.path()).is_ok() {
                    continue;
                }
                skipped += 1;
            }
            bytes[h[28] as usize] += entry.metadata().map_or(0, |m| m.len());
        }
        format!(
            "Previews {:.1} MiB   Thumbnails {:.1} MiB   Skipped {skipped}",
            bytes[0] as f64 / 1048576.,
            bytes[1] as f64 / 1048576.
        )
    }
    pub fn clear(&self) {
        if let Ok(entries) = fs::read_dir(&self.root) {
            for e in entries.flatten() {
                if owned(&e.path()) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delivery_pixels_are_isolated_by_file_and_edits() {
        let root = std::env::temp_dir().join(format!("delivery-cache-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let cache = Cache {
            root: root.clone(),
            credit: Default::default(),
            policy: Default::default(),
            limit: std::sync::Arc::new(AtomicU64::new(1024 * 1024)),
        };
        let path = root.join("sample.nef");
        fs::write(&path, b"photo").unwrap();
        let source = Cache::key(&path).unwrap();
        assert!(source.clone().raw_hq(true) != source);
        assert!(source.clone().raw_hq(false) == source);
        let mut recipe = crate::develop::Recipe::default();
        let id = (1, 23, 5, 6);
        let key = source.clone().delivery(&recipe, id);
        let image = image::RgbaImage::from_pixel(17, 16, image::Rgba([6, 9, 2, 255]));
        cache.write(&key, false, &image, "", "");
        assert_eq!(cache.read(&key, false).unwrap().0, image);
        let miss = |key| assert!(cache.read(&key, false).is_none());
        miss(source.clone().at(1600).edited(Some(&recipe)));
        miss(source.clone().delivery(&recipe, (1, 45, 5, 6)));
        recipe.crop = [0.1, 0., 0.1, 0.];
        miss(source.delivery(&recipe, id));
        cache.set_policy(false, &Default::default());
        miss(key.clone());
        cache.set_policy(true, &Default::default());
        cache.write(&key, true, &image, "", "");
        cache.inventory(true);
        assert!(cache.read(&key, false).is_none());
        assert_eq!(cache.read(&key, true).unwrap().0, image);
        assert_eq!(fs::read(&path).unwrap(), b"photo");
        fs::write(cache.file(&key, false), b"truncated").unwrap();
        miss(key);
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn byte_budget_is_shared_and_reconciles_other_writers() {
        let dir = std::env::temp_dir().join(format!("grain-credit-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let cache = Cache {
            root: dir.clone(),
            credit: Default::default(),
            policy: Default::default(),
            limit: std::sync::Arc::new(AtomicU64::new(1024)),
        };
        let file = dir.join("0123456789abcdef.proxy");
        fs::write(&file, [0; 500]).unwrap();
        cache.prune();
        assert_eq!(*cache.credit.lock().unwrap(), 524);
        cache.clone().account(201);
        assert_eq!(*cache.credit.lock().unwrap(), 323);
        fs::write(&file, [1; 1200]).unwrap();
        cache.account(324);
        assert!(!file.exists());
        assert_eq!(*cache.credit.lock().unwrap(), 1024);
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn per_file_policy_applies_to_existing_workers_and_only_excluded_trees() {
        let folder = std::env::temp_dir().join(format!("grain-policy-{}", std::process::id()));
        let excluded = folder.join("private");
        fs::create_dir_all(excluded.join("nested")).unwrap();
        let cache = Cache {
            root: folder.clone(),
            limit: std::sync::Arc::new(AtomicU64::new(4096)),
            policy: Default::default(),
            credit: Default::default(),
        };
        let worker = cache.clone();
        let file = excluded.join("nested/a.jpg");
        let sibling = folder.join("private2.jpg");
        fs::write(&file, b"a").unwrap();
        fs::write(&sibling, b"b").unwrap();
        let key = Cache::key(&file).unwrap();
        let other = Cache::key(&sibling).unwrap();
        let img = image::RgbaImage::new(3, 3);
        worker.write(&key, true, &img, "", "");
        cache.set_policy(true, &[excluded].into());
        assert!(worker.read(&key, true).is_none());
        worker.write(&key, false, &img, "", "");
        assert!(!cache.file(&key, false).exists());
        assert!(worker.allows(&other));
        cache.set_policy(false, &Default::default());
        assert!(!worker.allows(&other));
        cache.set_policy(true, &Default::default());
        assert!(worker.read(&key, true).is_some());
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn roundtrip_stale_malformed_eviction() {
        let root = std::env::temp_dir().join(format!(
            "grain-cache-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("source");
        fs::write(&source, b"source").unwrap();
        let cache = Cache {
            policy: Default::default(),
            credit: Default::default(),
            root: root.clone(),
            limit: std::sync::Arc::new(AtomicU64::new(4096)),
        };
        let k = Cache::key(&source).unwrap();
        let img = image::RgbaImage::new(3, 2);
        cache.write(&k, false, &img, "meta", "3x2");
        let (got, m, d) = cache.read(&k, false).unwrap();
        assert_eq!(got, img);
        assert!(cache.read(&k.clone().at(1024), false).is_none());
        assert_eq!((m.as_str(), d.as_str()), ("meta", "3x2"));
        assert!(cache.read(&k, true).is_none());
        let adjusted = k.clone().edited(Some(&crate::develop::Recipe {
            exposure: 1.,
            ..Default::default()
        }));
        assert!(cache.read(&adjusted, false).is_none());
        cache.write(&adjusted, false, &img, "edited", "3x2");
        assert_eq!(cache.read(&adjusted, false).unwrap().1, "edited");
        assert_eq!(cache.read(&k, false).unwrap().1, "meta");
        let grid = k.clone().at(1024);
        let opaque = image::RgbaImage::from_pixel(32, 16, image::Rgba([90, 210, 43, 255]));
        cache.write(&grid, false, &opaque, "", "");
        assert_eq!(cache.read(&grid, false).unwrap().0, opaque);
        assert!(cache.file(&grid, false).metadata().unwrap().len() < opaque.len() as u64);
        cache.write(&k, true, &opaque, "", "");
        assert_eq!(cache.read(&k, true).unwrap().0, opaque);
        fs::write(cache.file(&k, false), b"broken").unwrap();
        assert!(cache.read(&k, false).is_none());
        cache.write(&k, false, &img, "", "");
        fs::write(&source, b"changed size").unwrap();
        assert!(cache.read(&k, false).is_none());
        cache.limit.store(0, Ordering::Relaxed);
        cache.prune();
        assert!(!cache.file(&k, false).exists());
        let _ = fs::remove_dir_all(root);
    }
}
