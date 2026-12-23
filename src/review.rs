use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// Stateful image inspection surface. `uv` is the maximum usable texture UV.
pub struct Review {
    pub zoom: Option<f32>,
    pan: Vec2,
    loupe: bool,
    tiles: std::collections::VecDeque<((u32, u32), egui::TextureHandle)>,
    tile_ev: u32,
    last_width: f32,
    pinch_zoom: bool,
}
impl Default for Review {
    fn default() -> Self {
        Self {
            zoom: None,
            pan: Vec2::ZERO,
            loupe: false,
            tiles: Default::default(),
            tile_ev: 0,
            last_width: 0.,
            pinch_zoom: false,
        }
    }
}
impl Review {
    pub fn reset(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
        self.loupe = false;
        self.last_width = 0.;
        self.pinch_zoom = false;
        self.clear_tiles();
    }
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }
    pub fn clear_tiles(&mut self) {
        self.tiles.clear();
    }
    pub fn toggle_zoom(&mut self) {
        self.pinch_zoom = false;
        self.zoom = if self.zoom.is_some() { None } else { Some(1.0) };
        self.pan = Vec2::ZERO;
    }
    pub fn needs_full(&self) -> bool {
        self.zoom.is_some() || self.loupe
    }
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::TextureId,
        uv: Pos2,
        size: [u32; 2],
        native: Option<&image::RgbaImage>,
        failed: bool,
        ev: f32,
    ) -> i8 {
        ui.horizontal(|ui| {
            if ui.selectable_label(self.zoom.is_none(), "Fit").clicked() {
                self.zoom = None;
                self.pan = Vec2::ZERO;
            }
            if ui
                .selectable_label(self.zoom == Some(1.0), "100%")
                .clicked()
            {
                self.pinch_zoom = false;
                self.zoom = Some(1.0);
                self.pan = Vec2::ZERO;
            }
            ui.toggle_value(&mut self.loupe, "Loupe");
            if let Some(z) = self.zoom {
                ui.weak(format!("{:.0}%", z * 100.0));
            }
            if self.needs_full() && native.is_none() && !failed {
                ui.weak("Loading full resolution…");
            }
            ui.weak("Pinch or scroll to zoom · Swipe at Fit · Double-tap for 100%");
        });
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.0)),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, crate::bg());
        let size = native.map_or(size, |im| [im.width(), im.height()]);
        let pixels = Vec2::new(size[0].max(1) as f32, size[1].max(1) as f32);
        let ppp = ui.ctx().pixels_per_point();
        let fit = (rect.width() / pixels.x)
            .min(rect.height() / pixels.y)
            .min(1.0);
        let touch = crate::touch::gesture(ui, rect, "review");
        let swipe = if self.zoom.is_none() && !self.loupe {
            touch.swipe
        } else {
            0
        };
        // Preserve the inspected region when the RAW replaces a smaller preview.
        if self.pinch_zoom
            && self.last_width > 0.
            && self.last_width != pixels.x
            && let Some(z) = &mut self.zoom
        {
            *z *= self.last_width / pixels.x;
        }
        self.last_width = pixels.x;
        if !touch.multi && response.double_clicked() {
            self.toggle_zoom();
            if self.zoom.is_some()
                && let Some(at) = response.interact_pointer_pos()
            {
                self.pan = (at - rect.center()) * (1. - 1. / (fit * ppp));
            }
        }
        let old_scale = self.zoom.map_or(fit, |z| z / ppp);
        if let Some(p) = touch.pinch {
            self.pinch_zoom = true;
            let scale = (old_scale * p.factor).clamp(fit, 32.);
            if scale <= fit * 1.005 {
                self.zoom = None;
                self.pan = Vec2::ZERO;
            } else {
                self.pan = p.pan(rect.center(), self.pan, scale / old_scale);
                self.zoom = Some(scale * ppp);
            }
        } else if !touch.multi && response.dragged() && (!touch.single || self.zoom.is_some()) {
            self.pan += response.drag_delta();
        }
        if !touch.multi && response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let pinch = ui.input(|i| {
                if i.multi_touch().is_none() {
                    i.zoom_delta()
                } else {
                    1.
                }
            });
            if scroll != 0.0 || pinch != 1.0 {
                self.pinch_zoom = false;
                let scale = (old_scale * (scroll * 0.003).exp() * pinch).clamp(0.01, 32.0);
                let pointer = response.hover_pos().unwrap_or(rect.center());
                self.pan = pointer
                    - rect.center()
                    - (pointer - rect.center() - self.pan) * (scale / old_scale);
                self.zoom = Some(scale * ppp);
            }
        }
        let scale = self.zoom.map_or(fit, |z| z / ppp);
        // Bound panning while retaining a generous margin around the image.
        let extent = ((pixels * scale - rect.size()) * 0.5).max(Vec2::ZERO) + rect.size() * 0.4;
        self.pan.x = self.pan.x.clamp(-extent.x, extent.x);
        self.pan.y = self.pan.y.clamp(-extent.y, extent.y);
        let image_rect = Rect::from_center_size(rect.center() + self.pan, pixels * scale);
        let texture_uv = Rect::from_min_max(Pos2::ZERO, uv);
        painter.image(id, image_rect, texture_uv, Color32::WHITE);
        if self.zoom.is_some()
            && let Some(native) = native
        {
            self.paint_tiles(ui.ctx(), &painter, native, image_rect.min, scale, rect, ev);
        }
        if self.zoom.is_some() {
            response
                .clone()
                .on_hover_and_drag_cursor(if response.dragged() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
        }
        if self.loupe
            && !ui.input(|i| i.key_down(egui::Key::Space))
            && let Some(pointer) = response.hover_pos().filter(|p| image_rect.contains(*p))
        {
            let source = (pointer - image_rect.min) / scale;
            let lens_center = Pos2::new(
                (pointer.x + 115.0)
                    .min(rect.right() - 95.0)
                    .max(rect.left() + 95.0),
                (pointer.y - 115.0)
                    .max(rect.top() + 95.0)
                    .min(rect.bottom() - 95.0),
            );
            let lens = Rect::from_center_size(lens_center, Vec2::splat(180.0));
            painter.rect_filled(lens.expand(3.0), 3.0, crate::fg());
            painter.rect_filled(lens, 0.0, Color32::BLACK);
            let origin = lens.center() - source / ppp;
            let lens_painter = painter.with_clip_rect(lens.intersect(rect));
            if let Some(native) = native {
                self.paint_tiles(ui.ctx(), &lens_painter, native, origin, 1.0 / ppp, lens, ev);
            } else {
                lens_painter.image(
                    id,
                    Rect::from_min_size(origin, pixels / ppp),
                    texture_uv,
                    Color32::WHITE,
                );
            }
            painter.line_segment(
                [pointer - Vec2::new(8.0, 0.0), pointer + Vec2::new(8.0, 0.0)],
                Stroke::new(1.0_f32, Color32::WHITE),
            );
            painter.line_segment(
                [pointer - Vec2::new(0.0, 8.0), pointer + Vec2::new(0.0, 8.0)],
                Stroke::new(1.0_f32, Color32::WHITE),
            );
        }
        crate::panning::bars(ui, response.id, rect, pixels * scale, &mut self.pan, extent);
        swipe
    }
    #[allow(clippy::too_many_arguments)]
    pub fn paint_tiles(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        native: &image::RgbaImage,
        origin: Pos2,
        scale: f32,
        clip: Rect,
        ev: f32,
    ) {
        if self.tile_ev != ev.to_bits() {
            self.clear_tiles();
            self.tile_ev = ev.to_bits();
        }
        let bounds = tile_bounds(
            origin,
            scale,
            clip.intersect(painter.clip_rect()),
            native.width(),
            native.height(),
        );
        if bounds.2.saturating_sub(bounds.0) * bounds.3.saturating_sub(bounds.1) > 128 {
            return;
        }
        for y in bounds.1..bounds.3 {
            for x in bounds.0..bounds.2 {
                let key = (x, y);
                let handle = if let Some(index) = self.tiles.iter().position(|(k, _)| *k == key) {
                    self.tiles.remove(index).expect("located tile").1
                } else {
                    let tile = image::imageops::crop_imm(
                        native,
                        x * 512,
                        y * 512,
                        512.min(native.width() - x * 512),
                        512.min(native.height() - y * 512),
                    )
                    .to_image();
                    let tile = if ev == 0.0 {
                        tile
                    } else {
                        crate::gpu::cpu(&tile, ev)
                    };
                    let tile = crate::colour::mapped(&tile).unwrap_or(tile);
                    ctx.load_texture(
                        format!("review-{x}-{y}"),
                        egui::ColorImage::from_rgba_unmultiplied(
                            [tile.width() as usize, tile.height() as usize],
                            tile.as_raw(),
                        ),
                        egui::TextureOptions::NEAREST,
                    )
                };
                let dimensions = handle.size_vec2();
                painter.image(
                    handle.id(),
                    Rect::from_min_size(
                        origin + Vec2::new((x * 512) as f32, (y * 512) as f32) * scale,
                        dimensions * scale,
                    ),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                self.tiles.push_back((key, handle));
                while self.tiles.len() > 128 {
                    self.tiles.pop_front();
                }
            }
        }
    }
}

