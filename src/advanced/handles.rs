use super::*;

// Invert the same sensor projection used by the renderer. Starting from the
// center keeps the solve stable even for quarter turns and heavy cropping.
impl Projection {
    pub(super) fn unmap(&self, target: Vec2) -> Option<Vec2> {
        let mut uv = Vec2::splat(0.5);
        for _ in 0..10 {
            let at = self.map(uv);
            let d = target - at;
            if d.length_sq() < 1e-12 {
                return Some(uv);
            }
            let du = self.map(uv + vec2(0.0005, 0.)) - at;
            let dv = self.map(uv + vec2(0., 0.0005)) - at;
            let det = du.x * dv.y - du.y * dv.x;
            if det.abs() < 1e-14 {
                return None;
            }
            uv += vec2(d.x * dv.y - d.y * dv.x, du.x * d.y - du.y * d.x) * (0.0005 / det);
        }
        ((self.map(uv) - target).length_sq() < 1e-8).then_some(uv)
    }
}
// Keep legacy coordinates bit-identical. An optional v1 offset adds whole
// sensor widths and heights to the two fractional gradient coordinates.
pub(super) fn zero(v: &[[i8; 2]; 2]) -> bool {
    *v == [[0; 2]; 2]
}
impl Mask {
    #[inline]
    pub(super) fn anchor(&self, i: usize) -> Vec2 {
        let [x, y] = self.offset_v1[i];
        point(self.points[i]) + vec2(x as f32, y as f32)
    }
    pub(super) fn set_anchor(&mut self, i: usize, uv: Vec2) {
        if !matches!(self.kind, Kind::Linear | Kind::Radial) {
            self.points[i] = pack(uv);
            return;
        }
        let uv = uv.clamp(Vec2::splat(-8.), Vec2::splat(9.));
        let shift = (uv - uv.clamp(Vec2::ZERO, Vec2::splat(1.))).abs().ceil()
            * vec2(uv.x.signum(), uv.y.signum());
        self.offset_v1[i] = [shift.x as i8, shift.y as i8];
        self.points[i] = pack(uv - shift);
    }
}
#[derive(Clone, Copy)]
pub(super) enum Drag {
    New(Vec2),
    Start(Vec2),
    End(Vec2),
    Shift {
        origin: Vec2,
        a: Vec2,
        b: Vec2,
    },
    Axis {
        origin: Vec2,
        initial: u8,
    },
    Feather(Vec2),
    Rotate {
        center: Vec2,
        arm: Vec2,
        pointer: Vec2,
    },
    Miss,
}
type Pins = [egui::Pos2; 4];
pub(super) fn handles(m: &Mask, projection: &Projection, image: Rect) -> Option<Pins> {
    if m.count != 2
        || !matches!(
            m.kind,
            Kind::Linear | Kind::Radial | Kind::Eye | Kind::Portrait
        )
    {
        return None;
    }
    let asp = projection.aspect();
    let a = m.anchor(0);
    let b = m.anchor(1);
    let d = (b - a) * asp;
    let c = if m.kind == Kind::Linear {
        (a + b) * 0.5
    } else {
        a + vec2(-d.y, d.x) * (m.axis as f32 * 0.01) / asp
    };
    let project = |p| projection.unmap(p).map(|uv| image.min + uv * image.size());
    let [x, y, z] = [project(a)?, project(b)?, project(c)?];
    let fourth = if m.kind == Kind::Linear {
        // The rotation grip is separate even on very short gradients.
        z + (y - x).normalized().rot90() * 52.
    } else {
        project(a - (b - a) * (1. - m.feather as f32 * 0.01)).unwrap_or(x)
    };
    Some([x, y, z, fourth])
}
// Offset grips, not geometry. Short lines still offer four separate controls.
fn grips(m: &Mask, [mut a, mut b, mut c, mut h]: Pins) -> Pins {
    if m.kind == Kind::Linear && a.distance(b) < 52. {
        let n = if a == b {
            vec2(0., 1.)
        } else {
            (b - a).normalized().rot90()
        };
        a -= n * 30.;
        b += n * 30.;
        h = c + n * 65.;
    } else if matches!(m.kind, Kind::Radial | Kind::Eye) {
        // Keep the centre available even on a tiny or very thin ellipse.
        // Tethers in paint() still point to the true projected handles.
        let major = if b == a {
            vec2(1., 0.)
        } else {
            (b - a).normalized()
        };
        if b.distance(a) < 30. {
            b = a + major * 30.;
        }
        if c.distance(a) < 30. {
            let minor = if c == a {
                vec2(-major.y, major.x)
            } else {
                (c - a).normalized()
            };
            c = a + minor * 30.;
        }
        if h.distance(a) < 30. {
            h = a - major * 30.;
        }
    }
    [a, b, c, h]
}
fn hit(m: &Mask, pins: Pins, mouse: egui::Pos2, touch: bool) -> Option<usize> {
    grips(m, pins)
        .into_iter()
        .enumerate()
        .take(if matches!(m.kind, Kind::Linear | Kind::Radial) {
            4
        } else {
            3
        })
        .map(|(i, p)| (i, p.distance(mouse)))
        .filter(|(_, r)| *r <= if touch { 22. } else { 11. })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}
