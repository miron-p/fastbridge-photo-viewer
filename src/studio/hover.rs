//! One optional, debounced reader. Never move selection or claim the foreground queue.
use super::*;
use mirror::{Frame, Source};
use std::time::Duration;

const DWELL: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct Peek {
    hit: bool,
    target: Option<(PathBuf, Instant)>,
    pending: Option<(speed::Cancel, mpsc::Receiver<Option<Arc<RgbaImage>>>)>,
    pub(super) ready: Option<Option<Arc<RgbaImage>>>,
    serial: u64,
}

impl Drop for Peek {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Session {
    #[inline]
    pub(crate) fn tracks_pointer(&self) -> bool {
        self.mirror && self.routing.follows_pointer()
    }

    #[inline]
    pub(crate) fn pointer_tile(&mut self, response: &egui::Response, path: &Path) {
        if self.tracks_pointer() && response.hovered() {
            self.point_at(path);
            if self
                .hover
                .as_ref()
                .is_some_and(|p| matches!(p.ready, Some(Some(_))))
                && response
                    .ctx
                    .input(|i| i.pointer.button_pressed(egui::PointerButton::Middle))
            {
                self.routing.lock_pointer();
            }
        }
    }

    fn point_at(&mut self, path: &Path) {
        let peek = self.hover.get_or_insert_with(Default::default);
        peek.hit = true;
        if peek.target.as_ref().is_none_or(|(p, _)| p != path) {
            peek.cancel();
            peek.target = Some((path.to_owned(), Instant::now()));
        }
    }
}

impl Peek {
    fn cancel(&mut self) {
        if let Some((token, _)) = &self.pending {
            speed::stop(token);
        }
        self.target = None;
        self.ready = None;
    }

    fn poll(&mut self) {
        if let Some((token, rx)) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            if !speed::cancelled(token) {
                self.ready = Some(result);
                self.serial = self.serial.wrapping_add(1);
            }
            self.pending = None;
        }
    }

    fn preview(
        &mut self,
        ctx: &egui::Context,
        store: &speed::Store,
        selected: Option<&PathBuf>,
        available: bool,
    ) -> Option<(String, Option<Frame>)> {
        self.poll();
        if !std::mem::take(&mut self.hit)
            || !available
            || self
                .target
                .as_ref()
                .is_some_and(|(path, _)| Some(path) == selected)
        {
            self.cancel();
            return None;
        }
        let (path, since) = self.target.as_ref()?;
        if let Some(result) = &self.ready {
            return Some((
                format!("Pointer - {}  (middle-click thumbnail to lock)", name(path)),
                result
                    .as_ref()
                    .map(|img| Frame::Browse(img.clone(), !self.serial, 0.)),
            ));
        }
        if let Some(delay) = DWELL.checked_sub(since.elapsed()) {
            ctx.request_repaint_after(delay);
            return None;
        }
        if self.pending.is_none() {
            let mut reader = store.clone();
            reader.edge = reader.edge.min(1024);
            let path = path.clone();
            let ctx = ctx.clone();
            let token = speed::Cancel::default();
            let (tx, rx) = mpsc::channel();
            self.pending = Some((token.clone(), rx));
            std::thread::spawn(move || {
                speed::background_io();
                if !speed::cancelled(&token) {
                    let result = reader.read(&path, false, false, &token).ok().map(|p| p.img);
                    let _ = tx.send(result);
                }
                drop(tx);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            });
        }
        None
    }
}

impl Browser {
    pub(super) fn pointer_preview(
        &mut self,
        ctx: &egui::Context,
        route: Source,
    ) -> Option<(String, Option<Frame>)> {
        let active = route == Source::Browse
            && self.studio.tracks_pointer()
            && self.busy.is_none()
            && !self.pending
            && !ctx.input(|i| i.pointer.any_down());
        self.studio
            .hover
            .as_mut()?
            .preview(ctx, &self.store, self.paths.get(self.selected), active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_reader_cannot_show_old_pixels_or_start_a_parallel_read() {
        let mut session = Session::default();
        let token = speed::Cancel::default();
        let (tx, rx) = mpsc::channel();
        session.point_at(Path::new("one.jpg"));
        session.hover.as_mut().unwrap().pending = Some((token.clone(), rx));
        session.point_at(Path::new("two.jpg"));
        let peek = session.hover.as_mut().unwrap();
        assert!(speed::cancelled(&token));
        peek.poll();
        assert!(peek.pending.is_some());
        tx.send(Some(Arc::new(RgbaImage::new(1, 1)))).unwrap();
        peek.poll();
        assert!(peek.pending.is_none() && peek.ready.is_none());
        assert_eq!(peek.target.as_ref().unwrap().0, Path::new("two.jpg"));
    }

    #[test]
    fn hover_reads_paired_jpeg_only_after_dwell_and_releases_on_exit() {
        let ctx = egui::Context::default();
        let mut session = Session::default();
        let mut store = speed::Store::new();
        store.enabled = false;
        let dir = std::env::temp_dir().join(format!("fb-hover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.NEF");
        let jpg = dir.join("test.jpg");
        image::RgbImage::new(48, 24).save(&jpg).unwrap();
        store.pairs = Arc::new([(path.clone(), jpg.clone())].into());
        session.point_at(&path);
        let peek = session.hover.as_mut().unwrap();
        assert!(peek.preview(&ctx, &store, Some(&path), true).is_none());
        assert!(peek.pending.is_none());
        session.point_at(&path);
        let peek = session.hover.as_mut().unwrap();
        assert!(peek.preview(&ctx, &store, None, true).is_none());
        assert!(peek.pending.is_none());
        peek.target.as_mut().unwrap().1 -= DWELL;
        let start = Instant::now();
        loop {
            peek.hit = true;
            if let Some((title, frame)) = peek.preview(&ctx, &store, None, true) {
                assert!(title.contains("test.NEF"));
                assert!(
                    matches!(frame, Some(Frame::Browse(img, _, 0.)) if img.dimensions() == (48,24))
                );
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(peek.preview(&ctx, &store, None, true).is_none());
        assert!(peek.ready.is_none());
        std::fs::remove_file(jpg).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