fn tile_bounds(
    origin: Pos2,
    scale: f32,
    clip: Rect,
    width: u32,
    height: u32,
) -> (u32, u32, u32, u32) {
    if !clip.is_positive() {
        return (0, 0, 0, 0);
    }
    let lo = ((clip.min - origin) / scale).max(Vec2::ZERO);
    let hi = ((clip.max - origin) / scale).max(Vec2::ZERO);
    let columns = width.div_ceil(512);
    let rows = height.div_ceil(512);
    (
        (lo.x / 512.0).floor() as u32,
        (lo.y / 512.0).floor() as u32,
        ((hi.x / 512.0).ceil() as u32).min(columns),
        ((hi.y / 512.0).ceil() as u32).min(rows),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipped_tiles_and_partial_edges() {
        assert_eq!(
            tile_bounds(
                Pos2::ZERO,
                1.0,
                Rect::from_min_max(Pos2::new(510.0, 0.0), Pos2::new(1025.0, 10.0)),
                1025,
                600
            ),
            (0, 0, 3, 1)
        );
        assert_eq!(
            tile_bounds(
                Pos2::ZERO,
                0.5,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(256.0, 256.0)),
                9000,
                9000
            ),
            (0, 0, 1, 1)
        );
    }
    #[test]
    fn reset_clears_inspection_state() {
        let mut review = Review::default();
        review.toggle_zoom();
        review.loupe = true;
        assert!(review.needs_full());
        review.reset();
        assert!(!review.needs_full());
        assert!(review.tiles.is_empty());
    }
}
