// Two independently positioned loupes share a single native decoder. Only the
// cropped patches reach the UI. Native buffers stay on the decode worker.
use crate::{colour, egui, speed};
use egui::{Color32, Rect, Ui, Vec2, vec2};
use std::path::{Path, PathBuf};

const EDGE: u32 = 1024;
// Keep a border of the original visible on small cards. Only the extent
// changes. Sampling at 100% remains one sensor pixel per display pixel.
fn lens_size(image: Vec2, ppp: f32) -> Vec2 {
    let edge = 176.0_f32.min(EDGE as f32 / ppp);
    (image * 0.8)
        .max(Vec2::splat(56.))
        .min(image)
        .min(Vec2::splat(edge))
}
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
struct Pixels {
    dims: Vec2,
    area: Rect,
    crop: image::RgbaImage,
}
impl Pixels {
    #[cfg(any(windows, target_os = "linux"))]
    fn region(path: &Path, cancel: &speed::Cancel, uv: Vec2) -> Option<Self> {
        let mut dims = Vec2::ZERO;
        let mut area = Rect::NOTHING;
        let crop = crate::decode::jpeg_detail::read(path, cancel, |w, h| {
            dims = vec2(w as f32, h as f32);
            area = window(dims, uv, Vec2::splat(EDGE as f32));
            [
                area.left() as u32,
                area.top() as u32,
                area.width() as u32,
                area.height() as u32,
            ]
        })?;
        Some(Self {
            dims,
            area,
            crop: crop.into_rgba8(),
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    fn region(_: &Path, _: &speed::Cancel, _: Vec2) -> Option<Self> {
        None
    }

    fn extract(img: image::DynamicImage, uv: Vec2) -> Self {
        let dims = vec2(img.width() as f32, img.height() as f32);
        let area = window(dims, uv, Vec2::splat(EDGE as f32));
        let crop = img.crop_imm(
            area.left() as u32,
            area.top() as u32,
            area.width() as u32,
            area.height() as u32,
        );
        drop(img);
        Self {
            dims,
            area,
            crop: crop.into_rgba8(),
        }
    }
    fn upload(self, ctx: &egui::Context) -> Patch {
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [self.crop.width() as usize, self.crop.height() as usize],
            self.crop.as_raw(),
        );
        Patch {
            dims: self.dims,
            area: self.area,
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
// A pinch stays with the first photo it touched, even when fingers move
// across a neighbouring card. Accumulate small per-frame changes in log space.
pub(super) struct PinchTrack {
    index: usize,
    amount: f32,
}
#[derive(Default)]
pub(super) struct Lenses {
    lenses: Vec<Lens>,
    protected: Option<usize>,
    pub(super) linked: bool,
    pub(super) follow: bool,
    pub(super) zoom: u8,
    owner: Option<usize>,
    worker: speed::Inspection<Pixels>,
}
impl Drop for Lenses {
    fn drop(&mut self) {
        self.worker.release();
    }
}
impl Lenses {
    // Pinning only changes automatic eviction. Explicit close and page cleanup
    // still release native detail, including any pending decode.
    pub(super) fn protect(&mut self, index: Option<usize>) {
        self.protected = index;
    }
    pub(super) fn ready_count(&self) -> usize {
        self.lenses.iter().filter(|l| l.patch.is_some()).count()
    }
    pub(super) fn active(&self, index: usize) -> bool {
        self.lenses.iter().any(|l| l.index == index)
    }
    pub(super) fn retry_detail(&mut self, index: usize) -> bool {
        self.lenses
            .iter_mut()
            .find(|l| l.index == index)
            .is_some_and(|lens| lens.error.take().is_some())
    }
    #[cfg(test)]
    pub(super) fn position(&self, index: usize) -> Vec2 {
        self.lenses.iter().find(|l| l.index == index).unwrap().uv
    }
    #[cfg(test)]
    pub(super) fn failed(&self, index: usize) -> bool {
        self.lenses
            .iter()
            .any(|l| l.index == index && l.error.is_some())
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
            let replace = usize::from(self.protected == Some(self.lenses[0].index));
            let removed = self.lenses.remove(replace);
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
    // Transfer only the position. Never reuse pixels, errors or a pending
    // request from the previous candidate. Explicitly placed loupes win.
    pub(super) fn follow_selection(&mut self, from: usize, to: usize) {
        if !self.follow
            || from == to
            || self.protected == Some(from)
            || self.protected == Some(to)
            || self.active(to)
        {
            return;
        }
        if let Some(uv) = self.lenses.iter().find(|l| l.index == from).map(|l| l.uv) {
            self.toggle(from, uv);
            self.toggle(to, uv);
        }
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
    pub(super) fn pinch(
        &mut self,
        track: &mut Option<PinchTrack>,
        index: usize,
        rect: Rect,
        pinch: crate::touch::Pinch,
    ) -> bool {
        if track.is_none() && rect.contains(pinch.center) {
            *track = Some(PinchTrack { index, amount: 0. });
        }
        let Some(t) = track.as_mut().filter(|t| t.index == index) else {
            return false;
        };
        t.amount += pinch.factor.log2();
        if self.active(index) {
            if t.amount >= 0.5 {
                self.zoom = (self.zoom + 1).min(2);
                t.amount = 0.;
            } else if t.amount <= -0.5 {
                self.zoom = self.zoom.saturating_sub(1);
                t.amount = 0.;
            }
            if pinch.delta != Vec2::ZERO {
                self.pan(index, pinch.delta / rect.size(), false);
            }
            true
        } else if t.amount >= 0.25 {
            self.place(index, (pinch.center - rect.min) / rect.size(), false);
            t.amount = 0.;
            true
        } else {
            t.amount = t.amount.max(0.);
            false
        }
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        if self.lenses.is_empty() {
            return;
        }
        ui.separator();
        ui.checkbox(&mut self.linked, "Link pan")
            .on_hover_text("Move both loupes together while preserving their relative positions");
        ui.checkbox(&mut self.follow, "Follow selection")
            .on_hover_text("Move the active loupe to the same point on the next photo. A pinned loupe stays in place.");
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
        let uv = lens.uv;
        self.worker.update_with(
            ctx,
            &lens.path,
            owner as u64,
            move |p, c| Pixels::region(p, c, uv),
            move |img| Pixels::extract(img, uv),
        );
        if let Some(img) = self.worker.img.take() {
            lens.patch = Some(img.upload(ctx));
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
        blocked: bool,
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
        let size = lens_size(image_rect.size(), ppp);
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
        if !blocked && hit.clicked() {
            if !self.retry_detail(index) {
                self.toggle(index, Vec2::ZERO);
            }
            ui.ctx().request_repaint();
            return;
        }
        if !blocked && hit.hovered() {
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
        if let Some(drag) = super::review_drag(&hit, blocked) {
            self.pan(
                index,
                drag.advance / image_rect.size(),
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
                // Panning back onto an already loaded patch clears a stale failure.
                lens.error = None;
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
                let uv = lens.uv;
                self.worker.update_with(
                    ui.ctx(),
                    path,
                    index as u64,
                    move |p, c| Pixels::region(p, c, uv),
                    move |img| Pixels::extract(img, uv),
                );
            }
            let message = if let Some(error) = &lens.error {
                hit.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "{error}\nClick to retry detail or press R on the selected photo."
                    ));
                if rect.width() >= 120. && rect.height() >= 44. {
                    "Detail unavailable\nRetry"
                } else {
                    "Retry"
                }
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
    fn pinch_accumulates_and_tracks_only_the_original_card() {
        let mut lenses = Lenses::default();
        let mut track = None;
        let photo = Rect::from_min_size(egui::Pos2::ZERO, vec2(200., 100.));
        let other = photo.translate(vec2(200., 0.));
        let movement = |center, factor, delta| crate::touch::Pinch {
            center,
            factor,
            delta,
        };
        let spread = movement(photo.center(), 1.1, Vec2::ZERO);
        assert!(!lenses.pinch(&mut track, 3, photo, spread));
        assert!(lenses.pinch(&mut track, 3, photo, spread));
        assert_eq!(lenses.zoom, 0);
        let across = movement(other.center(), 1.5, vec2(10., 0.));
        assert!(!lenses.pinch(&mut track, 4, other, across));
        assert!(lenses.pinch(&mut track, 3, photo, across));
        assert_eq!(lenses.zoom, 1);
        assert_eq!(lenses.lenses[0].uv, vec2(0.55, 0.5));
        assert!(!lenses.active(4));
        for _ in 0..4 {
            lenses.pinch(&mut track, 3, photo, across);
        }
        assert_eq!(lenses.zoom, 2);
        let shrink = movement(photo.center(), 0.5, Vec2::ZERO);
        for _ in 0..4 {
            lenses.pinch(&mut track, 3, photo, shrink);
        }
        assert_eq!(lenses.zoom, 0);
        assert!(lenses.active(3));
    }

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
    fn pinned_reference_survives_candidate_changes_until_explicit_close() {
        let mut lenses = Lenses::default();
        lenses.protect(Some(7));
        let reference = vec2(0.3, 0.6);
        lenses.toggle(7, reference);
        lenses.toggle(3, Vec2::ZERO);
        lenses.owner = Some(3);
        lenses.place(4, Vec2::splat(0.5), false);
        assert!(lenses.owner.is_none());
        assert!(lenses.active(7) && lenses.active(4) && !lenses.active(3));
        assert_eq!(lenses.lenses[0].uv, reference);
        lenses.owner = Some(7);
        lenses.toggle(5, Vec2::ZERO);
        assert_eq!(lenses.owner, Some(7));
        assert_eq!(lenses.lenses.len(), 2);
        lenses.linked = true;
        lenses.pan(5, vec2(0.1, 0.), false);
        assert_eq!(lenses.lenses[0].uv, reference + vec2(0.1, 0.));
        lenses.toggle(7, Vec2::ZERO);
        assert!(lenses.owner.is_none() && !lenses.active(7) && lenses.active(5));
    }
    #[test]
    fn follow_moves_only_candidate_position_and_cancels_stale_detail() {
        let mut l = Lenses::default();
        l.protect(Some(0));
        l.toggle(0, Vec2::splat(0.25));
        let uv = vec2(0.75, 0.3);
        l.toggle(1, uv);
        l.owner = Some(1);
        l.lenses[1].error = Some("offline".into());
        l.follow_selection(1, 2);
        assert!(l.active(1) && !l.active(2));
        l.follow = true;
        l.follow_selection(0, 3);
        l.follow_selection(1, 0);
        assert_eq!(l.owner, Some(1));
        l.follow_selection(1, 2);
        assert_eq!(l.owner, None);
        assert!(l.active(0) && l.active(2) && !l.active(1));
        assert_eq!(l.lenses[1].uv, uv);
        assert!(!l.failed(2));
        l.toggle(2, uv);
        l.follow_selection(2, 3);
        assert!(!l.active(3));
    }

    #[test]
    fn pin_changes_do_not_reorder_loupes_or_retain_offscreen_detail() {
        let mut lenses = Lenses::default();
        lenses.toggle(1, Vec2::ZERO);
        lenses.toggle(2, Vec2::ZERO);
        lenses.protect(Some(2));
        lenses.toggle(3, Vec2::ZERO);
        assert!(lenses.active(2) && lenses.active(3));
        lenses.protect(None);
        lenses.toggle(4, Vec2::ZERO);
        assert!(lenses.active(3) && lenses.active(4));
        lenses.protect(Some(3));
        lenses.owner = Some(3);
        lenses.retain(&[4]);
        assert!(lenses.owner.is_none() && !lenses.active(3) && lenses.active(4));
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
    fn small_portrait_preserves_context_and_large_frames_keep_full_loupe() {
        let size = lens_size(vec2(90., 135.), 1.5);
        assert!(size.x >= 56. && size.x < 90. && size.y < 135.);
        assert_eq!(lens_size(vec2(500., 300.), 2.), Vec2::splat(176.));
        assert_eq!(lens_size(vec2(25., 40.), 1.), vec2(25., 40.));
    }
    #[test]
    fn native_crop_matches_converting_whole_frame_first() {
        let img =
            image::DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(1630, 1100, |x, y| {
                image::Rgb([(x * 91) as u16, (y * 70) as u16, (x ^ y) as u16])
            }));
        let full = img.to_rgba8();
        for uv in [Vec2::ZERO, vec2(0.61, 0.42), Vec2::splat(1.)] {
            let patch = Pixels::extract(img.clone(), uv);
            let area = patch.area;
            let expected =
                image::imageops::crop_imm(&full, area.left() as u32, area.top() as u32, EDGE, EDGE)
                    .to_image();
            assert!(patch.crop == expected);
        }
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
