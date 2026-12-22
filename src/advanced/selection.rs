//! Seeded selection in uncropped source space. Scratch storage belongs to one render.
use super::*;
#[path = "guided.rs"]
pub(super) mod guided;
#[path = "texture.rs"]
mod texture;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Options {
    pub connected: bool,
    pub global: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub texture: bool,
    pub grow: i8,
    pub smooth: u8,
}
impl Options {
    pub fn empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.grow.unsigned_abs() <= 8 && self.smooth <= 6
    }
}
pub(super) struct Field {
    origin: Vec2,
    span: Vec2,
    width: usize,
    height: usize,
    data: Vec<u8>,
    guide: Vec<[u8; 3]>,
}
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    luma(d).abs() + 0.45 * ((d[0] - d[1]).abs() + (d[2] - d[1]).abs())
}
fn neighbors(i: usize, w: usize, n: usize) -> impl Iterator<Item = usize> {
    [
        i.wrapping_sub(w),
        i + w,
        if i % w == 0 { n } else { i - 1 },
        if (i + 1) % w == 0 { n } else { i + 1 },
    ]
    .into_iter()
    .filter(move |&j| j < n)
}
impl Field {
    pub(super) fn depth(w: u32, h: u32, data: Vec<u8>) -> Self {
        Self {
            origin: Vec2::ZERO,
            span: Vec2::splat(1.),
            width: w as usize,
            height: h as usize,
            data,
            guide: Vec::new(),
        }
    }
    fn index(&self, p: Vec2) -> usize {
        let uv = ((p - self.origin) / self.span).clamp(Vec2::ZERO, Vec2::splat(1.));
        ((uv.y * self.height as f32) as usize).min(self.height - 1) * self.width
            + ((uv.x * self.width as f32) as usize).min(self.width - 1)
    }
    fn pos(&self, i: usize) -> Vec2 {
        self.origin
            + self.span
                * (vec2((i % self.width) as f32, (i / self.width) as f32) + Vec2::splat(0.5))
                / vec2(self.width as f32, self.height as f32)
    }
    pub(super) fn sample(&self, p: Vec2) -> f32 {
        let v = p - self.origin;
        if v.x < 0. || v.y < 0. || v.x > self.span.x || v.y > self.span.y {
            return 0.;
        }
        let q = (v / self.span * vec2(self.width as f32, self.height as f32) - Vec2::splat(0.5))
            .max(Vec2::ZERO);
        let x = q.x as usize;
        let y = q.y as usize;
        let row = |y: usize| {
            let i = y.min(self.height - 1) * self.width;
            let a = self.data[i + x.min(self.width - 1)] as f32;
            a + (self.data[i + (x + 1).min(self.width - 1)] as f32 - a) * q.x.fract()
        };
        let a = row(y);
        (a + (row(y + 1) - a) * q.y.fract()) / 255.
    }
    fn refine(&mut self, m: &Mask) {
        if m.select.grow == 0 && m.select.smooth == 0 && (m.kind == Kind::Brush || m.feather < 20) {
            return;
        }
        let n = self.data.len();
        let mut scratch = vec![0; n];
        let steps = m.select.grow.unsigned_abs();
        for pass in 0..steps
            + m.select.smooth
            + if m.kind != Kind::Brush {
                m.feather / 20
            } else {
                0
            }
        {
            for (i, out) in scratch.iter_mut().enumerate() {
                let values = neighbors(i, self.width, n).map(|j| self.data[j]);
                let a = self.data[i];
                *out = if pass < steps {
                    if m.select.grow > 0 {
                        values.fold(a, u8::max)
                    } else {
                        values.fold(a, u8::min)
                    }
                } else {
                    let (sum, k) =
                        values.fold((a as u16 * 2, 2), |(s, n), v| (s + v as u16, n + 1));
                    ((sum + k / 2) / k) as u8
                };
            }
            std::mem::swap(&mut self.data, &mut scratch);
        }
    }
}
pub(super) enum Prepared {
    Painted(super::brush_geometry::Brush),
    Other(Option<Field>),
}
impl Prepared {
    pub(super) fn new(
        m: &Mask,
        a: &Advanced,
        aspect: Vec2,
        src: Option<&Linear>,
        token: Option<&crate::speed::Cancel>,
    ) -> Self {
        match m.kind {
            Kind::Brush if m.count > 0 && !m.select.connected => {
                Self::Painted(super::brush_geometry::Brush::new(m, aspect))
            }
            Kind::Depth => Self::Other(a.depth.field(m)),
            _ => Self::Other(build(m, src, token)),
        }
    }
    pub(super) fn sample(&self, m: &Mask, p: Vec2, aspect: Vec2, c: [f32; 3]) -> f32 {
        match self {
            Self::Painted(b) => b.weight(m, p * aspect, c),
            Self::Other(f) => weight(m, f.as_ref(), p, aspect, c),
        }
    }
}
pub(super) fn prepare(m: &Mask, src: Option<&Linear>) -> Option<Field> {
    build(m, src, None)
}
pub(super) fn build(
    m: &Mask,
    src: Option<&Linear>,
    token: Option<&crate::speed::Cancel>,
) -> Option<Field> {
    let cancelled = || token.is_some_and(crate::speed::cancelled);
    if cancelled() {
        return None;
    }
    if matches!(m.kind, Kind::Foreground | Kind::Lasso) {
        return guided::build(m, src?, cancelled);
    }
    if m.count == 0
        || !(matches!(m.kind, Kind::Wand | Kind::Sky)
            || m.kind == Kind::Brush && m.select.connected)
    {
        return None;
    }
    let src = src?;
    let dims = vec2(src.width() as f32, src.height() as f32);
    let aspect = dims / dims.min_elem();
    let mut lo = Vec2::ZERO;
    let mut hi = Vec2::splat(1.);
    if m.kind == Kind::Brush {
        let radius = m
            .starts
            .iter()
            .map(|n| brush::radius(*n, 0))
            .max()
            .unwrap_or(0)
            .max(m.radius);
        let pad = Vec2::splat(radius as f32 * 0.01 + 0.03) / aspect;
        lo = Vec2::splat(1.);
        hi = Vec2::ZERO;
        for &pt in &m.points[..m.count as usize] {
            lo = lo.min(point(pt) - pad);
            hi = hi.max(point(pt) + pad);
        }
        lo = lo.max(Vec2::ZERO);
        hi = hi.min(Vec2::splat(1.));
    }
    let span = hi - lo;
    let size = span * dims;
    let size = (size * (640. / size.max_elem()).min(1.))
        .ceil()
        .max(Vec2::splat(1.));
    let (width, height) = (size.x as usize, size.y as usize);
    let n = width * height;
    let mut f = Field {
        origin: lo,
        span,
        width,
        height,
        data: vec![0; n],
        guide: Vec::new(),
    };
    let tolerance = 0.012 + m.range as f32 * 0.006;
    let mut queue = std::collections::VecDeque::new();
    let mut seen = vec![false; n];
    let mut stroke = 0;
    let mut shape = *m;
    shape.edge.fill(0);
    for start in 0..m.count as usize {
        if start != 0
            && (matches!(m.kind, Kind::Wand | Kind::Sky) || !brush::begins(m.starts[start]))
        {
            continue;
        }
        let erase = m.starts[start] < 0;
        let seed = point(m.points[start]);
        let key = source_color(src, seed);
        let begin = f.index(seed);
        if m.kind == Kind::Wand && m.select.global {
            for i in 0..n {
                if i % 4096 == 0 && cancelled() {
                    return None;
                }
                f.data[i] = if distance(source_color(src, f.pos(i)), key) <= tolerance {
                    255
                } else {
                    0
                };
            }
            break;
        }
        if m.kind == Kind::Brush {
            let end = (start + 1..m.count as usize)
                .find(|&j| brush::begins(m.starts[j]))
                .unwrap_or(m.count as usize);
            shape.points[..end - start].copy_from_slice(&m.points[start..end]);
            shape.count = (end - start) as u8;
            shape.starts.fill(0);
            shape.starts[..end - start].copy_from_slice(&m.starts[start..end]);
            shape.starts[0] = m.starts[start].abs();
            shape.stroke_v1[0] = m.stroke_v1[stroke];
        }
        seen.fill(false);
        seen[begin] = true;
        queue.push_back(begin);
        let mut done = 0usize;
        while let Some(i) = queue.pop_front() {
            done += 1;
            if done % 2048 == 0 && cancelled() {
                return None;
            }
            let p = f.pos(i);
            let c = source_color(src, p);
            let amount = if m.kind == Kind::Brush {
                shape.brush_weight(p * aspect, aspect, m.feather as f32 * 0.01, c)
            } else {
                1.
            };
            if amount <= 0. {
                continue;
            }
            f.data[i] = if erase {
                (f.data[i] as f32 * (1. - amount)) as u8
            } else {
                f.data[i].max((amount * 255.).round() as u8)
            };
            for j in neighbors(i, width, n) {
                if seen[j] {
                    continue;
                }
                let d = source_color(src, f.pos(j));
                if distance(d, key) <= tolerance && distance(c, d) <= 0.025 + 0.72 * tolerance {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        stroke += 1;
        if stroke >= brush::CAPACITY {
            break;
        }
    }
    f.refine(m);
    Some(f)
}
pub(super) fn weight(m: &Mask, field: Option<&Field>, p: Vec2, aspect: Vec2, c: [f32; 3]) -> f32 {
    if let Some(f) = field {
        let mut w = f.sample(p);
        if !f.guide.is_empty() && w > 0. && w < 1. && m.select.grow == 0 {
            let index = f.index(p);
            let (mut value, mut sum) = (0., 0.);
            for i in neighbors(index, f.width, f.data.len()).chain([index]) {
                let d = distance(c, f.guide[i].map(|v| v as f32 / 255.));
                let affinity = 1. / (0.001 + d * d);
                value += f.data[i] as f32 * affinity;
                sum += affinity;
            }
            // The two rounded sums can differ by an ulp even when all
            // neighbours are opaque. Inversion must never go negative.
            w = (value / (255. * sum)).clamp(0., 1.);
        }
        if m.invert { 1. - w } else { w }
    } else {
        m.weight(p, aspect, c)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_sign_stays_outside_connected_selection() {
        let src = Linear::from_fn(81, 41, |x, _| {
            image::Rgb(if x == 40 { [800; 3] } else { [52000, 900, 900] })
        });
        let mut m = Mask {
            kind: Kind::Wand,
            count: 1,
            feather: 0,
            ..Default::default()
        };
        m.points[0] = pack(vec2(0.35, 0.5));
        let right = vec2(0.6, 0.5);
        assert_eq!(prepare(&m, Some(&src)).unwrap().sample(right), 0.);
        m.select.global = true;
        assert_eq!(prepare(&m, Some(&src)).unwrap().sample(right), 1.);
        m.kind = Kind::Brush;
        m.select.connected = true;
        m.radius = 50;
        let f = prepare(&m, Some(&src)).unwrap();
        assert_eq!(f.sample(right), 0.);
        assert_eq!(f.sample(point(m.points[0])), 1.);
    }
    #[test]
    fn cancellation_and_refinement() {
        let src = Linear::from_fn(81, 41, |x, _| {
            image::Rgb(if x > 40 { [800; 3] } else { [52000, 900, 900] })
        });
        let mut m = Mask {
            kind: Kind::Wand,
            count: 1,
            feather: 0,
            ..Default::default()
        };
        let token = crate::speed::Cancel::default();
        crate::speed::stop(&token);
        assert!(build(&m, Some(&src), Some(&token)).is_none());
        m.select.grow = 3;
        let wider = prepare(&m, Some(&src)).unwrap();
        m.select.grow = -3;
        let narrower = prepare(&m, Some(&src)).unwrap();
        assert!(wider.sample(vec2(0.5, 0.5)) > narrower.sample(vec2(0.5, 0.5)));
    }
    #[test]
    fn unused_layers_do_not_allocate() {
        assert!(prepare(&Mask::default(), None).is_none());
    }
}

#[test]
fn edge_refinement_stays_normalized_after_inversion() {
    // The diagonal is transparent, so the bilinear sample needs refining.
    // The five axial taps are opaque and their weights round independently.
    let mut f = Field {
        width: 3,
        height: 3,
        origin: Vec2::ZERO,
        span: Vec2::splat(1.),
        data: vec![255; 9],
        guide: vec![[7; 3]; 9],
    };
    f.data[8] = 0;
    let p = Vec2::splat(0.6);
    assert!(f.sample(p) > 0. && f.sample(p) < 1.);
    let mut m = Mask {
        kind: Kind::Foreground,
        ..Default::default()
    };
    for invert in [false, true] {
        m.invert = invert;
        let w = weight(&m, Some(&f), p, Vec2::splat(1.), [0.; 3]);
        assert!((0.0..=1.0).contains(&w));
        assert!((w - if invert { 0. } else { 1. }).abs() < 1e-6);
    }
}
