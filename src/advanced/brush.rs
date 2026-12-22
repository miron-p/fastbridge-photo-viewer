use super::*;
pub(super) const CAPACITY: usize = 15;
pub(super) const VERTICES: usize = 64;
pub(super) fn write_array<S: serde::Serializer, T: Serialize>(
    v: &[T; VERTICES],
    s: S,
) -> Result<S::Ok, S::Error> {
    v.as_slice().serialize(s)
}
pub(super) fn read_starts<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<[i8; VERTICES], D::Error> {
    let values = Vec::<i8>::deserialize(d)?;
    if !matches!(values.len(), 32 | VERTICES) {
        return Err(serde::de::Error::custom("invalid stroke markers"));
    }
    let mut out = [0; VERTICES];
    out[..values.len()].copy_from_slice(&values);
    Ok(out)
}

// RGB555, with the high bit distinguishing a black sample from an unrestricted stroke.
pub(super) fn encode(c: [f32; 3]) -> u16 {
    c.into_iter()
        .fold(1, |a, v| (a << 5) | (v.clamp(0., 1.) * 31.).round() as u16)
}
pub(super) fn affinity(sample: u16, c: [f32; 3], range: u8) -> f32 {
    if sample == 0 {
        return 1.;
    }
    let [r, g, b] = [10, 5, 0].map(|s| ((sample >> s) & 31u16) as f32 / 31.);
    let d = (r - c[0]).powi(2) + (g - c[1]).powi(2) + (b - c[2]).powi(2);
    let cutoff = 0.035 + range as f32 * 0.012;
    smooth(1.25 - d / (cutoff * cutoff))
}

// Signed radii 1..=50 begin a stroke (negative erases). Zero continues
// at the initial size. 51..=100 continue at radius marker - 50, keeping
// pressure data inside the existing fixed vertex and history budgets.
pub(super) fn begins(marker: i8) -> bool {
    marker != 0 && marker <= 50
}

pub(super) fn radius(marker: i8, base: u8) -> u8 {
    match marker {
        0 => base,
        51.. => marker as u8 - 50,
        _ => marker.unsigned_abs(),
    }
}

pub(super) fn force(
    event: &egui::Event,
    phase: egui::TouchPhase,
    pos: egui::Pos2,
    tip: u8,
) -> Option<u8> {
    if let egui::Event::Touch {
        phase: seen,
        pos: at,
        force: Some(f),
        ..
    } = event
        && *seen == phase
        && *at == pos
        && f.is_finite()
        && *f > 0.
    {
        Some((tip as f32 * f.clamp(0.1, 1.)).round().max(1.) as u8)
    } else {
        None
    }
}

// Minimise squared distance divided by squared linearly interpolated
// radius. Both endpoints matter when the brush grows faster than it moves.
pub(super) fn tapered(r: Vec2, delta: Vec2, a: f32, b: f32) -> f32 {
    let c = r.length_sq();
    let d = r.dot(delta);
    let slope = b - a;
    let denom = a * delta.length_sq() + slope * d;
    let ends = (c / (a * a)).min((r - delta).length_sq() / (b * b));
    if denom <= 0. {
        return ends;
    }
    let t = (a * d + slope * c) / denom;
    if t <= 0. || t >= 1. {
        return ends;
    }
    let radius = a + t * slope;
    ends.min((r - delta * t).length_sq() / (radius * radius))
}

// A zero at the first point reads pre-0.8.4 single strokes.
pub(super) fn read_points<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<[[u16; 2]; VERTICES], D::Error> {
    let p = Vec::<[u16; 2]>::deserialize(d)?;
    if !matches!(p.len(), 14 | 32 | VERTICES) {
        return Err(serde::de::Error::custom("invalid mask point count"));
    }
    let mut out = [[0; 2]; VERTICES];
    out[..p.len()].copy_from_slice(&p);
    Ok(out)
}
pub(super) fn unstyled(v: &[[u8; 2]; CAPACITY]) -> bool {
    *v == [[0; 2]; CAPACITY]
}
// Squared deviation in packed sensor coordinates. Clamping the projection
// to the segment preserves a reversal even when the two endpoints coincide.
fn deviation(a: [u16; 2], b: [u16; 2], c: [u16; 2]) -> f32 {
    let v = |p: [u16; 2]| vec2(p[0] as f32, p[1] as f32);
    let whole = v(c) - v(a);
    let tip = v(b) - v(a);
    let t = (tip.dot(whole) / whole.length_sq().max(1.)).clamp(0., 1.);
    (tip - t * whole).length_sq()
}

