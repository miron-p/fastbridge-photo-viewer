//! A tiny native tile shared by the picker and straightening tool. No preview
//! overlays, scaled thumbnails or display colours enter the WB calculation.
use crate::{
    C, auto, desk,
    develop::{Linear, Recipe, dimensions, render_part},
    egui::{self, Rect, Ui, Vec2, vec2},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub sample: u32,
    pub size: u32,
    pub zoom: u32,
    pub delay: u32,
    pub stay: bool,
    pub fine: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            sample: 5,
            size: 176,
            zoom: 8,
            delay: 250,
            stay: false,
            fine: false,
        }
    }
}
impl Options {
    pub fn load() -> Self {
        let mut o: Self = desk::db()
            .and_then(|db| desk::get(&db, "precision09"))
            .unwrap_or_default();
        if ![1, 3, 5, 11].contains(&o.sample) {
            o.sample = 5
        }
        o.size = o.size.clamp(144, 280);
        o.zoom = o.zoom.clamp(4, 16);
        o.delay = o.delay.clamp(100, 800);
        o
    }
    pub fn menu(&mut self, ui: &mut Ui, status: &mut String) {
        ui.menu_button("Precision", |ui| {
            ui.set_min_width(235.);
            ui.strong("White balance");
            ui.horizontal(|ui| {
                for w in [1, 3, 5, 11] {
                    ui.selectable_value(&mut self.sample, w, format!("{w}×{w}"));
                }
            });
            ui.checkbox(&mut self.stay, "Keep picker active after sampling");
            ui.separator();
            ui.strong("Precision loupe");
            ui.add(
                egui::Slider::new(&mut self.size, 144..=280)
                    .text("Size")
                    .suffix(" px"),
            );
            ui.add(
                egui::Slider::new(&mut self.zoom, 4..=16)
                    .text("Magnification")
                    .suffix("×"),
            );
            ui.add(
                egui::Slider::new(&mut self.delay, 100..=800)
                    .text("Hold")
                    .suffix(" ms"),
            );
            ui.checkbox(&mut self.fine, "Edit endpoints until Enter");
            ui.small(
                "Hold either point to magnify. In edit mode drag an endpoint or use arrow keys.",
            );
            ui.horizontal(|ui| {
                if ui.button("Defaults").clicked() {
                    *self = Self::default();
                }
                if ui.button("Save defaults").clicked() {
                    *status = match desk::db().and_then(|db| desk::put(&db, "precision09", self)) {
                        Ok(_) => "Precision defaults saved".to_owned(),
                        Err(e) => e,
                    };
                    ui.close_menu();
                }
            });
        });
    }
}
fn window(index: u32, length: u32, radius: u32) -> (u32, u32) {
    let lo = index.saturating_sub(radius);
    (lo, (index + radius + 1).min(length) - lo)
}
#[derive(Clone, Copy)]
pub struct Sample {
    pub balance: Option<(f32, f32)>,
    pub rgb: [u8; 3],
}
fn average(patch: &Linear) -> Sample {
    let mut sum = [0_u32; 3];
    for p in patch.pixels() {
        for (x, c) in sum.iter_mut().zip(p.0) {
            *x += u32::from(c)
        }
    }
    let n = patch.width() * patch.height();
    let rgb = sum.map(|v| ((v + n * 128) / (257 * n)) as u8);
    let balance = if patch.as_raw().iter().all(|v| (1200..64500).contains(v)) {
        auto::balance(patch)
    } else {
        None
    };
    Sample { balance, rgb }
}
pub struct View<'a> {
    pub image: Rect,
    pub bounds: Rect,
    pub src: &'a Linear,
    pub recipe: Recipe,
    pub options: Options,
}
impl View<'_> {
    pub fn paint(&self, ui: &Ui, uv: Vec2, picker: bool) -> Sample {
        let o = self.options;
        let recipe = if picker {
            Recipe::default().merge(
                self.recipe.clone(),
                [false, false, true, true, false, false],
            )
        } else {
            self.recipe.clone()
        };
        let [w, h] = dimensions(self.src, recipe.clone());
        let x = ((uv.x * w as f32) as u32).min(w - 1);
        let y = ((uv.y * h as f32) as u32).min(h - 1);
        let edge = (o.size as f32)
            .min(self.bounds.width() - 12.)
            .min(self.bounds.height() - 42.)
            .max(32.);
        let radius = ((edge / (2. * o.zoom as f32)) as u32).max(o.sample / 2 + 1);
        let step = edge / (2 * radius + 1) as f32;
        let (left, width) = window(x, w, radius);
        let (top, height) = window(y, h, radius);
        let img = render_part(self.src, recipe, u32::MAX, Some([left, top, width, height]));
        let (x0, nx) = window(x, w, o.sample / 2);
        let (y0, ny) = window(y, h, o.sample / 2);
        let patch = image::imageops::crop_imm(&img, x0 - left, y0 - top, nx, ny).to_image();
        let sample = average(&patch);
        let pos = self.image.min + uv * self.image.size();
        if picker {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            let pen = ui.painter_at(self.bounds);
            let stem = [pos + vec2(2., -2.), pos + vec2(14., -14.)];
            let stop = [pos + vec2(8., -16.), pos + vec2(16., -8.)];
            for (extra, c) in [(2., C::BLACK), (0., C::WHITE)] {
                pen.line_segment(stem, (3. + extra, c));
                pen.line_segment(stop, (2. + extra, c));
                pen.circle_filled(pos + vec2(16., -16.), 3. + extra * 0.5, c);
                pen.circle_stroke(pos, 2.5, (1. + extra, c));
            }
            pen.line_segment([pos + vec2(5., -5.), pos + vec2(11., -11.)], (1., C::BLACK));
        }
        let extent = vec2(edge, edge + 24.);
        let mut at = pos + vec2(25., 22.);
        if at.x + extent.x > self.bounds.right() {
            at.x = pos.x - extent.x - 25.
        }
        if at.y + extent.y > self.bounds.bottom() {
            at.y = pos.y - extent.y - 22.
        }
        at = at
            .min(self.bounds.max - extent - Vec2::splat(5.))
            .max(self.bounds.min + Vec2::splat(5.));
        let box_rect = Rect::from_min_size(at, extent);
        let painter = ui.painter_at(self.bounds);
        painter.rect_filled(box_rect.expand(4.), 5., C::from_gray(18));
        let centre = at + Vec2::splat(edge * 0.5);
        let pixels = img
            .pixels()
            .map(|px| {
                let [r, g, b] = px.0.map(|v| (v >> 8) as u8);
                C::from_rgb(r, g, b)
            })
            .collect();
        let tex = ui.ctx().load_texture(
            "Precision",
            crate::colour::for_display(egui::ColorImage {
                size: [width as usize, height as usize],
                pixels,
            }),
            egui::TextureOptions::NEAREST,
        );
        let start = centre - vec2((x - left) as f32 + 0.5, (y - top) as f32 + 0.5) * step;
        painter.image(
            tex.id(),
            Rect::from_min_size(start, vec2(width as f32, height as f32) * step),
            Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.)),
            C::WHITE,
        );
        let marker = C::from_rgb(255, 215, 66);
        let outline = |r: Rect, c: C| {
            for (a, b) in [
                (r.left_top(), r.right_top()),
                (r.right_top(), r.right_bottom()),
                (r.right_bottom(), r.left_bottom()),
                (r.left_bottom(), r.left_top()),
            ] {
                painter.line_segment([a, b], (3., C::BLACK));
                painter.line_segment([a, b], (1., c));
            }
        };
        if picker {
            for i in 1..=radius * 2 {
                let d = i as f32 * step;
                painter.vline(at.x + d, at.y..=at.y + edge, (1., C::from_black_alpha(58)));
                painter.hline(at.x..=at.x + edge, at.y + d, (1., C::from_black_alpha(58)));
            }
            let p = centre - vec2((x - x0) as f32 + 0.5, (y - y0) as f32 + 0.5) * step;
            outline(
                Rect::from_min_size(p, vec2(nx as f32, ny as f32) * step),
                if sample.balance.is_some() {
                    marker
                } else {
                    C::LIGHT_RED
                },
            );
        }
        if !picker || o.sample > 1 {
            outline(Rect::from_center_size(centre, Vec2::splat(step)), C::WHITE)
        }
        let [r, g, b] = sample.rgb;
        let label = if picker {
            if sample.balance.is_some() {
                format!("RGB {r}  {g}  {b}")
            } else {
                "Too dark or clipped".to_owned()
            }
        } else {
            format!("x {}  y {}", x + 1, y + 1)
        };
        painter.text(
            at + vec2(edge * 0.5, edge + 12.),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(12.),
            C::WHITE,
        );
        sample
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn centred_at_edges() {
        assert_eq!(window(0, 20, 2), (0, 3));
        assert_eq!(window(19, 20, 2), (17, 3));
        assert_eq!(window(7, 20, 2), (5, 5));
    }
    #[test]
    fn reject_partial_clipping() {
        let mut img = Linear::from_pixel(5, 5, image::Rgb([32768; 3]));
        let s = average(&img);
        assert_eq!(s.rgb, [128; 3]);
        assert_eq!(s.balance, Some((0., 0.)));
        img[(0, 1)][0] = 65535;
        assert!(average(&img).balance.is_none());
    }
}
