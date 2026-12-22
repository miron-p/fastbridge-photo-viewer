//! Prepared sensor-space brush strokes, scoped to one render or canvas refresh.
use super::*;

struct Segment {
    start: Vec2,
    delta: Vec2,
    length_sq: f32,
}
struct Stroke {
    min: Vec2,
    max: Vec2,
    start: Vec2,
    end: usize,
    size: i8,
    variable: Option<usize>,
}
pub(super) struct Brush {
    strokes: Vec<Stroke>,
    segments: Vec<Segment>,
}
impl Brush {
    pub(super) fn new(m: &Mask, aspect: Vec2) -> Self {
        let mut strokes = Vec::with_capacity(m.strokes());
        let mut segments = Vec::with_capacity(m.count as usize);
        let mut i = 0;
        while i < m.count as usize {
            let size = if m.starts[i] == 0 {
                m.radius as i8
            } else {
                m.starts[i]
            };
            let mut max_radius = size.unsigned_abs();
            let first = i;
            let mut variable = None;
            let start = point(m.points[i]) * aspect;
            let (mut min, mut max, mut last) = (start, start, start);
            i += 1;
            while i < m.count as usize && !brush::begins(m.starts[i]) {
                if m.starts[i] > 50 {
                    variable = Some(first + 1);
                    max_radius = max_radius.max(brush::radius(m.starts[i], 0));
                }
                let next = point(m.points[i]) * aspect;
                let delta = next - last;
                segments.push(Segment {
                    start: last,
                    delta,
                    length_sq: delta.length_sq().max(1e-12),
                });
                min = min.min(next);
                max = max.max(next);
                last = next;
                i += 1;
            }
            // Include roundoff at projected segment endpoints, even for panoramas.
            let pad = Vec2::splat(max_radius as f32 * 0.01) + aspect * (8. * f32::EPSILON);
            strokes.push(Stroke {
                min: min - pad,
                max: max + pad,
                start,
                end: segments.len(),
                size,
                variable,
            });
        }
        Self { strokes, segments }
    }
    pub(super) fn weight(&self, m: &Mask, p: Vec2, c: [f32; 3]) -> f32 {
        let mut w = 0_f32;
        let mut begin = 0;
        for (i, s) in self.strokes.iter().enumerate() {
            let range = begin..s.end;
            begin = s.end;
            if p.x < s.min.x || p.x > s.max.x || p.y < s.min.y || p.y > s.max.y {
                continue;
            }
            let mut dist = (p - s.start).length_sq();
            if let Some(first) = s.variable {
                let base = s.size.unsigned_abs();
                let mut prev = base;
                for (j, line) in self.segments[range].iter().enumerate() {
                    let r = p - line.start;
                    let next = brush::radius(m.starts[first + j], base);
                    if prev == base && next == base {
                        let t = (r.dot(line.delta) / line.length_sq).clamp(0., 1.);
                        dist = dist.min((r - line.delta * t).length_sq());
                    } else {
                        dist = dist.min(
                            brush::tapered(r, line.delta, prev as f32, next as f32)
                                * (base as f32).powi(2),
                        );
                    }
                    prev = next;
                }
            } else {
                for line in &self.segments[range] {
                    let r = p - line.start;
                    let t = (r.dot(line.delta) / line.length_sq).clamp(0., 1.);
                    dist = dist.min((r - line.delta * t).length_sq());
                }
            }
            w = m.apply_stroke(w, i, s.size, dist, m.feather as f32 * 0.01, c);
        }
        if m.invert { 1. - w } else { w }
    }
}

#[test]
fn prepared_strokes_match_scalar_coverage() {
    let mut m = Mask {
        kind: Kind::Brush,
        feather: 43,
        radius: 12,
        ..Default::default()
    };
    for k in 0..15 {
        let start = pack(vec2(0.1 + k as f32 * 0.05, 0.5));
        assert!(m.begin(start, k % 3 == 2));
        if k % 2 == 1 {
            m.stroke_v1[k] = [72, 56];
        }
        if k % 4 == 0 {
            m.edge[k] = brush::encode([0.3, 0.5, 0.7]);
        }
        if k > 0 {
            m.append_point(pack(vec2(0.2, 0.12 + 0.021 * k as f32)), 0);
            m.append_point(pack(vec2(0.7, 0.91 - 0.03 * k as f32)), 0);
        }
        m.radius = (k + 1) as u8;
    }
    m.starts[0] = 0;
    m.points[2] = m.points[1];
    for aspect in [vec2(1., 1.), vec2(1., 1.5), vec2(8., 1.)] {
        let b = Brush::new(&m, aspect);
        for y in 0..107 {
            m.invert = y % 2 == 0;
            for x in 0..151 {
                let p = vec2(x as f32 / 149., y as f32 / 105.);
                let c = [p.x, 0.5, p.y];
                assert_eq!(
                    b.weight(&m, p * aspect, c).to_bits(),
                    m.weight(p, aspect, c).to_bits()
                );
            }
        }
    }
}

#[test]
fn pressure_ramp_preserves_width_at_capacity_and_after_round_trip() {
    let mut a = Advanced::default();
    let m = &mut a.masks[0];
    m.kind = Kind::Brush;
    m.radius = 2;
    m.feather = 0;
    let at = |x| pack(vec2(x, 0.5));
    assert!(m.begin(at(0.1), false));
    for i in 1..=240i32 {
        let width = 2 + (120 - (120 - i).abs()) / 10;
        m.append_point(at(0.1 + 0.8 * i as f32 / 240.), 50 + width as i8);
    }
    assert_eq!(m.strokes(), 1);
    let sample = |m: &Mask, x, y| m.weight(vec2(x, y), Vec2::splat(1.), [0.; 3]);
    assert!(sample(m, 0.5, 0.625) > 0.99);
    assert_eq!(sample(m, 0.11, 0.56), 0.);
    assert_eq!(sample(m, 0.89, 0.56), 0.);
    assert!(m.begin(at(0.25), true));
    m.append_point(at(0.75), 60);
    assert!(sample(m, 0.25, 0.54) > 0.99);
    assert_eq!(sample(m, 0.7, 0.54), 0.);
    assert_eq!(m.strokes(), 2);
    assert!(valid(&a));
    let mut read: Advanced = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(a, read);
    let m = &mut read.masks[0];
    for aspect in [vec2(1., 1.), vec2(1., 1.5), vec2(2., 1.)] {
        let prepared = Brush::new(m, aspect);
        for x in 0..101 {
            for y in 30..70 {
                let p = vec2(x as f32, y as f32) / 100.;
                assert_eq!(
                    prepared.weight(m, p * aspect, [0.; 3]),
                    m.weight(p, aspect, [0.; 3])
                );
            }
        }
    }
    m.undo_stroke();
    assert_eq!(m.strokes(), 1);
    assert!(sample(m, 0.7, 0.54) > 0.99);
    m.undo_stroke();
    assert_eq!(m.count, 0);
    assert!(m.starts.iter().all(|&v| v == 0));
    for (i, v) in [(0, 51), (1, -51), (1, 101), (2, 55)] {
        let mut bad = Advanced::default();
        bad.masks[0].kind = Kind::Brush;
        bad.masks[0].count = 2;
        bad.masks[0].starts[i] = v;
        assert!(!valid(&bad));
    }
}
