//! Fixed-capacity photographic tools to keep recipes copyable and previews bounded.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Finish {
    pub grain: u8,
    pub size: u8,
    pub rough: u8,
    pub vignette: i8,
    pub midpoint: u8,
    pub feather: u8,
    pub preserve: u8,
    pub hue: u16,
    pub width: u8,
    pub amount: u8,
}
impl Finish {
    pub fn valid(self) -> bool {
        [
            self.grain,
            self.rough,
            self.midpoint,
            self.feather,
            self.preserve,
            self.width,
            self.amount,
        ]
        .into_iter()
        .all(|v| v <= 100)
            && self.size <= 10
            && self.hue <= 360
            && (-100..=100).contains(&self.vignette)
    }
    pub fn active(self) -> bool {
        self.grain > 0 || self.vignette != 0 || self.amount > 0
    }
    pub fn apply(self, mut c: [f32; 3], xy: Vec2, size: Vec2, scale: f32) -> [f32; 3] {
        let y = luma(c).clamp(0., 1.);
        if self.amount > 0 {
            let [h, s, _] = hsl(c.map(|v| v.clamp(0., 1.)));
            let d = (h - self.hue as f32).abs();
            let w = smooth(1. - d.min(360. - d) / (self.width as f32 + 1.))
                * self.amount as f32
                * 0.01
                * smooth(s * 10.);
            c = c.map(|v| v + (y - v) * w);
        }
        if self.vignette != 0 {
            let distance = (xy / size * 2. - Vec2::splat(1.)).length() / std::f32::consts::SQRT_2;
            let w = smooth(
                (distance - self.midpoint as f32 * 0.007) / (0.3 + self.feather as f32 * 0.007),
            );
            let amt =
                self.vignette as f32 * 0.01 * w * (1. - self.preserve as f32 * 0.01 * smooth(y));
            c = c.map(|v| {
                if amt < 0. {
                    v * (1. + amt)
                } else {
                    v + (1. - v) * amt
                }
            });
        }
        if self.grain > 0 {
            let noise = |cell: f32| {
                let p = xy / (scale * cell).max(1.);
                let mut h =
                    (p.x as u32).wrapping_mul(0x9e3779b9) ^ (p.y as u32).wrapping_mul(0x85ebca6b);
                h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
                h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
                (h ^ (h >> 16)) as f32 / u32::MAX as f32 - 0.5
            };
            let cell = self.size as f32 + 1.;
            let amount = self.grain as f32 * 0.002 * (scale * cell).clamp(0.1, 1.).sqrt();
            let n = amount * (noise(cell) + noise(cell * 2.) * self.rough as f32 * 0.01);
            c = c.map(|v| v + n)
        }
        c
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Spot {
    pub path: [[u16; 2]; 12],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<[[u16; 2]; 12]>,
    pub used: u8,
    pub from: Option<[u16; 2]>,
    pub to: Option<[u16; 2]>,
    pub radius: u8,
    pub opacity: u8,
    pub feather: u8,
    pub heal: bool,
}
impl Default for Spot {
    fn default() -> Self {
        Self {
            path: [[0; 2]; 12],
            source: None,
            used: 0,
            from: None,
            to: None,
            radius: 12,
            opacity: 100,
            feather: 40,
            heal: true,
        }
    }
}
impl Spot {
    pub fn source_at(&self, i: usize) -> Option<Vec2> {
        let from = point(self.from?);
        if i == 0 {
            return Some(from);
        }
        if i > self.used as usize || i > self.path.len() {
            return None;
        }
        Some(if let Some(p) = &self.source {
            point(p[i - 1])
        } else {
            point(self.path[i - 1]) + from - point(self.to?)
        })
    }
    pub fn reshape(&mut self, i: usize, p: [u16; 2]) {
        if self.used == 0 || self.source_at(i).is_none() {
            return;
        }
        if self.source.is_none() {
            self.source = Some(std::array::from_fn(|j| {
                self.source_at(j + 1).map_or([0; 2], pack)
            }));
        }
        if i == 0 {
            self.from = Some(p)
        } else if let Some(path) = &mut self.source {
            path[i - 1] = p;
        }
    }
    pub fn move_to(&mut self, p: [u16; 2]) {
        let Some(start) = self.from else { return };
        if let Some(path) = &mut self.source {
            let points = &mut path[..self.used as usize];
            // Constrain the whole path so dragging against an edge preserves shape.
            for axis in 0..2 {
                let mut shift = i32::from(p[axis]) - i32::from(start[axis]);
                for v in points.iter() {
                    shift = shift.clamp(-i32::from(v[axis]), 65535 - i32::from(v[axis]));
                }
                for v in points.iter_mut() {
                    v[axis] = (i32::from(v[axis]) + shift) as u16
                }
                if let Some(from) = &mut self.from {
                    from[axis] = (i32::from(start[axis]) + shift) as u16
                }
            }
        } else {
            self.from = Some(p);
        }
    }
    pub fn append(&mut self, p: [u16; 2]) {
        let mut n = self.used as usize;
        if Some(p)
            == if n > 0 {
                Some(self.path[n - 1])
            } else {
                self.to
            }
        {
            return;
        }
        if n == self.path.len() {
            let mut best = (f32::INFINITY, 0);
            for i in 0..n - 1 {
                let prev = if i == 0 {
                    self.to.unwrap_or(p)
                } else {
                    self.path[i - 1]
                };
                let [a, b, c] = [prev, self.path[i], self.path[i + 1]].map(point);
                let error = (a - b).length() + (b - c).length() - (a - c).length();
                if error < best.0 {
                    best = (error, i);
                }
            }
            self.path.copy_within(best.1 + 1..n, best.1);
            n -= 1;
        }
        self.path[n] = p;
        self.used = (n + 1) as u8;
    }
}
#[derive(Clone, Copy)]
struct Anchor {
    at: Vec2,
    offset: Vec2,
    delta: [f32; 3],
}
pub struct Patch {
    center: Vec2,
    bounds: Rect,
    path: Vec<Anchor>,
    offset: Vec2,
    radius: f32,
    soft: f32,
    blend: f32,
    delta: [f32; 3],
}
pub fn has_spots(a: &Advanced) -> bool {
    a.spots
        .iter()
        .any(|s| s.from.is_some() && s.to.is_some() && s.opacity > 0)
}
fn read(src: &Linear, p: Vec2) -> [f32; 3] {
    let p = p - Vec2::splat(0.5);
    let x = p.x.max(0.).min((src.width() - 1) as f32);
    let y = p.y.max(0.).min((src.height() - 1) as f32);
    let i = x as u32;
    let j = y as u32;
    let row = |k: usize, j| {
        src[(i, j)][k] as f32 * (1. - x.fract())
            + src[((i + 1).min(src.width() - 1), j)][k] as f32 * x.fract()
    };
    std::array::from_fn(|k| {
        (row(k, j) * (1. - y.fract()) + row(k, (j + 1).min(src.height() - 1)) * y.fract()) / 65535.
    })
}
pub fn prepare_spots(src: &Linear, a: &Advanced) -> Vec<Patch> {
    let size = vec2(src.width() as f32, src.height() as f32);
    a.spots
        .iter()
        .filter_map(|s| {
            let from = point(s.from?) * size;
            let center = point(s.to?) * size;
            let radius = (s.radius as f32 * 0.001 * size.min_elem()).max(1.);
            let tone = |center: Vec2, from: Vec2| {
                let mut delta = [0.; 3];
                if s.heal {
                    for i in 0..24 {
                        let d = Vec2::angled(std::f32::consts::TAU * i as f32 / 24.) * radius;
                        let src_color = read(src, from + d);
                        let dst_color = read(src, center + d);
                        for k in 0..3 {
                            delta[k] += (dst_color[k] - src_color[k]) / 24.;
                        }
                    }
                }
                delta
            };
            let delta = tone(center, from);
            let path: Vec<_> = s
                .path
                .iter()
                .take(s.used as usize)
                .enumerate()
                .map(|(i, p)| {
                    let at = point(*p) * size;
                    if let Some(path) = &s.source {
                        let source = point(path[i]) * size;
                        Anchor {
                            at,
                            offset: source - at,
                            delta: tone(at, source),
                        }
                    } else {
                        Anchor {
                            at,
                            offset: from - center,
                            delta,
                        }
                    }
                })
                .collect();
            let mut bounds = Rect::from_center_size(center.to_pos2(), Vec2::ZERO);
            for p in &path {
                bounds.extend_with(p.at.to_pos2());
            }
            Some(Patch {
                center,
                bounds: bounds.expand(radius),
                path,
                offset: from - center,
                radius,
                soft: (s.feather as f32 * 0.01).max(0.001),
                blend: s.opacity as f32 * 0.01,
                delta,
            })
        })
        .collect()
}
pub fn retouch(
    spots: &[Patch],
    src: &Linear,
    p: [f32; 2],
    c: &mut [f32; 3],
    gains: [f32; 3],
    gain: f32,
) {
    let p = vec2(p[0], p[1]);
    for spot in spots {
        if !spot.bounds.contains(p.to_pos2()) {
            continue;
        }
        let mut d = (p - spot.center).length_sq();
        let mut offset = spot.offset;
        let mut delta = spot.delta;
        let mut start = Anchor {
            at: spot.center,
            offset,
            delta,
        };
        for &end in &spot.path {
            let v = end.at - start.at;
            let t = ((p - start.at).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.);
            let distance = (p - start.at - t * v).length_sq();
            if distance < d {
                d = distance;
                offset = start.offset + (end.offset - start.offset) * t;
                delta =
                    std::array::from_fn(|i| start.delta[i] + (end.delta[i] - start.delta[i]) * t);
            }
            start = end;
        }
        if d >= spot.radius * spot.radius {
            continue;
        }
        let w = spot.blend * smooth((1. - d.sqrt() / spot.radius) / spot.soft);
        let sample = read(src, p + offset);
        for k in 0..3 {
            c[k] += w * ((sample[k] + delta[k]).max(0.) * gains[k] * gain - c[k]);
        }
    }
}