impl Mask {
    pub(super) fn brush_weight(&self, p: Vec2, aspect: Vec2, soft: f32, c: [f32; 3]) -> f32 {
        let mut w = 0_f32;
        let mut i = 0;
        let mut stroke = 0;
        while i < self.count as usize {
            let size = if self.starts[i] == 0 {
                self.radius as i8
            } else {
                self.starts[i]
            };
            let base = size.unsigned_abs();
            let mut prev = base;
            let mut start = point(self.points[i]) * aspect;
            let mut dist = (p - start).length_sq();
            i += 1;
            while i < self.count as usize && !begins(self.starts[i]) {
                let end = point(self.points[i]) * aspect;
                let delta = end - start;
                let r = p - start;
                let next = radius(self.starts[i], base);
                if prev == base && next == base {
                    let t = (r.dot(delta) / delta.length_sq().max(1e-12)).clamp(0., 1.);
                    dist = dist.min((r - delta * t).length_sq());
                } else {
                    dist = dist
                        .min(tapered(r, delta, prev as f32, next as f32) * (base as f32).powi(2));
                }
                prev = next;
                start = end;
                i += 1;
            }
            w = self.apply_stroke(w, stroke, size, dist, soft, c);
            stroke += 1;
        }
        w
    }
    pub(super) fn apply_stroke(
        &self,
        mut w: f32,
        stroke: usize,
        size: i8,
        dist: f32,
        soft: f32,
        c: [f32; 3],
    ) -> f32 {
        let radius = size.unsigned_abs() as f32 * 0.01;
        if dist < radius * radius {
            let [feather, flow] = self.stroke_v1[stroke];
            let (soft, opacity) = if feather == 0 {
                (soft, 1.)
            } else {
                ((feather - 1) as f32 * 0.01, flow as f32 * 0.01)
            };
            let amount = opacity
                * smooth((1. - dist.sqrt() / radius) / soft.max(0.001))
                * affinity(self.edge[stroke], c, self.range);
            w = if size < 0 {
                w * (1. - amount)
            } else {
                w.max(amount)
            };
        }
        w
    }
    pub(super) fn strokes(&self) -> usize {
        (0..self.count as usize)
            .filter(|&i| i == 0 || begins(self.starts[i]))
            .count()
    }
    pub(super) fn undo_stroke(&mut self) {
        let n = self.count as usize;
        let i = self.starts[..n]
            .iter()
            .rposition(|&v| begins(v))
            .unwrap_or(0);
        self.points[i..].fill([0; 2]);
        self.starts[i..].fill(0);
        self.count = i as u8;
        let remaining = self.strokes();
        self.edge[remaining..].fill(0);
        self.stroke_v1[remaining..].fill([0; 2]);
    }
    pub(super) fn begin(&mut self, p: [u16; 2], erase: bool) -> bool {
        if self.strokes() >= CAPACITY {
            return false;
        }
        if self.count > 0 && self.starts[0] == 0 {
            self.starts[0] = self.radius as i8;
        }
        self.append_point(
            p,
            if erase {
                -(self.radius as i8)
            } else {
                self.radius as i8
            },
        );
        true
    }
    pub(super) fn append_point(&mut self, p: [u16; 2], size: i8) {
        let mut n = self.count as usize;
        let size = if size == 0 && n > 0 && self.starts[n - 1] > 50 {
            self.starts[n - 1]
        } else {
            size
        };
        if !begins(size) && n > 0 {
            if p == self.points[n - 1] {
                if size > 50 && !begins(self.starts[n - 1]) {
                    self.starts[n - 1] = size;
                }
                return;
            }
            if n > 1
                && self.starts[n - 1] == size
                && (size == 0 || self.starts[n - 2] == size)
                && (n == self.points.len()
                    || (point(self.points[n - 2]) - point(p)).length_sq() < 0.004 * 0.004)
                && deviation(self.points[n - 2], self.points[n - 1], p) <= 1.
            {
                self.points[n - 1] = p;
                return;
            }
        }
        if n == self.points.len() {
            // The stroke cap leaves room for interior vertices even at capacity.
            // The previous tip can be removed only if this point extends
            // that stroke. Prefer it on ties to protect completed strokes.
            // Include radius in simplification so a straight pressure ramp
            // retains its peaks as well as turns in the path.
            let error_at = |i: usize, p, marker| {
                let d = deviation(self.points[i - 1], self.points[i], p);
                if self.starts[i - 1] <= 50 && self.starts[i] <= 50 && marker <= 50 {
                    return d;
                }
                let base = self.starts[..i]
                    .iter()
                    .rev()
                    .copied()
                    .find(|&v| begins(v))
                    .map_or(self.radius, i8::unsigned_abs);
                let a = radius(self.starts[i - 1], base) as f32;
                let b = radius(self.starts[i], base) as f32;
                let c = radius(marker, base) as f32;
                d + ((b - (a + c) * 0.5) * 655.35).powi(2)
            };
            let mut best = if !begins(size) && !begins(self.starts[n - 1]) {
                error_at(n - 1, p, size)
            } else {
                f32::MAX
            };
            let mut index = n - 1;
            for i in 1..n - 1 {
                if begins(self.starts[i]) || begins(self.starts[i + 1]) {
                    continue;
                }
                let error = error_at(i, self.points[i + 1], self.starts[i + 1]);
                if error < best {
                    best = error;
                    index = i
                }
            }
            self.points.copy_within(index + 1..n, index);
            self.starts.copy_within(index + 1..n, index);
            n -= 1;
        }
        self.points[n] = p;
        self.starts[n] = size;
        self.count = (n + 1) as u8;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_paths_erase_repaint_and_undo() {
        let mut m = Mask {
            kind: Kind::Brush,
            radius: 10,
            ..Default::default()
        };
        let at = |x| pack(vec2(x, 0.5));
        let coverage = |m: &Mask, x| m.weight(vec2(x, 0.5), Vec2::splat(1.), [0.; 3]);
        m.begin(at(0.2), false);
        m.begin(at(0.8), false);
        assert_eq!(coverage(&m, 0.5), 0.);
        m.radius = 3;
        m.begin(at(0.2), true);
        assert_eq!(coverage(&m, 0.2), 0.);
        assert_eq!(coverage(&m, 0.24), 1.);
        m.begin(at(0.2), false);
        assert_eq!(coverage(&m, 0.2), 1.);
        m.undo_stroke();
        assert_eq!(coverage(&m, 0.2), 0.);
        let copy: Mask = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(copy, m);
    }
    #[test]
    fn legacy_paths_and_compaction_preserve_gaps() {
        let mut m: Mask = serde_json::from_value(
            serde_json::json!({"kind":"Brush","count":1,"points":([[0u16;2];14])}),
        )
        .unwrap();
        for i in 1..CAPACITY {
            let x = i as f32 / CAPACITY as f32;
            assert!(m.begin(pack(vec2(x, 0.)), false));
            for j in 1..100 {
                m.append_point(pack(vec2(x, j as f32 / 99.)), 0)
            }
        }
        assert_eq!(m.strokes(), CAPACITY);
        assert!(!m.begin([0; 2], false));
        assert_eq!(m.count as usize, VERTICES);
        assert_eq!(m.weight(vec2(0., 0.9), Vec2::splat(1.), [0.; 3]), 0.);
    }
    #[test]
    fn straight_extension_at_capacity_leaves_earlier_corners_and_undo_intact() {
        let mut m = Mask {
            kind: Kind::Brush,
            ..Default::default()
        };
        m.begin([0, 0], false);
        for i in 1..VERTICES - 2 {
            m.append_point([i as u16 * 900, (i % 2) as u16 * 3000], 0);
        }
        let before = m;
        assert!(m.begin([0, 40000], true));
        for x in 1..=200 {
            m.append_point([x * 300, 40000], 0);
        }
        assert_eq!(m.points[VERTICES - 1], [60000, 40000]);
        m.undo_stroke();
        assert_eq!(m, before);
    }

    #[test]
    fn edge_sample_is_specific_to_each_stroke() {
        let mut m = Mask {
            kind: Kind::Brush,
            ..Default::default()
        };
        let p = Vec2::splat(0.5);
        let weight = |m: &Mask, c| m.weight(p, Vec2::splat(1.), c);
        m.begin(pack(p), false);
        m.edge[0] = encode([0.; 3]);
        assert_eq!(weight(&m, [0.; 3]), 1.);
        assert_eq!(weight(&m, [1.; 3]), 0.);
        m.begin(pack(p), false);
        m.edge[1] = encode([1.; 3]);
        assert_eq!(weight(&m, [1.; 3]), 1.);
        m.undo_stroke();
        assert_eq!(weight(&m, [1.; 3]), 0.);
        assert_eq!(m.edge[1], 0);
    }
}

#[test]
fn independent_brush_strokes_and_erase_round_trip() {
    let mut m = Mask {
        kind: Kind::Brush,
        ..Default::default()
    };
    let p = Vec2::splat(0.5);
    let sample = |m: &Mask| m.brush_weight(p, Vec2::splat(1.), 0., [0.; 3]);
    m.begin(pack(p), false);
    m.stroke_v1[0] = [1, 60];
    m.begin(pack(p), true);
    m.stroke_v1[1] = [91, 25];
    assert!((sample(&m) - 0.45).abs() < 0.0001);
    let mut read: Mask = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    read.undo_stroke();
    assert_eq!(read.stroke_v1[1], [0, 0]);
    assert!((sample(&read) - 0.6).abs() < 0.0001);
}