pub(super) fn paint(
    painter: &egui::Painter,
    m: &Mask,
    pins: Pins,
    mouse: Option<egui::Pos2>,
    touch: bool,
) {
    let [a, b, c, h] = pins;
    let hot = mouse.and_then(|mouse| hit(m, pins, mouse, touch));
    for (width, col) in [(3., C::from_black_alpha(180)), (1., C::WHITE)] {
        let stroke = (width, col);
        painter.line_segment([a, b], stroke);
        if m.kind == Kind::Linear {
            for p in [a, b, c] {
                painter.line_segment([p - (h - c), p + (h - c)], stroke);
            }
        } else {
            painter.line_segment([a, c], stroke);
            if m.kind == Kind::Radial {
                for factor in [1., 1. - m.feather as f32 * 0.01] {
                    let ellipse = (0..64)
                        .map(|i| {
                            let (s, t) = (std::f32::consts::TAU * i as f32 / 64.).sin_cos();
                            a + ((b - a) * s + (c - a) * t) * factor
                        })
                        .collect();
                    painter.add(egui::Shape::closed_line(ellipse, stroke));
                }
            }
        }
    }
    for (i, p) in grips(m, pins).into_iter().enumerate().take(
        if matches!(m.kind, Kind::Linear | Kind::Radial) {
            4
        } else {
            3
        },
    ) {
        if p != pins[i] {
            painter.line_segment([pins[i], p], (1., C::WHITE));
        }
        let hover = hot == Some(i);
        painter.circle(
            p,
            if hover { 7. } else { 5. },
            if hover {
                C::YELLOW
            } else if i == 3 {
                C::LIGHT_GREEN
            } else if i == 2 {
                C::LIGHT_BLUE
            } else {
                C::WHITE
            },
            (1.5, C::BLACK),
        );
        if hover {
            let name = match (i, m.kind) {
                (0, Kind::Linear) => "Start",
                (1, _) => "End",
                (2, Kind::Linear) => "Move",
                (2, _) => "Axis",
                (3, Kind::Linear) => "Rotate",
                (3, _) => "Feather",
                _ => "Move",
            };
            let pos = p + vec2(0., -13.);
            let label =
                painter.layout_no_wrap(name.into(), egui::FontId::proportional(12.), C::WHITE);
            let at = pos - label.size() * vec2(0.5, 1.);
            painter.rect_filled(
                Rect::from_min_size(at, label.size()).expand(3.),
                3.,
                C::from_black_alpha(200),
            );
            painter.galley(at, label, C::WHITE);
        }
    }
}
impl Drag {
    pub(super) fn begin(
        m: &Mask,
        pins: Option<Pins>,
        mouse: egui::Pos2,
        origin: Vec2,
        touch: bool,
    ) -> Self {
        let a = m.anchor(0);
        let b = m.anchor(1);
        match (pins.and_then(|p| hit(m, p, mouse, touch)), m.kind) {
            (Some(0), Kind::Linear) => Self::Start(a - origin),
            (Some(1), _) => Self::End(b - origin),
            (Some(2), Kind::Radial | Kind::Eye | Kind::Portrait) => Self::Axis {
                origin,
                initial: m.axis,
            },
            (Some(3), Kind::Linear) => Self::Rotate {
                center: (a + b) * 0.5,
                arm: (b - a) * 0.5,
                pointer: origin - (a + b) * 0.5,
            },
            (Some(3), Kind::Radial) => {
                Self::Feather(a - (b - a) * (1. - m.feather as f32 * 0.01) - origin)
            }
            (Some(_), _) => Self::Shift { origin, a, b },
            (None, Kind::Linear | Kind::Radial | Kind::Eye) if m.count == 2 => Self::Miss,
            _ => Self::New(origin),
        }
    }
    pub(super) fn update(self, m: &mut Mask, end: Vec2, asp: Vec2) {
        if !end.is_finite() {
            return;
        }
        match self {
            Self::New(start) => {
                if !start.is_finite() || (end - start).length_sq() < 1e-8 {
                    return;
                }
                m.set_anchor(0, start);
                m.set_anchor(1, end);
                m.count = 2;
            }
            Self::Start(offset) => m.set_anchor(0, end + offset),
            Self::End(offset) => m.set_anchor(1, end + offset),
            Self::Shift { origin, a, b } => {
                let (lo, hi) = if matches!(m.kind, Kind::Linear | Kind::Radial) {
                    (-8., 9.)
                } else {
                    (0., 1.)
                };
                let delta =
                    (end - origin).clamp(Vec2::splat(lo) - a.min(b), Vec2::splat(hi) - a.max(b));
                m.set_anchor(0, a + delta);
                m.set_anchor(1, b + delta);
            }
            Self::Rotate {
                center,
                arm,
                pointer,
            } => {
                let delta = (end - center) * asp;
                if delta.length_sq() < 1e-10 {
                    return;
                }
                let rot = egui::emath::Rot2::from_angle(delta.angle() - (pointer * asp).angle());
                let d = (rot * (arm * asp)) / asp;
                m.set_anchor(0, center - d);
                m.set_anchor(1, center + d);
            }
            Self::Feather(offset) => {
                let a = m.anchor(0);
                let d = (m.anchor(1) - a) * asp;
                let v = (end - a + offset) * asp;
                let scale = d.length_sq().max(1e-10);
                m.feather = (100. * (1. + v.dot(d) / scale)).round().clamp(0., 100.) as u8;
            }
            Self::Axis { origin, initial } => {
                // Use displacement from the actual press, not the grip position.
                // This also avoids a jump when a finger lands off centre.
                let d = (m.anchor(1) - m.anchor(0)) * asp;
                let v = (end - origin) * asp;
                let delta = v.dot(vec2(-d.y, d.x)) / d.length_sq().max(1e-10);
                m.axis = (initial as f32 + 100. * delta)
                    .abs()
                    .round()
                    .clamp(5., 200.) as u8;
            }
            Self::Miss => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_handles_follow_crop_and_lens() {
        for turns in 0..4 {
            let projection = Projection::new(
                Recipe {
                    turns,
                    angle: 5.,
                    crop: [0.15, 0.11, 0.1, 0.03],
                    distortion: 22.,
                    horizontal: -7.,
                    ..Default::default()
                },
                [3000, 2000],
            );
            for uv in [vec2(0.1, 0.75), vec2(0.25, 0.5), vec2(0.8, 0.93)] {
                assert!((projection.unmap(projection.map(uv)).unwrap() - uv).length() < 0.0002);
            }
        }
    }
    #[test]
    fn drag_preserves_radius_and_changes_axis() {
        let mut m = Mask {
            kind: Kind::Radial,
            ..Default::default()
        };
        let a = vec2(0.1, 0.2);
        let b = vec2(0.3, 0.2);
        let asp = vec2(1.5, 1.);
        Drag::New(a).update(&mut m, b, asp);
        Drag::Shift { origin: a, a, b }.update(&mut m, vec2(0.9, 0.4), asp);
        assert!(((m.anchor(1) - m.anchor(0)).length() - 0.2).abs() < 0.0001);
        assert!((m.anchor(1).x - 1.1).abs() < 0.0001);
        Drag::Axis {
            origin: vec2(0.8, 0.7),
            initial: m.axis,
        }
        .update(&mut m, vec2(0.8, 0.55), asp);
        assert_eq!(m.axis, 50);
    }

    #[test]
    fn signed_gradients_round_trip_and_sample_outside() {
        let mut m = Mask {
            kind: Kind::Linear,
            feather: 100,
            ..Default::default()
        };
        let asp = Vec2::splat(1.);
        Drag::New(vec2(0., 0.)).update(&mut m, vec2(1., 1.), asp);
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("offset_v1"));
        assert_eq!(serde_json::from_str::<Mask>(&json).unwrap(), m);
        Drag::New(vec2(-0.5, 0.5)).update(&mut m, vec2(1.5, 0.5), asp);
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Mask>(&json).unwrap(), m);
        assert!((m.anchor(0).x + 0.5).abs() < 0.00002);
        assert!((m.anchor(1).x - 1.5).abs() < 0.00002);
        assert!((m.weight(vec2(0., 0.5), asp, [0.; 3]) - 0.84375).abs() < 0.00002);
        let mut a = Advanced::default();
        a.masks[0] = m;
        assert!(valid(&a));
        a.masks[0].offset_v1[0][0] = 9;
        assert!(!valid(&a));
    }
    #[test]
    fn short_linear_grips_miss_and_rotation() {
        let mut m = Mask {
            kind: Kind::Linear,
            ..Default::default()
        };
        let asp = vec2(2., 1.);
        Drag::New(vec2(0.49, 0.5)).update(&mut m, vec2(0.51, 0.5), asp);
        let image = Rect::from_min_size(pos2(0., 0.), vec2(600., 300.));
        let pins = handles(&m, &Projection::new(Recipe::default(), [600, 300]), image).unwrap();
        for (i, p) in grips(&m, pins).into_iter().enumerate() {
            assert_eq!(hit(&m, pins, p, true), Some(i));
        }
        let before = m;
        Drag::begin(&m, Some(pins), pos2(5., 5.), Vec2::ZERO, false).update(&mut m, asp, asp);
        assert_eq!(m, before);
        let center = Vec2::splat(0.5);
        Drag::Rotate {
            center,
            arm: vec2(0.01, 0.),
            pointer: vec2(0., 1.),
        }
        .update(&mut m, center + vec2(-1., 0.), asp);
        assert!((m.anchor(1) - vec2(0.5, 0.52)).length() < 0.00002);
        assert!((m.anchor(0) - vec2(0.5, 0.48)).length() < 0.00002);
    }
    #[test]
    fn thin_radial_grips_preserve_press_offset_and_original_geometry() {
        let image = Rect::from_min_size(pos2(0., 0.), vec2(600., 300.));
        let projection = Projection::new(Recipe::default(), [600, 300]);
        let asp = projection.aspect();
        for radius in [0.01, 0.2] {
            let mut m = Mask {
                kind: Kind::Radial,
                axis: 5,
                feather: 100,
                ..Default::default()
            };
            Drag::New(vec2(0.5, 0.5)).update(&mut m, vec2(0.5 + radius, 0.5), asp);
            let pins = handles(&m, &projection, image).unwrap();
            let controls = grips(&m, pins);
            let before = m;
            for (i, grip) in controls.into_iter().enumerate() {
                assert_eq!(hit(&m, pins, grip, false), Some(i));
                let press = grip + vec2(4., 7.);
                assert_eq!(hit(&m, pins, press, true), Some(i));
                let origin = projection.map(press.to_vec2() / image.size());
                let drag = Drag::begin(&m, Some(pins), press, origin, true);
                drag.update(&mut m, origin, asp);
                assert_eq!(m, before);
            }
            let press = controls[2] + vec2(4., 7.);
            let origin = projection.map(press.to_vec2() / image.size());
            let drag = Drag::begin(&m, Some(pins), press, origin, true);
            drag.update(&mut m, origin + vec2(0., radius), asp);
            assert_eq!(m.axis, 55);
            assert_eq!(m.points, before.points);
            drag.update(&mut m, origin, asp);
            assert_eq!(m, before);
        }
    }
    #[test]
    fn radial_feather_pin_drives_slider_including_full_feather() {
        let mut m = Mask {
            kind: Kind::Radial,
            feather: 100,
            ..Default::default()
        };
        let asp = Vec2::splat(1.);
        Drag::New(vec2(0.5, 0.5)).update(&mut m, vec2(0.9, 0.5), asp);
        let image = Rect::from_min_size(pos2(0., 0.), vec2(500., 500.));
        let projection = Projection::new(Recipe::default(), [500, 500]);
        let pins = handles(&m, &projection, image).unwrap();
        let grip = grips(&m, pins)[3];
        let start = grip.to_vec2() / 500.;
        Drag::begin(&m, Some(pins), grip, start, true).update(&mut m, start - vec2(0.2, 0.), asp);
        assert_eq!(m.feather, 50);
        let h = handles(&m, &projection, image).unwrap()[3];
        assert!(h.distance(pos2(150., 250.)) < 0.1);
    }
    #[test]
    fn eye_taps_require_an_explicit_refit_and_preserve_adjustments() {
        let ctx = egui::Context::default();
        let mut r = Recipe::default();
        r.advanced.masks[0].kind = Kind::Eye;
        r.advanced.masks[0].portrait.upper = 23;
        let source = Linear::new(400, 400);
        let mut c = Controls {
            drawing: true,
            section: 4,
            overlay: 2,
            mask_id: 1,
            ..Default::default()
        };
        let image = Rect::from_min_size(pos2(150., 100.), vec2(400., 400.));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frame = |events: Vec<egui::Event>, r: &mut Recipe, c: &mut Controls| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(700., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, response) = ui.allocate_exact_size(
                            ui.available_size(),
                            egui::Sense::click_and_drag(),
                        );
                        canvas(ui, &response, image, r, c, [400, 400], Some(&source));
                    });
                },
            );
        };

        let tap = |p, r: &mut Recipe, c: &mut Controls| {
            frame(vec![egui::Event::PointerMoved(p)], r, c);
            frame(vec![button(p, true)], r, c);
            frame(
                vec![
                    egui::Event::PointerMoved(p + vec2(1., 0.)),
                    button(p + vec2(1., 0.), false),
                ],
                r,
                c,
            );
        };
        let centre = pos2(350., 300.);
        tap(centre, &mut r, &mut c);
        let before = r.advanced.masks[0];
        assert_eq!(before.count, 2);
        let pins = handles(
            &before,
            &Projection::new(Recipe::default(), [400, 400]),
            image,
        )
        .unwrap();
        for (i, p) in grips(&before, pins).into_iter().take(3).enumerate() {
            assert_eq!(hit(&before, pins, p, true), Some(i));
            tap(p, &mut r, &mut c);
            assert_eq!(r.advanced.masks[0], before);
        }
        let other = pos2(440., 330.);
        tap(other, &mut r, &mut c);
        assert_eq!(r.advanced.masks[0], before);
        c.refit_eye = Some(c.mask_id);
        tap(other, &mut r, &mut c);
        let after = r.advanced.masks[0];
        assert_ne!(before.points[0], after.points[0]);
        assert_eq!(after.portrait.upper, 23);
        assert!(c.refit_eye.is_none());
        tap(centre, &mut r, &mut c);
        assert_eq!(r.advanced.masks[0], after);
        c.refit_eye = Some(c.mask_id);
        c.stop();
        assert!(c.refit_eye.is_none());
    }
    fn simulate(kind: Kind, quick: bool, cancel: bool) -> Mask {
        let ctx = egui::Context::default();
        let mut r = Recipe::default();
        r.advanced.masks[0].kind = kind;
        let source = Linear::new(400, 400);
        let mut c = Controls {
            drawing: true,
            section: 4,
            overlay: 2,
            mask_id: 1,
            ..Default::default()
        };
        let image = Rect::from_min_size(pos2(150., 100.), vec2(400., 400.));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frame = |events: Vec<egui::Event>, r: &mut Recipe, c: &mut Controls| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(700., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, response) = ui.allocate_exact_size(
                            ui.available_size(),
                            egui::Sense::click_and_drag(),
                        );
                        canvas(ui, &response, image, r, c, [400, 400], Some(&source));
                    });
                },
            );
        };

        let a = pos2(230., 180.);
        let mid = pos2(350., 300.);
        let end = pos2(470., 420.);
        frame(vec![egui::Event::PointerMoved(a)], &mut r, &mut c);
        if quick {
            frame(
                vec![
                    button(a, true),
                    egui::Event::PointerMoved(end),
                    button(end, false),
                ],
                &mut r,
                &mut c,
            );
        } else {
            frame(vec![button(a, true)], &mut r, &mut c);
            frame(vec![egui::Event::PointerMoved(mid)], &mut r, &mut c);
            if cancel {
                c.cancel_drag();
            }
            frame(
                vec![
                    egui::Event::PointerMoved(end),
                    button(end, false),
                    egui::Event::PointerMoved(mid),
                ],
                &mut r,
                &mut c,
            );
        }
        assert!(c.mask_press.is_none() && !c.painting && c.gradient.is_none());
        r.advanced.masks[0]
    }
    #[test]
    fn canvas_records_release_and_preserves_initial_anchor() {
        for kind in [
            Kind::Foreground,
            Kind::Lasso,
            Kind::Brush,
            Kind::Eye,
            Kind::Radial,
        ] {
            for quick in [false, true] {
                let m = simulate(kind, quick, false);
                assert!(m.count >= 2, "{kind:?} quick={quick}");
                assert!(
                    (m.anchor(0) - Vec2::splat(0.2)).length() < 0.0001,
                    "{kind:?} quick={quick}"
                );
                let last = point(m.points[m.count as usize - 1]);
                assert!(
                    (last - Vec2::splat(0.8)).length() < 0.0001,
                    "{kind:?} quick={quick} last={last:?}"
                );
            }
        }
        let m = simulate(Kind::Brush, false, true);
        let last = point(m.points[m.count as usize - 1]);
        assert!((last - Vec2::splat(0.5)).length() < 0.0001);
    }
    #[test]
    fn canvas_captures_margin_release_and_escape_restores() {
        let ctx = egui::Context::default();
        let mut r = Recipe::default();
        r.advanced.masks[0].kind = Kind::Linear;
        let mut c = Controls {
            drawing: true,
            section: 4,
            overlay: 2,
            mask_id: 1,
            ..Default::default()
        };
        let image = Rect::from_min_size(pos2(150., 100.), vec2(400., 400.));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frame = |events: Vec<egui::Event>, r: &mut Recipe, c: &mut Controls| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(700., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, response) = ui.allocate_exact_size(
                            ui.available_size(),
                            egui::Sense::click_and_drag(),
                        );
                        canvas(ui, &response, image, r, c, [400, 400], None);
                    });
                },
            );
        };
        let a = pos2(70., 300.);
        let b = pos2(350., 300.);
        let end = pos2(590., 300.);
        frame(vec![egui::Event::PointerMoved(a)], &mut r, &mut c);
        frame(vec![button(a, true)], &mut r, &mut c);
        frame(vec![egui::Event::PointerMoved(b)], &mut r, &mut c);
        frame(
            vec![egui::Event::PointerMoved(end), button(end, false)],
            &mut r,
            &mut c,
        );
        assert!((r.advanced.masks[0].anchor(0).x + 0.2).abs() < 0.0001);
        assert!((r.advanced.masks[0].anchor(1).x - 1.1).abs() < 0.0001);
        let before = r.clone();
        frame(vec![button(end, true)], &mut r, &mut c);
        frame(vec![egui::Event::PointerMoved(b)], &mut r, &mut c);
        assert!(r != before);
        assert!(c.rollback_gradient(&mut r));
        assert!(r == before);
    }
}
