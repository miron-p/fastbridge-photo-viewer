//! A single cancellable proxy, loaded only for slideshow presentation.
use super::*;
use std::time::{Duration, Instant};
type Key = (u64, PathBuf, Option<String>);
#[derive(Default)]
pub(super) struct Slide {
    key: Option<Key>,
    pending: Option<(speed::Cancel, mpsc::Receiver<Result<image::RgbaImage>>)>,
    image: Option<Result<image::RgbaImage>>,
    texture: crate::colour::ViewportTexture,
    generation: u64,
}
impl Drop for Slide {
    fn drop(&mut self) {
        if let Some((token, _)) = &self.pending {
            speed::stop(token)
        }
    }
}
impl Slide {
    pub(super) fn ready_for_capture(&self) -> bool {
        match &self.image {
            Some(Ok(_)) => true,
            Some(Err(why)) => panic!("Deliver preview failed: {why}"),
            None => false,
        }
    }

    pub(super) fn present(&mut self, ui: &mut egui::Ui, item: &Item) -> bool {
        if !self.key.as_ref().is_some_and(|(id, path, version)| {
            *id == item.id && path == &item.path && version == &item.version
        }) {
            self.key = Some((item.id, item.path.clone(), item.version.clone()));
            self.image = None;
            self.generation = self.generation.wrapping_add(1);
            self.texture = Default::default();
            if let Some((token, _)) = &self.pending {
                speed::stop(token)
            }
        }
        if let Some((token, rx)) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    if !speed::cancelled(token) {
                        self.image =
                            Some(result.unwrap_or_else(|_| Err("Preview interrupted".into())))
                    }
                    self.pending = None;
                }
            }
        }
        if self.pending.is_none() && self.image.is_none() {
            let item = item.clone();
            let cancel: speed::Cancel = Default::default();
            let ctx = ui.ctx().clone();
            let (tx, rx) = mpsc::channel();
            self.pending = Some((cancel.clone(), rx));
            std::thread::spawn(move || {
                let result = item.current(1600).and_then(|(_, recipe)| {
                    develop::edited_pixels(&item.path, recipe, 1600, &cancel)
                });
                let _ = tx.send(result);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            });
        }
        match &self.image {
            None => {
                ui.spinner();
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                false
            }
            Some(Err(_)) => {
                ui.label("Preview unavailable. Check the original or named copy.");
                true
            }
            Some(Ok(pixels)) => {
                let texture = self.texture.get(ui.ctx(), pixels, self.generation, 0.);
                let area = ui.available_rect_before_wrap();
                let dim = texture.size_vec2();
                let scale = (area.width() / dim.x).min(area.height() / dim.y).max(0.);
                let paint = ui.painter();
                paint.rect_filled(area, 0., egui::Color32::BLACK);
                paint.image(
                    texture.id(),
                    egui::Rect::from_center_size(area.center(), dim * scale),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                true
            }
        }
    }
}
impl Workspace {
    pub(super) fn slideshow(&mut self, ui: &mut egui::Ui) {
        let n = self.project.items.len();
        let mut i = self.page.unwrap_or(0).min(n - 1);
        let key = |key| !ui.ctx().wants_keyboard_input() && ui.input(|s| s.key_pressed(key));
        let space = key(egui::Key::Space);
        let left = key(egui::Key::ArrowLeft);
        let right = key(egui::Key::ArrowRight);
        if key(egui::Key::Escape) {
            self.playing = None;
            self.view.prefs.pages = true;
            self.slide = None;
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Previous").clicked() || left {
                i = (i + n - 1) % n;
                self.playing = None;
            }
            if ui
                .button(if self.playing.is_some() {
                    "Pause"
                } else {
                    "Play"
                })
                .clicked()
                || space
            {
                self.playing = if self.playing.is_some() {
                    None
                } else {
                    Some(Instant::now())
                }
            }
            if ui.button("Next").clicked() || right {
                i = (i + 1) % n;
                self.playing = None;
            }
            if self.view.prefs.numbers {
                ui.label(format!("{} / {n}", i + 1));
            }
            ui.weak("Space to play or pause · Arrows to step · Esc for overview");
        });
        let shown = self
            .slide
            .get_or_insert_with(Default::default)
            .present(ui, &self.project.items[i]);
        if let Some(start) = self.playing {
            let interval = Duration::from_secs(self.view.prefs.seconds as u64);
            if !shown {
                self.playing = Some(Instant::now())
            } else if start.elapsed() >= interval {
                if i + 1 == n && !self.view.prefs.repeat {
                    self.playing = None
                } else {
                    i = (i + 1) % n;
                    self.playing = Some(Instant::now());
                    ui.ctx().request_repaint();
                }
            } else {
                ui.ctx()
                    .request_repaint_after(interval.saturating_sub(start.elapsed()));
            }
        }
        self.page = Some(i);
    }
}
