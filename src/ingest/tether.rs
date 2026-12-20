//! Manual-shutter review. Never send capture or remove requests from this mode.
use super::*;
pub(super) const ACTION: &str = "--wait-event-and-download=900s";

#[derive(Default)]
pub(super) struct Live {
    pub frame: Option<egui::ColorImage>,
    pub label: String,
}
#[derive(Default)]
struct Watch {
    pending: HashMap<PathBuf, Id>,
    ready: HashMap<PathBuf, Id>,
    latest: u64,
}
fn sequence(path: &Path) -> Option<u64> {
    if !decode::supported(path) {
        return None;
    }
    let digits = path.file_stem()?.to_str()?.strip_prefix("frame-")?;
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
impl Watch {
    // The CLI may still be writing a frame. Wait for two matching samples,
    // ignore its scratch files and verify identity again after decoding.
    fn poll(&mut self, dir: &Path, w: &Work) -> Result<()> {
        let mut next = HashMap::new();
        let mut newest = None;
        let mut seen = 0usize;
        for entry in fs::read_dir(dir).map_err(err)? {
            w.active()?;
            let entry = entry.map_err(err)?;
            let path = entry.path();
            let Some(number) = sequence(&path) else {
                continue;
            };
            seen += 1;
            if seen > 50000 {
                return Err("Session exceeds 50,000 frames".into());
            }
            self.latest = self.latest.max(number);
            if number < self.latest && self.ready.contains_key(&path) {
                continue;
            }
            let Ok(id) = identity(&path) else {
                self.ready.remove(&path);
                continue;
            };
            if self.ready.get(&path) == Some(&id) {
                continue;
            }
            self.ready.remove(&path);
            if id.2 == 0 {
                continue;
            }
            if self.pending.get(&path) == Some(&id) {
                if newest.as_ref().is_none_or(|(last, _, _)| number > *last) {
                    newest = Some((number, path.clone(), id));
                }
                self.ready.insert(path, id);
            } else {
                next.insert(path, id);
            }
        }
        self.pending = next;
        w.count.store(self.ready.len(), Ordering::Relaxed);
        if let Some((_, path, id)) = newest {
            let frame = decode::browse(&path, 1024, &w.stop, &mut None)
                .ok()
                .map(|(img, _)| {
                    let pixels = if img.width() > 1024 || img.height() > 1024 {
                        img.thumbnail(1024, 1024)
                    } else {
                        img
                    }
                    .to_rgba8();
                    egui::ColorImage::from_rgba_unmultiplied(
                        [pixels.width() as usize, pixels.height() as usize],
                        pixels.as_raw(),
                    )
                });
            if check(&path, id).is_err() {
                self.ready.remove(&path);
                return Ok(());
            }
            let mut live = w.live.lock().unwrap();
            live.label = if frame.is_some() {
                crate::name(&path)
            } else {
                format!("Preview unavailable • {}", crate::name(&path))
            };
            live.frame = frame;
        }
        Ok(())
    }
    fn finish(self, dir: PathBuf, stopped: bool) -> Result<Outcome> {
        let settings = Settings {
            root: dir.clone(),
            ..Default::default()
        };
        let mut files = scan(&settings, &Work::default())?;
        // A transfer can pause for longer than two polls. gphoto2 downloads
        // serially. After cancellation verify the last numbered frame through
        // the full decoder, even when its embedded preview was readable.
        let last = files.iter().filter_map(|entry| sequence(&entry.src)).max();
        // Never offer a last, still-changing download after force-stop.
        files.retain(|entry| {
            let Some(number) = sequence(&entry.src) else {
                return false;
            };
            !stopped
                || self.ready.get(&entry.src) == Some(&entry.id)
                    && (Some(number) != last
                        || (decode::linear_settings(
                            &entry.src,
                            &Default::default(),
                            Default::default(),
                        )
                        .is_ok()
                            && check(&entry.src, entry.id).is_ok()))
        });
        if files.is_empty() {
            return Err(format!(
                "No settled photographs. Check staging at {}",
                dir.display()
            ));
        }
        Ok(Outcome::Camera(dir, files))
    }
}
pub(super) fn monitor(mut child: std::process::Child, dir: PathBuf, w: &Work) -> Result<Outcome> {
    let mut watch = Watch::default();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return watch.finish(dir, false),
            Ok(Some(_)) => {
                return Err(format!(
                    "Tethering ended unexpectedly. Check the camera and {}",
                    dir.display()
                ));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{e} • Check {}", dir.display()));
            }
            Ok(None) => {}
        }
        if let Err(e) = watch.poll(&dir, w).and_then(|_| w.active()) {
            let _ = child.kill();
            let _ = child.wait();
            if speed::cancelled(&w.stop) {
                return watch.finish(dir, true);
            }
            return Err(format!("{e} • Check {}", dir.display()));
        }
        thread::sleep(Duration::from_millis(330));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_tether_ignores_incomplete_files_and_retains_originals() {
        let dir = std::env::temp_dir().join(format!(
            "grain-tether-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let one = dir.join("frame-000001.png");
        let two = dir.join("frame-000002.png");
        let held = dir.join("frame-000003.png");
        let tmp = dir.join("tmpfile7");
        fs::write(&tmp, b"partial").unwrap();
        image::RgbImage::from_pixel(13, 8, image::Rgb([42, 34, 120]))
            .save(&one)
            .unwrap();
        let w = Work::default();
        let mut watch = Watch::default();
        watch.poll(&dir, &w).unwrap();
        assert_eq!(w.count.load(Ordering::Relaxed), 0);
        watch.poll(&dir, &w).unwrap();
        assert_eq!(w.count.load(Ordering::Relaxed), 1);
        assert!(w.live.lock().unwrap().frame.is_some());
        fs::copy(&one, &two).unwrap();
        watch.poll(&dir, &w).unwrap();
        fs::write(&held, b"unfinished").unwrap();
        watch.poll(&dir, &w).unwrap();
        assert_eq!(w.live.lock().unwrap().label, "frame-000002.png");
        watch.poll(&dir, &w).unwrap();
        assert!(watch.ready.contains_key(&held));
        fs::write(&two, b"changed after preview").unwrap();
        let Outcome::Camera(_, files) = watch.finish(dir.clone(), true).unwrap() else {
            panic!("Missing review")
        };
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].src, one);
        for path in [one, two, held, tmp] {
            assert!(path.exists());
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
}
