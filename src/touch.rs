//! Touch-only gestures in logical screen points. Leave taps, long press,
//! mouse input and individual pen strokes to egui's standard pointer path.
use eframe::egui::{self, Event, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2};

#[derive(Default, Clone, Copy)]
struct Contacts {
    primary: Option<(TouchDeviceId, TouchId, Pos2)>,
    multiple: bool,
}

#[derive(Default)]
pub struct Gesture {
    pub multi: bool,
    pub single: bool,
    pub pinch: Option<Pinch>,
    pub swipe: i8,
}

#[derive(Clone, Copy)]
pub struct Pinch {
    pub center: Pos2,
    pub delta: Vec2,
    pub factor: f32,
}

impl Pinch {
    pub fn pan(self, origin: Pos2, pan: Vec2, ratio: f32) -> Vec2 {
        let anchor = self.center - origin;
        anchor + (pan + self.delta - anchor) * ratio
    }
}

impl Contacts {
    fn read(&mut self, events: &[Event], area: Rect, active: bool) -> Gesture {
        let mut g = Gesture {
            multi: self.multiple,
            single: self.primary.is_some(),
            ..Default::default()
        };
        for event in events {
            let Event::Touch {
                device_id,
                id,
                phase,
                pos,
                ..
            } = *event
            else {
                continue;
            };
            match phase {
                TouchPhase::Start if self.primary.is_some() => {
                    self.multiple = true;
                    g.multi = true;
                    g.swipe = 0;
                }
                TouchPhase::Start if !self.multiple && area.contains(pos) => {
                    self.primary = Some((device_id, id, pos));
                    g.single = true;
                }
                TouchPhase::End | TouchPhase::Cancel => {
                    if let Some((device, finger, start)) = self.primary
                        && device == device_id
                        && finger == id
                    {
                        self.primary = None;
                        let d = pos - start;
                        if phase == TouchPhase::End
                            && !g.multi
                            && d.x.abs() > 56.
                            && d.x.abs() > 1.65 * d.y.abs()
                        {
                            g.swipe = if d.x < 0. { 1 } else { -1 };
                        }
                    }
                }
                _ => {}
            }
        }
        if !active {
            *self = Self::default();
        }
        g.single &= !g.multi;
        g
    }
}

pub fn gesture(ui: &egui::Ui, rect: Rect, name: &'static str) -> Gesture {
    let ctx = ui.ctx();
    if !ctx.input(|i| i.has_touch_screen()) {
        return Gesture::default();
    }
    let id = ui.id().with(name);
    let pass = ctx.cumulative_pass_nr();
    let mut state = ctx
        .data(|d| d.get_temp::<(u64, Contacts)>(id))
        .filter(|(p, _)| p.checked_add(1) == Some(pass))
        .map(|(_, s)| s)
        .unwrap_or_default();
    let area = rect.intersect(ui.clip_rect());
    let blocked = !ui.is_enabled()
        || ctx
            .input(|i| i.pointer.press_origin())
            .is_some_and(|p| ctx.layer_id_at(p).is_some_and(|l| l != ui.layer_id()));
    let mut g = ctx.input(|i| {
        state.read(
            &i.events,
            if blocked { Rect::NOTHING } else { area },
            i.focused && i.any_touches(),
        )
    });
    if state.primary.is_some() || state.multiple {
        ctx.data_mut(|d| d.insert_temp(id, (pass, state)));
    }
    if blocked {
        return Gesture::default();
    }
    if g.multi
        && let Some(m) = ctx.multi_touch()
        && m.num_touches == 2
        && m.zoom_delta.is_finite()
        && m.zoom_delta > 0.
        && m.translation_delta.is_finite()
        && m.center_pos.is_finite()
        && area.contains(m.center_pos)
    {
        g.pinch = Some(Pinch {
            center: m.center_pos,
            delta: m.translation_delta,
            factor: m.zoom_delta.clamp(0.5, 2.),
        });
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};
    fn finger(n: u64, phase: TouchPhase, x: f32, y: f32) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(n),
            phase,
            pos: pos2(x, y),
            force: None,
        }
    }
    #[test]
    fn swipes_are_scoped_directional_and_cancel_safe() {
        use TouchPhase::*;
        for (start, x, y, phase, expected) in [
            (150., 40., 55., End, 1),
            (20., 150., 50., End, -1),
            (150., 40., 55., Cancel, 0),
            (150., 45., 175., End, 0),
            (230., 100., 55., End, 0),
            (80., 60., 50., End, 0),
        ] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(200., 200.));
            let mut s = Contacts::default();
            assert_eq!(s.read(&[finger(1, Start, start, 50.)], area, true).swipe, 0);
            assert_eq!(
                s.read(&[finger(1, phase, x, y)], area, false).swipe,
                expected
            );
        }
    }
    #[test]
    fn lifting_either_finger_never_navigates() {
        use TouchPhase::*;
        for first in [1, 2] {
            let mut s = Contacts::default();
            assert!(
                s.read(
                    &[finger(1, Start, 10., 10.), finger(2, Start, 80., 10.)],
                    Rect::EVERYTHING,
                    true
                )
                .multi
            );
            for id in [first, 3 - first] {
                let g = s.read(&[finger(id, End, 190., 10.)], Rect::EVERYTHING, id == first);
                assert!(g.multi);
                assert_eq!(g.swipe, 0);
            }
            assert!(!s.multiple);
        }
    }
    #[test]
    fn simultaneous_zoom_and_drag_keep_the_same_pixel_under_the_midpoint() {
        let p = Pinch {
            center: pos2(230., 120.),
            delta: vec2(18., -9.),
            factor: 1.75,
        };
        let origin = pos2(150., 150.);
        let pan = vec2(8., 2.);
        let pixel = p.center - p.delta - origin - pan;
        assert_eq!(
            origin + p.pan(origin, pan, p.factor) + pixel * p.factor,
            p.center
        );
    }
    #[test]
    fn egui_pinch_across_frames_and_lift() {
        use TouchPhase::*;
        let ctx = egui::Context::default();
        let frame = |events: Vec<Event>| {
            let mut out = Gesture::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 480.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        out = gesture(ui, ui.max_rect(), "test");
                    });
                },
            );
            out
        };
        frame(vec![]);
        let pos = pos2(150., 120.);
        let first = frame(vec![
            finger(1, Start, pos.x, pos.y),
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ]);
        assert!(first.single);
        assert!(frame(vec![finger(2, Start, 250., 120.)]).multi);
        let pinch = frame(vec![
            finger(1, Move, 120., 120.),
            finger(2, Move, 280., 120.),
        ])
        .pinch
        .unwrap();
        assert!((pinch.factor - 1.6).abs() < 0.001);
        assert_eq!(pinch.center, pos2(200., 120.));
        assert!(frame(vec![finger(2, End, 280., 120.)]).multi);
        assert_eq!(frame(vec![finger(1, End, 50., 120.)]).swipe, 0);
    }
}
