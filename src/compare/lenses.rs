// Two independently positioned loupes share a single native decoder. Only the
// patches survive the frame that receives a full-resolution decode.
use crate::{colour, egui, speed};
use egui::{Color32, Rect, Ui, Vec2, vec2};
use std::path::{Path, PathBuf};

const EDGE: u32 = 1024;
struct Patch {
    dims: Vec2,
    area: Rect,
    texture: colour::Preview,
}
fn window(dims: Vec2, uv: Vec2, size: Vec2) -> Rect {
    let size = size.min(dims);
    let at = (uv * dims - size * 0.5)
        .round()
        .clamp(Vec2::ZERO, dims - size);
    Rect::from_min_size(at.to_pos2(), size)
}
impl Patch {
    fn new(ctx: &egui::Context, img: &image::RgbaImage, uv: Vec2) -> Self {
        let dims = vec2(img.width() as f32, img.height() as f32);
        let area = window(dims, uv, Vec2::splat(EDGE as f32));
        let crop = image::imageops::crop_imm(
            img,
            area.left() as u32,
            area.top() as u32,
            area.width() as u32,
            area.height() as u32,
        )
        .to_image();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [crop.width() as usize, crop.height() as usize],
            crop.as_raw(),
        );
        Self {
            dims,
            area,
            texture: colour::Preview::new(ctx, "Survey native detail", pixels),
        }
    }
}
struct Lens {
    index: usize,
    uv: Vec2,
    path: PathBuf,
    patch: Option<Patch>,
    error: Option<String>,
}
#[derive(Default)]
pub(super) struct Lenses {
    lenses: Vec<Lens>,
    pub(super) linked: bool,
    pub(super) zoom: u8,
    owner: Option<usize>,
    worker: speed::Inspection,
}
impl Drop for Lenses {
    fn drop(&mut self) {
        self.worker.release();
    }
}
impl Lenses {
    pub(super) fn active(&self, index: usize) -> bool {
        self.lenses.iter().any(|l| l.index == index)
    }
    fn cancel(&mut self) {
        self.owner = None;
        self.worker.release();
        self.worker.edits = Default::default();
    }
    pub(super) fn retain(&mut self, visible: &[usize]) {
        self.lenses.retain(|l| visible.contains(&l.index));
        if self.owner.is_some_and(|i| !self.active(i)) {
            self.cancel();
        }
    }
    pub(super) fn toggle(&mut self, index: usize, uv: Vec2) {
        if self.active(index) {
            self.lenses.retain(|l| l.index != index);
            if self.owner == Some(index) {
                self.cancel();
            }
            return;
        }
        if self.lenses.len() == 2 {
            let removed = self.lenses.remove(0);
            if self.owner == Some(removed.index) {
                self.cancel();
            }
        }
        let uv = uv.clamp(Vec2::ZERO, Vec2::splat(1.));
        self.lenses.push(Lens {
            index,
            uv,
            path: PathBuf::new(),
            patch: None,
            error: None,
        });
    }
    pub(super) fn place(&mut self, index: usize, uv: Vec2, synchronize: bool) {
        let uv = uv.clamp(Vec2::ZERO, Vec2::splat(1.));
        if !self.active(index) {
            self.toggle(index, uv);
        }
        for lens in &mut self.lenses {
            if lens.index == index || synchronize || self.linked {
                lens.uv = uv;
            }
        }
    }
    fn pan(&mut self, index: usize, delta: Vec2, synchronize: bool) {
        for lens in &mut self.lenses {
            if lens.index == index || self.linked || synchronize {
                lens.uv = (lens.uv + delta).clamp(Vec2::ZERO, Vec2::splat(1.));
            }
        }
    }
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        if self.lenses.is_empty() {
            return;
        }
        ui.separator();
        ui.checkbox(&mut self.linked, "Link pan")
            .on_hover_text("Move both loupes together while preserving their relative positions");
        let zoom_out = ui.input(|i| i.key_pressed(egui::Key::Minus));
        let zoom_in =
            ui.input(|i| i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals));
        if ui
            .add_enabled(self.zoom > 0, egui::Button::new("−"))
            .clicked()
            || zoom_out
        {
            self.zoom = self.zoom.saturating_sub(1);
        }
        ui.label(format!("{}%", 100 << self.zoom));
        if ui
            .add_enabled(self.zoom < 2, egui::Button::new("+"))
            .clicked()
            || zoom_in
        {
            self.zoom = (self.zoom + 1).min(2);
        }
        if ui.button("Clear loupes").clicked() {
            self.retain(&[]);
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(owner) = self.owner else { return };
        let Some(lens) = self.lenses.iter_mut().find(|l| l.index == owner) else {
            self.cancel();
            return;
        };
        self.worker.update(ctx, &lens.path, owner as u64);
        if let Some(img) = self.worker.img.take() {
            lens.patch = Some(Patch::new(ctx, &img, lens.uv));
        } else if let Some(error) = self.worker.error.take() {
            lens.error = Some(error);
        } else {
            return;
        }
        self.cancel();
        ctx.request_repaint();
    }
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        index: usize,
        path: &Path,
        image_rect: Rect,
        store: &speed::Store,
    ) {
        let Some(slot) = self.lenses.iter().position(|l| l.index == index) else {
            return;
        };
        if !image_rect.is_positive() {
            return;
        }
        if self.lenses[slot].path != path {
            if self.owner == Some(index) {
                self.cancel();
            }
            let lens = &mut self.lenses[slot];
            lens.path = path.to_owned();
            lens.patch = None;
            lens.error = None;
        }
        self.poll(ui.ctx());
        let ppp = ui.ctx().pixels_per_point();
        let size = image_rect
            .size()
            .min(Vec2::splat(176.0_f32.min(EDGE as f32 / ppp)));
        let bounds = |uv: Vec2| {
            let offset =
                (uv * image_rect.size() - size * 0.5).clamp(Vec2::ZERO, image_rect.size() - size);
            Rect::from_min_size(image_rect.min + offset, size)
        };
        let hit = ui
            .interact(
                bounds(self.lenses[slot].uv),
                ui.id().with(("survey-loupe", index)),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if hit.clicked() {
            self.toggle(index, Vec2::ZERO);
            ui.ctx().request_repaint();
            return;
        }
        if hit.hovered() {
            let wheel = ui.input(|i| i.raw_scroll_delta.y);
            if wheel != 0. {
                self.zoom = if wheel > 0. {
                    (self.zoom + 1).min(2)
                } else {
                    self.zoom.saturating_sub(1)
                };
                ui.ctx().request_repaint();
            }
        }
        let scale = (1u8 << self.zoom) as f32 / ppp;
        if hit.dragged() {
            self.pan(
                index,
                hit.drag_delta() / image_rect.size(),
                ui.input(|i| i.modifiers.command),
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            ui.ctx().request_repaint();
        }
        let lens = &mut self.lenses[slot];
        let rect = bounds(lens.uv);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., Color32::BLACK);
        let mut ready = false;
        if let Some(patch) = &mut lens.patch {
            // One source pixel per physical display pixel at 100%, including
            // fractional Windows scaling. Never stretch a tiny source to fit.
            let src = window(
                patch.dims,
                lens.uv,
                (rect.size() / scale).floor().max(Vec2::splat(1.)),
            );
            if patch.area.contains_rect(src) {
                let uv = Rect::from_min_size(
                    ((src.min - patch.area.min) / patch.area.size()).to_pos2(),
                    src.size() / patch.area.size(),
                );
                let extent = src.size() * scale;
                let origin = rect.center().to_vec2() - extent * 0.5;
                let at = Rect::from_min_size(((origin * ppp).round() / ppp).to_pos2(), extent);
                painter.image(patch.texture.get().id(), at, uv, Color32::WHITE);
                ready = true;
            }
        }
        if !ready {
            if self.owner.is_none()
                && lens.error.is_none()
                && !ui.input(|i| i.pointer.primary_down())
            {
                self.owner = Some(index);
                self.worker.edits = store.edits.clone();
                self.worker.update(ui.ctx(), path, index as u64);
            }
            let message = if lens.error.is_some() {
                "Detail unavailable"
            } else {
                "Loading detail…"
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(12.),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(rect, 0., (3., Color32::BLACK), egui::StrokeKind::Inside);
        painter.rect_stroke(
            rect.shrink(1.),
            0.,
            (1., Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_loupes_move_independently_or_together() {
        let mut lenses = Lenses::default();
        lenses.toggle(2, vec2(0.1, 0.3));
        lenses.toggle(4, vec2(0.5, 0.4));
        lenses.pan(4, vec2(0.25, 0.), false);
        assert_eq!(lenses.lenses[0].uv, vec2(0.1, 0.3));
        lenses.linked = true;
        lenses.pan(4, vec2(0.5, 0.), false);
        assert_eq!(lenses.lenses[1].uv.x, 1.);
        assert_eq!(lenses.lenses[0].uv.x, 0.6);
        lenses.owner = Some(2);
        lenses.toggle(3, Vec2::ZERO);
        assert!(lenses.owner.is_none());
        assert!(!lenses.active(2) && lenses.active(3) && lenses.active(4));
        lenses.retain(&[3]);
        assert!(!lenses.active(4));
        lenses.toggle(3, Vec2::ZERO);
        assert!(lenses.lenses.is_empty());
    }
    #[test]
    fn click_retargets_and_command_temporarily_aligns_detail() {
        let mut lenses = Lenses::default();
        lenses.place(1, Vec2::ZERO, false);
        lenses.place(2, Vec2::splat(0.7), false);
        lenses.place(1, Vec2::splat(0.3), false);
        assert_eq!(lenses.lenses.len(), 2);
        assert_eq!(lenses.lenses[1].uv, Vec2::splat(0.7));
        lenses.place(1, Vec2::splat(0.2), true);
        lenses.pan(2, Vec2::splat(0.3), true);
        assert!(lenses.lenses.iter().all(|l| l.uv == Vec2::splat(0.5)));
        assert!(!lenses.linked);
    }
    #[test]
    fn native_patches_cover_edges_without_upscaling() {
        let dims = vec2(6000., 4000.);
        for uv in [Vec2::ZERO, vec2(0.76, 0.91), Vec2::splat(1.)] {
            let patch = window(dims, uv, Vec2::splat(EDGE as f32));
            let detail = window(dims, uv, vec2(264., 264.));
            assert!(patch.contains_rect(detail));
            assert_eq!(detail.width(), 264.);
        }
        assert_eq!(
            window(vec2(13., 7.), Vec2::splat(1.), Vec2::splat(80.)).size(),
            vec2(13., 7.)
        );
    }
}
