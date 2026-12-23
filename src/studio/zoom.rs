//! Magnification relative to Fit, using only the live preview texture.
use eframe::egui::{self, Pos2, Rect, Vec2};

const MAX: f32 = 8.;

pub(super) struct Zoom {
    scale: f32,
    // Image coordinates keep the same subject centred across resizes and DPI changes.
    offset: Vec2,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            scale: 1.,
            offset: Vec2::ZERO,
        }
    }
}

impl Zoom {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ui.button("Fit").clicked() {
                *self = Self::default();
            }
            if ui.add_enabled(self.scale > 1., egui::Button::new("-")).clicked() {
                self.scale = (self.scale / 1.5).max(1.);
            }
            ui.label(format!("{:.0}%", self.scale * 100.))
                .on_hover_text("Preview zoom relative to Fit. Wheel or pinch to zoom, drag to pan, double-click to fit.");
            if ui.add_enabled(self.scale < MAX, egui::Button::new("+")).clicked() {
                self.scale = (self.scale * 1.5).min(MAX);
            }
        });
    }

    fn transform(&mut self, area: Rect, pixels: Vec2, motion: crate::touch::Pinch) -> Rect {
        let fit = pixels * (area.width() / pixels.x).min(area.height() / pixels.y);
        let old = fit * self.scale;
        self.scale = (self.scale * motion.factor).clamp(1., MAX);
        let size = fit * self.scale;
        let pan = if old == size {
            self.offset * old + motion.delta
        } else {
            motion.pan(area.center(), self.offset * old, size.x / old.x)
        };
        let limit = ((size - area.size()) * 0.5).max(Vec2::ZERO);
        let pan = pan.clamp(-limit, limit);
        self.offset = pan / size;
        Rect::from_center_size(area.center() + pan, size)
    }

    pub(super) fn image(&mut self, ui: &mut egui::Ui, texture: &egui::TextureHandle) {
        let (area, hit) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        if !area.is_positive() || texture.size().contains(&0) {
            return;
        }
        let touch = crate::touch::gesture(ui, area, "live-preview-zoom");
        let mut motion = crate::touch::Pinch {
            center: area.center(),
            delta: Vec2::ZERO,
            factor: 1.,
        };
        if let Some(p) = touch.pinch {
            motion = p;
        } else if !touch.multi {
            if hit.double_clicked() {
                *self = Self::default();
            } else if hit.dragged() {
                motion.delta = hit.drag_delta();
            } else if let Some(at) = hit.hover_pos() {
                motion.center = at;
                motion.factor = ui.input(|i| {
                    if i.multi_touch().is_some() {
                        1.
                    } else {
                        ((i.smooth_scroll_delta.y * 0.003).exp() * i.zoom_delta()).clamp(0.5, 2.)
                    }
                });
            }
        }
        let scale = self.scale;
        let rect = self.transform(area, texture.size_vec2(), motion);
        if self.scale != scale {
            ui.ctx().request_repaint();
        }
        if self.scale > 1. {
            let cursor = if hit.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            };
            hit.clone().on_hover_and_drag_cursor(cursor);
        }
        ui.painter_at(area).image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        let mut pan = rect.center() - area.center();
        let limit = ((rect.size() - area.size()) * 0.5).max(Vec2::ZERO);
        if crate::panning::bars(ui, hit.id, area, rect.size(), &mut pan, limit) {
            self.offset = pan / rect.size();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touch::Pinch;
    use egui::{pos2, vec2};

    #[test]
    fn wheel_and_moving_pinch_preserve_the_subject_after_resize() {
        let mut view = Zoom::default();
        let area = Rect::from_min_size(pos2(40., 20.), vec2(600., 400.));
        let pixels = vec2(1200., 800.);
        let at = pos2(420., 260.);
        let wheel = Pinch {
            center: at,
            delta: Vec2::ZERO,
            factor: 2.,
        };
        let subject = (at - area.min) / area.size();
        let rect = view.transform(area, pixels, wheel);
        assert!((rect.min + rect.size() * subject).distance(at) < 0.001);
        let delta = vec2(12., -24.);
        let moved = view.transform(
            area,
            pixels,
            Pinch {
                center: at + delta,
                delta,
                factor: 1.5,
            },
        );
        assert!((moved.min + moved.size() * subject).distance(at + delta) < 0.001);
        let larger = Rect::from_center_size(area.center(), area.size() * 2.);
        let resized = view.transform(
            larger,
            pixels,
            Pinch {
                factor: 1.,
                ..wheel
            },
        );
        assert!(
            ((area.center() - moved.min) / moved.size()
                - (larger.center() - resized.min) / resized.size())
            .length()
                < 0.001
        );
    }

    #[test]
    fn portrait_fit_and_limits_keep_the_frame_visible() {
        let mut view = Zoom::default();
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800., 400.));
        let pixels = vec2(400., 800.);
        let drag = Pinch {
            center: area.center(),
            delta: vec2(5000., -5000.),
            factor: 2.,
        };
        let rect = view.transform(area, pixels, drag);
        assert_eq!(rect.center().x, area.center().x);
        assert_eq!(rect.bottom(), area.bottom());
        let rect = view.transform(
            area,
            pixels,
            Pinch {
                factor: 100.,
                ..drag
            },
        );
        assert_eq!(view.scale, MAX);
        assert_eq!(rect.left(), area.left());
        let rect = view.transform(
            area,
            pixels,
            Pinch {
                factor: 0.01,
                ..drag
            },
        );
        assert_eq!(view.scale, 1.);
        assert_eq!(
            rect,
            Rect::from_center_size(area.center(), vec2(200., 400.))
        );
    }
}
