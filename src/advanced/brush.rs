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

// A signed nonzero size marks each stroke start, negative for the eraser.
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
            let mut start = point(self.points[i]) * aspect;
            let mut dist = (p - start).length_sq();
            i += 1;
            while i < self.count as usize && self.starts[i] == 0 {
                let end = point(self.points[i]) * aspect;
                let delta = end - start;
                let r = p - start;
                let t = (r.dot(delta) / delta.length_sq().max(1e-12)).clamp(0., 1.);
                dist = dist.min((r - delta * t).length_sq());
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
            .filter(|&i| i == 0 || self.starts[i] != 0)
            .count()
    }
    pub(super) fn undo_stroke(&mut self) {
        let n = self.count as usize;
        let i = self.starts[..n].iter().rposition(|&v| v != 0).unwrap_or(0);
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
        if size == 0 && n > 0 {
            if p == self.points[n - 1] {
                return;
            }
            if n > 1
                && self.starts[n - 1] == 0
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
            let mut best = if size == 0 && self.starts[n - 1] == 0 {
                deviation(self.points[n - 2], self.points[n - 1], p)
            } else {
                f32::MAX
            };
            let mut index = n - 1;
            for i in 1..n - 1 {
                if self.starts[i] != 0 || self.starts[i + 1] != 0 {
                    continue;
                }
                let error = deviation(self.points[i - 1], self.points[i], self.points[i + 1]);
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
