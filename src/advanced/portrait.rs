//! Explicit local anchors only. Never scan the library for people.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Params {
    pub upper: u8,
    pub lower: u8,
    pub red: u8,
    pub include_glints: bool,
    pub exclude_eyes: bool,
    pub exclude_mouth: bool,
}
impl Params {
    pub fn empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.upper <= 100 && self.lower <= 100 && self.red <= 100
    }
}
pub(super) fn coverage(m: &Mask, d: Vec2, r: Vec2, c: [f32; 3], soft: f32) -> f32 {
    if d.length_sq() < 1e-10 || m.count < 2 {
        return 0.;
    }
    let q = vec2(r.dot(d), r.y * d.x - r.x * d.y) / d.length_sq();
    let q = vec2(q.x, q.y * 100. / m.axis as f32);
    let mut w = smooth((1. - q.length()) / soft.max(0.001));
    if m.kind == Kind::Eye {
        let upper = m.portrait.upper as f32 / 100. - 1.;
        let lower = 1. - m.portrait.lower as f32 / 100.;
        w *= smooth((q.y - upper) * 10.) * smooth((lower - q.y) * 10.);
        if !m.portrait.include_glints {
            w *= 1. - smooth((luma(c) - 0.76) / 0.19);
        }
    } else {
        w *= brush::affinity(m.edge[0], c, m.range);
        let inside = |x: f32, y: f32, rx: f32, ry: f32| {
            smooth((1. - ((q - vec2(x, y)) / vec2(rx, ry)).length()) * 5.)
        };
        if m.portrait.exclude_eyes {
            w *= 1. - inside(q.x.signum() * 0.43, -0.18, 0.27, 0.16);
        }
        if m.portrait.exclude_mouth {
            w *= 1. - inside(0., 0.43, 0.41, 0.15);
        }
    }
    w
}
pub(super) fn panel(ui: &mut Ui, m: &mut Mask, s: &mut Controls) {
    ui.toggle_value(&mut s.drawing, "Edit on photo");
    if m.kind == Kind::Eye {
        if !s.drawing || m.count < 2 {
            s.refit_eye = None;
        }
        if m.count == 2 {
            let armed = s.refit_eye == Some(s.mask_id);
            if ui
                .selectable_label(armed, if armed { "Cancel refit" } else { "Refit iris" })
                .clicked()
            {
                s.refit_eye = (!armed).then_some(s.mask_id);
                s.fit_note.clear();
                s.drawing = true;
            }
        }
        if m.count < 2 || s.refit_eye == Some(s.mask_id) {
            ui.small(
                "Click inside the iris to fit it, or drag from its centre for a manual ellipse.",
            );
        } else {
            ui.small(
                "Drag a pin to refine this iris. Choose Add then Eye Assist for the other eye.",
            );
        }
        ui.checkbox(&mut m.portrait.include_glints, "Include catchlights");
        slider(ui, "Upper lid", &mut m.portrait.upper, 0..=100, 0);
        slider(ui, "Lower lid", &mut m.portrait.lower, 0..=100, 0);
        if m.operation == 0 {
            slider(ui, "Red-eye", &mut m.portrait.red, 0..=100, 0);
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ["Eye anchors", "Oval", "Sample", "Find pair"]
                .iter()
                .enumerate()
            {
                if ui.selectable_value(&mut s.face_mode, i, *name).clicked() {
                    s.drawing = true;
                }
            }
        });
        ui.small(match s.face_mode {
            0 => "Drag from left eye to right eye.",
            1 => "Drag from face centre to the side. Adjust the pins.",
            2 => "Click a representative patch. Use Subtract for glasses or hair.",
            _ => "Drag a tight box around both eyes. Confirm the suggested oval before adjusting.",
        });
        if ui.button("Clear sample").clicked() {
            m.edge[0] = 0;
        }
        slider(ui, "Color tolerance", &mut m.range, 1..=100, 25);
        ui.checkbox(&mut m.portrait.exclude_eyes, "Exclude eyes");
        ui.checkbox(&mut m.portrait.exclude_mouth, "Exclude lips");
    }
    slider(ui, "Axis ratio %", &mut m.axis, 5..=200, 100);
    ui.checkbox(&mut s.loupe, "Contact loupe");
    if !s.fit_note.is_empty() {
        ui.small(&s.fit_note);
    }
}
fn dimensions(src: &Linear) -> Vec2 {
    vec2(src.width() as f32, src.height() as f32)
}
// Score outward radial contrast and reject weak or one-sided boundaries.
fn iris(src: &Linear, seed: Vec2, max: f32) -> Option<(Vec2, f32, u8)> {
    let dim = dimensions(src);
    let max = max.clamp(4., 160.);
    let stride = (max / 10.).max(1.);
    let mut best = None;
    let mut score = 0.07;
    let l = |q: Vec2| luma(source_color(src, q / dim));
    let rays: [Vec2; 12] =
        std::array::from_fn(|i| Vec2::angled(std::f32::consts::TAU * i as f32 / 12.));
    for y in -4..=4 {
        for x in -4..=4 {
            let p = seed * dim + vec2(x as f32, y as f32) * stride;
            for n in 3..=10 {
                let radius = max * n as f32 / 10.;
                if radius < 1.5 {
                    continue;
                }
                for axis in [70u8, 85, 100] {
                    let mut value = 0.;
                    let mut edges = 0;
                    for v in rays {
                        let offset = v * vec2(1., axis as f32 / 100.) * radius;
                        let d = l(p + offset * 1.25) - l(p + offset * 0.68);
                        value += d.clamp(-0.2, 0.55);
                        if d > 0.065 {
                            edges += 1;
                        }
                    }
                    let quality = value / 12. - 0.006 * ((x * x + y * y) as f32).sqrt();
                    if edges >= 7 && quality > score {
                        score = quality;
                        best = Some((p / dim, radius, axis));
                    }
                }
            }
        }
    }
    best
}
fn pair(src: &Linear, a: Vec2, b: Vec2) -> Option<(Vec2, Vec2)> {
    let lo = a.min(b);
    let span = a.max(b) - lo;
    let dim = dimensions(src);
    let pixels = span * dim;
    if pixels.x < 20. || pixels.y < 6. || pixels.y > pixels.x * 0.8 {
        return None;
    }
    let mut eyes = [Vec2::ZERO; 2];
    let mut radii = [0.; 2];
    for i in 0..2 {
        let mut best = (0., Vec2::ZERO);
        for y in 2..11 {
            for x in 3..18 {
                let p = lo + span * vec2((x + i * 20) as f32 / 40., y as f32 / 12.);
                let d = vec2(span.x * 0.07, 0.);
                let l = |p| luma(source_color(src, p));
                let v = l(p - d).min(l(p + d)) - l(p);
                if v > best.0 {
                    best = (v, p);
                }
            }
        }
        if best.0 < 0.08 {
            return None;
        }
        let (eye, r, _) = iris(src, best.1, (pixels.x * 0.12).min(pixels.y * 0.5))?;
        eyes[i] = eye;
        radii[i] = r;
    }
    let delta = (eyes[1] - eyes[0]) * dim;
    (delta.x > pixels.x * 0.25
        && delta.y.abs() < delta.x * 0.23
        && (0.55..1.82).contains(&(radii[0] / radii[1])))
    .then_some((eyes[0], eyes[1]))
}
fn oval(m: &mut Mask, a: Vec2, b: Vec2, dim: Vec2) {
    let d = (b - a) * dim;
    let center = (a + b) * 0.5 + vec2(-d.y, d.x) * 0.27 / dim;
    m.points[0] = pack(center);
    m.points[1] = pack(center + d * 1.16 / dim);
    m.axis = 132;
    m.count = 2;
}
pub(super) fn handle(
    m: &mut Mask,
    s: &mut Controls,
    src: &Linear,
    start: Vec2,
    end: Vec2,
    click: bool,
    release: bool,
) -> bool {
    let dim = dimensions(src);
    if m.kind == Kind::Eye && click {
        // A tap on an established pin (including a small hand tremor) must
        // never run the detector or overwrite a carefully adjusted ellipse.
        if m.count == 2 && s.refit_eye != Some(s.mask_id) {
            return true;
        }
        s.refit_eye = None;
        let max = (dim.min_elem() * 0.018).clamp(5., 100.);
        let fit = iris(src, end, max);
        s.fit_note = if fit.is_some() {
            "Check the fitted iris."
        } else {
            "Weak edge. Adjust the manual ellipse."
        }
        .into();
        let (p, r, axis) = fit.unwrap_or((end, max * 0.5, 85));
        m.points[0] = pack(p);
        m.points[1] = pack(p + vec2(r, 0.) / dim);
        m.axis = axis;
        m.count = 2;
        return true;
    }
    if m.kind != Kind::Portrait || s.face_mode == 1 {
        return false;
    }
    match s.face_mode {
        2 => {
            if click {
                m.edge[0] = brush::encode(source_color(src, end));
            }
        }
        3 => {
            if release {
                if let Some((a, b)) = pair(src, start, end) {
                    oval(m, a, b, dim);
                    s.fit_note = "Check the suggested oval.".into();
                    s.face_mode = 1;
                } else {
                    s.fit_note = "No reliable pair. Try Eye anchors.".into();
                }
            }
        }
        _ => {
            if ((end - start) * dim).length() > 3. {
                oval(m, start, end, dim);
            }
        }
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_blank_and_protects_glints() {
        let src = Linear::new(72, 40);
        assert!(iris(&src, Vec2::splat(0.5), 12.).is_none());
        assert!(pair(&src, Vec2::ZERO, Vec2::splat(1.)).is_none());
        let m = Mask {
            kind: Kind::Eye,
            count: 2,
            ..Default::default()
        };
        assert_eq!(coverage(&m, Vec2::X, Vec2::ZERO, [1.; 3], 0.2), 0.);
        assert_eq!(coverage(&m, Vec2::X, Vec2::ZERO, [0.1; 3], 0.2), 1.);
    }
    #[test]
    fn synthetic_irises() {
        for level in [1800, 6800, 15000] {
            let src = Linear::from_fn(160, 80, |x, y| {
                image::Rgb(
                    [if (vec2(x as f32, y as f32) - vec2(80., 40.)).length() < 10. {
                        level
                    } else {
                        50000
                    }; 3],
                )
            });
            let (p, r, _) = iris(&src, vec2(0.51, 0.5), 14.).unwrap();
            assert!((p - Vec2::splat(0.5)).length() < 0.04 && (7.0..14.5).contains(&r));
        }
    }
    #[test]
    fn nasa_sample_when_available() {
        let Ok(img) = image::open("target/astronaut.png") else {
            return;
        };
        let src = img.into_rgb16();
        let dims = dimensions(&src);
        for (x, y) in [(203., 101.), (247., 103.)] {
            let p = vec2(x, y) / dims;
            let fit = iris(&src, p, 9.);
            eprintln!("NASA iris {fit:?}");
            if let Some((q, _, _)) = fit {
                assert!(((q - p) * dims).length() < 6.);
            }
        }
        eprintln!(
            "NASA pair {:?}",
            pair(&src, vec2(186., 92.) / dims, vec2(267., 112.) / dims)
        );
    }
}
