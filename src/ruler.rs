//! Normalized coordinates preserve endpoints across zoom changes.
use crate::{
    C,
    egui::{self, Key, Rect, Response, Ui, Vec2, vec2},
};
#[derive(Default)]
pub struct Ruler {
    pub active: bool,
    anchor: Option<Vec2>,
    end: Option<Vec2>,
    press: Option<(egui::Pos2, f64)>,
    first: bool,
    fine_hold: bool,

    axis: i8,
}
fn correction(d: Vec2) -> f32 {
    let a = d.y.atan2(d.x).to_degrees();
    (a / 90.).round() * 90. - a
}
impl Ruler {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn toggle(&mut self) {
        *self = Self {
            active: !self.active,
            ..Default::default()
        };
    }
    pub fn show(
        &mut self,
        ui: &Ui,
        hit: &Response,
        image: Rect,
        angle: &mut f32,
        dims: [u32; 2],
        view: Option<&crate::precision::View<'_>>,
    ) {
        if !self.active {
            return;
        }
        if hit.secondary_clicked() {
            self.clear();
            return;
        }
        let bounds = image.intersect(hit.rect);
        if !bounds.is_positive() {
            return;
        }
        let opts = view.map(|v| v.options).unwrap_or_default();
        let fine = opts.fine;
        let primary = egui::PointerButton::Primary;
        let released = hit.drag_stopped_by(primary)
            || hit.clicked_by(primary)
            || (self.press.is_some() && ui.input(|i| i.pointer.button_released(primary)));
        let (cursor, now, origin, down) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.time,
                i.pointer.press_origin(),
                i.pointer.primary_down(),
            )
        });
        let cursor = cursor.unwrap_or(bounds.center());
        let uv = |p: egui::Pos2| (bounds.clamp(p) - image.min) / image.size();
        let pos = |v: Vec2| image.min + v * image.size();
        if self.press.is_none() && ((hit.is_pointer_button_down_on() && down) || released) {
            let at = origin.unwrap_or(cursor);
            if bounds.contains(at) {
                self.press = Some((at, now));
                self.fine_hold = false;

                self.first = if let (Some(a), Some(b)) = (self.anchor, self.end) {
                    at.distance(pos(a)) < at.distance(pos(b))
                } else {
                    self.anchor.is_none()
                };
                if self.anchor.is_none() {
                    self.anchor = Some(uv(at));
                }
            }
        }
        let mut magnify = None;
        if let Some((at, time)) = self.press {
            let delay = opts.delay as f64 / 1000.;
            let elapsed = now - time;
            if elapsed >= delay {
                self.fine_hold = true;
            }
            // Movement before the delay switches from placing the first
            // endpoint to dragging the second. Pause to magnify that endpoint.
            if !self.fine_hold && cursor.distance(at) > 3. {
                self.press = Some((cursor, now));
            }
            if self.end.is_none()
                && self.first
                && !self.fine_hold
                && self.anchor.is_some_and(|p| cursor.distance(pos(p)) >= 6.)
            {
                self.first = false;
            }
            if self.first {
                if self.fine_hold || self.end.is_some() {
                    self.anchor = Some(uv(cursor));
                }
            } else {
                self.end = Some(uv(cursor));
            }
            if self.fine_hold {
                magnify = Some(uv(cursor));
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        (delay - elapsed).max(0.001),
                    ));
            }
            if released || !down {
                self.press = None;
            }
        }
        let keyboard = !ui.ctx().wants_keyboard_input() && !ui.input(|i| i.modifiers.command);
        if keyboard && self.anchor.is_some() {
            let delta = ui.input(|i| {
                if i.key_pressed(Key::H) {
                    self.axis = 1
                }
                if i.key_pressed(Key::V) {
                    self.axis = 2
                }
                if i.key_pressed(Key::B) {
                    self.axis = 0
                }
                if i.key_pressed(Key::Num1) {
                    self.first = true
                }
                if i.key_pressed(Key::Num2) && self.end.is_some() {
                    self.first = false
                }
                let d = |a, b| i.key_pressed(a) as i32 - i.key_pressed(b) as i32;
                vec2(
                    d(Key::ArrowRight, Key::ArrowLeft) as f32,
                    d(Key::ArrowDown, Key::ArrowUp) as f32,
                )
            });
            if delta != Vec2::ZERO {
                let handle = if self.first {
                    &mut self.anchor
                } else {
                    &mut self.end
                };
                if let Some(p) = handle {
                    *p = (*p + delta / vec2(dims[0].max(1) as f32, dims[1].max(1) as f32))
                        .clamp(Vec2::ZERO, Vec2::splat(1.));
                    magnify = Some(*p);
                }
            }
        }
        let painter = ui.painter_at(hit.rect);
        let mut label =
            "Click or drag along an edge    ·    Hold to magnify    ·    Esc to cancel".to_owned();
        if let Some(start) = self.anchor {
            let from = pos(start);
            let at = pos(self.end.unwrap_or_else(|| uv(cursor)));
            let d = at - from;
            let horizontal = match self.axis {
                1 => true,
                2 => false,
                _ => d.x.abs() >= d.y.abs(),
            };
            let guide = if horizontal {
                egui::pos2(at.x, from.y)
            } else {
                egui::pos2(from.x, at.y)
            };
            let change = match self.axis {
                1 => -(d.y / d.x).atan().to_degrees(),
                2 => (d.x / d.y).atan().to_degrees(),
                _ => correction(d),
            };
            let target = *angle + change;
            let long = d.length() >= 6.;
            let valid = (-45.0..=45.0).contains(&target);
            if long {
                let key = |s| crate::hotkeys::hint(ui.ctx(), true, s);
                let tip = if !valid {
                    format!("Outside ±45° · {} for automatic axis", key("B"))
                } else if fine {
                    format!(
                        "{} select · arrows adjust · {} lock · {} applies",
                        key("1 / 2"),
                        key("H / V"),
                        key("Enter")
                    )
                } else {
                    "Release or click to apply · Esc cancels".to_owned()
                };
                label = format!(
                    "{}   {target:+.2}°   ·   {tip}",
                    if horizontal { "Horizontal" } else { "Vertical" }
                );
                painter.line_segment([from, guide], (1_f32, C::from_white_alpha(210)));
                painter.line_segment([from, at], (4_f32, C::from_black_alpha(185)));
                painter.line_segment([from, at], (1.7_f32, C::from_rgb(255, 209, 71)));
            }
            for (p, selected) in [(from, self.first), (at, !self.first)] {
                painter.circle_filled(p, 4., C::BLACK);
                painter.circle_stroke(
                    p,
                    4.,
                    (1.5_f32, if selected { C::YELLOW } else { C::WHITE }),
                );
            }
            if released && !long {
                self.end = None;
                self.first = true;
            }
            if long
                && valid
                && self.end.is_some()
                && ((released && !fine) || (keyboard && ui.input(|i| i.key_pressed(Key::Enter))))
            {
                *angle = target;
                self.clear();
            }
        }
        if let (Some(p), Some(v)) = (magnify, view) {
            v.paint(ui, p, false);
        }
        let pos = hit.rect.center_top() + vec2(0., 18.);
        let text = painter.layout_no_wrap(label, egui::FontId::proportional(13.), C::WHITE);
        let bounds = Rect::from_center_size(pos, text.size());
        painter.rect_filled(bounds.expand(6.), 4., C::from_black_alpha(205));
        painter.galley(bounds.min, text, C::WHITE);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direction_independent() {
        for d in [
            vec2(100., 10.),
            vec2(-100., -10.),
            vec2(-10., 100.),
            vec2(10., -100.),
        ] {
            assert!((correction(d) + 5.71059).abs() < 0.001);
        }
    }
    #[test]
    fn rendered_edges_are_level_and_plumb() {
        use crate::develop::{Linear, Recipe, render};
        for vertical in [false, true] {
            for slope in [-0.46_f32, 0.12, 0.8] {
                let src = Linear::from_fn(201, 201, |x, y| {
                    let (u, v) = if vertical { (y, x) } else { (x, y) };
                    let bright = v as f32 - 100. >= slope * (u as f32 - 100.);
                    image::Rgb([if bright { 65535 } else { 0 }; 3])
                });
                let direction = if vertical {
                    vec2(slope, 1.)
                } else {
                    vec2(1., slope)
                };
                let recipe = Recipe {
                    angle: correction(direction),
                    ..Recipe::default()
                };
                let out = render(&src, recipe, 201);
                for i in 12..189 {
                    let channel = |j| out[if vertical { (j, i) } else { (i, j) }][0];
                    assert!(
                        channel(96) < 1000 && channel(104) > 64000,
                        "{vertical} {slope} {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn consecutive_clicks_and_drag() {
        for drag in [false, true] {
            let ctx = egui::Context::default();
            let mut r = Ruler::default();
            r.toggle();
            let mut a = 0.;
            let mut frame = |pos: egui::Pos2, down: Option<bool>| {
                let mut input = egui::RawInput::default();
                input.events.push(egui::Event::PointerMoved(pos));
                if let Some(pressed) = down {
                    input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (image, hit) =
                            ui.allocate_exact_size(vec2(300., 200.), egui::Sense::click_and_drag());
                        r.show(ui, &hit, image, &mut a, [300, 200], None);
                    });
                });
            };
            let p = egui::pos2(45., 50.);
            let q = p + vec2(100., 10.);
            frame(p, None);
            frame(p, Some(true));
            if !drag {
                frame(p, Some(false));
            }
            frame(q, None);
            if !drag {
                frame(q, Some(true));
            }
            frame(q, Some(false));
            assert!(
                !r.active && (a + 5.71059).abs() < 0.01,
                "drag={drag} angle={a}"
            );
        }
    }

    #[test]
    fn hold_then_refine_both_points() {
        let ctx = egui::Context::default();
        let mut ruler = Ruler::default();
        ruler.toggle();
        let mut angle = 0.;
        let mut frame = |time: f64, x: f32, y: f32, down: Option<bool>| {
            let pos = egui::pos2(x, y);
            let mut input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = down {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (image, hit) =
                        ui.allocate_exact_size(vec2(300., 200.), egui::Sense::click_and_drag());
                    ruler.show(ui, &hit, image, &mut angle, [300, 200], None);
                });
            });
            (ruler.active, ruler.fine_hold, angle)
        };
        frame(0., 35., 45., None);
        frame(0.1, 35., 45., Some(true));
        assert!(frame(0.4, 35., 45., None).1);
        frame(0.5, 50., 50., None);
        let start = frame(0.6, 50., 50., Some(false));
        assert!(start.0 && start.2 == 0.);
        frame(0.7, 140., 58., Some(true));
        assert!(frame(1.0, 140., 58., None).1);
        frame(1.1, 150., 60., None);
        let end = frame(1.2, 150., 60., Some(false));
        assert!(!end.0 && (end.2 + 5.71059).abs() < 0.01);
    }
}
