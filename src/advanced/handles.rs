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
#[derive(Clone, Copy)]
pub(super) enum Drag {
    New(Vec2),
    Start,
    End,
    Shift { origin: Vec2, a: Vec2, b: Vec2 },
    Axis,
}
fn anchors(m: &Mask, asp: Vec2) -> [Vec2; 3] {
    let [a, b] = [point(m.points[0]), point(m.points[1])];
    let d = (b - a) * asp;
    let third = if matches!(m.kind, Kind::Radial | Kind::Eye | Kind::Portrait) {
        a + vec2(-d.y, d.x) * (m.axis as f32 * 0.01) / asp
    } else {
        (a + b) * 0.5
    };
    [a, b, third]
}
pub(super) fn handles(m: &Mask, projection: &Projection, image: Rect) -> Option<[egui::Pos2; 3]> {
    if m.count != 2
        || !matches!(
            m.kind,
            Kind::Linear | Kind::Radial | Kind::Eye | Kind::Portrait
        )
    {
        return None;
    }
    let to_screen = |p| projection.unmap(p).map(|uv| image.min + uv * image.size());
    let [a, b, c] = anchors(m, projection.aspect()).map(to_screen);
    Some([a?, b?, c?])
}
pub(super) fn paint(painter: &egui::Painter, m: &Mask, [a, b, c]: [egui::Pos2; 3]) {
    for (width, col) in [(3., C::from_black_alpha(180)), (1., C::WHITE)] {
        painter.line_segment([a, b], (width, col));
        if matches!(m.kind, Kind::Radial | Kind::Eye | Kind::Portrait) {
            painter.line_segment([a, c], (width, col));
        }
    }
    for p in [a, b, c] {
        painter.circle(
            p,
            5.,
            if p == c { C::LIGHT_BLUE } else { C::WHITE },
            (1.5, C::BLACK),
        );
    }
}
impl Drag {
    pub(super) fn begin(
        m: &Mask,
        handles: Option<[egui::Pos2; 3]>,
        mouse: egui::Pos2,
        origin: Vec2,
    ) -> Self {
        let Some(points) = handles else {
            return Self::New(origin);
        };
        let closest = points
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance(mouse)))
            .filter(|(_, r)| *r <= 10.)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match (closest.map(|p| p.0), m.kind) {
            (Some(0), Kind::Linear) => Self::Start,
            (Some(1), _) => Self::End,
            (Some(2), Kind::Radial | Kind::Eye | Kind::Portrait) => Self::Axis,
            (Some(_), _) => Self::Shift {
                origin,
                a: point(m.points[0]),
                b: point(m.points[1]),
            },
            _ => Self::New(origin),
        }
    }
    pub(super) fn update(self, m: &mut Mask, end: Vec2, asp: Vec2) {
        match self {
            Self::New(start) => {
                m.points[0] = pack(start);
                m.points[1] = pack(end);
                m.count = 2;
            }
            Self::Start => m.points[0] = pack(end),
            Self::End => m.points[1] = pack(end),
            Self::Shift { origin, a, b } => {
                let delta = (end - origin).clamp(-a.min(b), Vec2::splat(1.) - a.max(b));
                m.points[0] = pack(a + delta);
                m.points[1] = pack(b + delta);
            }
            Self::Axis => {
                let a = point(m.points[0]);
                let d = (point(m.points[1]) - a) * asp;
                let v = (end - a) * asp;
                m.axis = (100. * (v.x * d.y - v.y * d.x).abs() / d.length_sq().max(1e-10))
                    .round()
                    .clamp(5., 200.) as u8;
            }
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
        assert!(((point(m.points[1]) - point(m.points[0])).length() - 0.2).abs() < 0.0001);
        Drag::Axis.update(&mut m, vec2(0.8, 0.55), asp);
        assert_eq!(m.axis, 50);
    }
}
