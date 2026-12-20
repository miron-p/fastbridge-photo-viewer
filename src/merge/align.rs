//! Coarse-to-fine normalized correlation, invariant to a global exposure ratio.
use super::*;
struct Plane<'a> {
    w: i32,
    h: i32,
    img: &'a Linear,
    step: i32,
    v: Vec<f32>,
}
impl<'a> Plane<'a> {
    fn make(img: &'a Linear, max_edge: i32) -> Self {
        let (w, h) = (img.width() as i32, img.height() as i32);
        let step = ((w.max(h) + max_edge - 1) / max_edge).max(1);
        let (cols, rows) = (w / step, h / step);
        // At fine levels the search visits only a sparse grid. Sample
        // directly, avoiding a pair of full-frame floating-point buffers.
        if max_edge > 768 {
            return Self {
                w: cols,
                h: rows,
                img,
                step,
                v: Vec::new(),
            };
        }
        let mut v = Vec::with_capacity((cols * rows) as usize);
        for y in 0..rows {
            for x in 0..cols {
                let mut value = 0.;
                let count = step.min(6);
                for j in 0..count {
                    for i in 0..count {
                        let p = img[(
                            (x * step + i * step / count) as u32,
                            (y * step + j * step / count) as u32,
                        )];
                        value += p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07;
                    }
                }
                v.push((value / (count * count) as f32 + 64.).ln());
            }
        }
        Self {
            w: cols,
            h: rows,
            img,
            step,
            v,
        }
    }
    fn at(&self, x: i32, y: i32) -> f64 {
        if self.v.is_empty() {
            let p = self.img[((x * self.step) as u32, (y * self.step) as u32)];
            (p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07 + 64.).ln() as f64
        } else {
            self.v[(y * self.w + x) as usize] as f64
        }
    }
    fn score(&self, other: &Self, x: i32, y: i32) -> f32 {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = self.w.min(self.w + x);
        let y1 = self.h.min(self.h + y);
        let s = ((x1 - x0).max(y1 - y0) / 64).max(1) as usize;
        let (mut n, mut a, mut b, mut aa, mut ab, mut bb) = (0f64, 0., 0., 0., 0., 0.);
        for j in (y0..y1).step_by(s) {
            for i in (x0..x1).step_by(s) {
                let f = self.at(i, j);
                let g = other.at(i - x, j - y);
                n += 1.;
                a += f;
                b += g;
                aa += f * f;
                ab += f * g;
                bb += g * g;
            }
        }
        let d = ((n * aa - a * a) * (n * bb - b * b)).sqrt();
        if n < 24. || d < 1e-4 {
            return -1.;
        }
        ((n * ab - a * b) / d) as f32
    }
}
pub(super) fn find(a: &Linear, b: &Linear, pano: bool) -> Result<(i32, i32), String> {
    if a.dimensions() != b.dimensions() {
        return Err("Use frames with matching dimensions.".into());
    }
    let mut pos = None;
    let full = a.width().max(a.height()) as i32;
    let mut edge = 96;
    loop {
        let left = Plane::make(a, edge);
        let right = Plane::make(b, edge);
        let step = ((full + edge - 1) / edge).max(1);
        let (xmin, xmax) = if pano {
            (left.w / 10, 4 * left.w / 5)
        } else {
            (-left.w / 10, left.w / 10)
        };
        let ymax = left.h / 8;
        let (x0, x1, y0, y1) = if let Some((x, y)) = pos {
            let x = (x as f32 / step as f32).round() as i32;
            let y = (y as f32 / step as f32).round() as i32;
            (
                xmin.max(x - 3),
                xmax.min(x + 3),
                (-ymax).max(y - 3),
                ymax.min(y + 3),
            )
        } else {
            (xmin, xmax, -ymax, ymax)
        };
        let mut best = (-1f32, 0, 0);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let score = left.score(&right, x, y);
                if score > best.0 {
                    best = (score, x, y);
                }
            }
        }
        if step == 1 {
            if best.0 < 0.42 {
                return Err("Unreliable alignment. Check frame order and overlap, or disable alignment on tripod brackets.".into());
            }
            return Ok((best.1, best.2));
        }
        pos = Some((best.1 * step, best.2 * step));
        edge *= 2;
    }
}
pub(super) fn ratio(a: &Linear, b: &Linear, dx: i32, dy: i32) -> Option<f32> {
    let (w, h) = (a.width() as i32, a.height() as i32);
    let step = (w.max(h) / 160).max(1) as usize;
    let mut values = Vec::new();
    for y in (dy.max(0)..h.min(h + dy)).step_by(step) {
        for x in (dx.max(0)..w.min(w + dx)).step_by(step) {
            let p = a[(x as u32, y as u32)].0;
            let q = b[((x - dx) as u32, (y - dy) as u32)].0;
            if p.iter().chain(&q).all(|&v| v < 65000) && p[1] > 300 && q[1] > 300 {
                values.push(p[1] as f32 / q[1] as f32);
            }
        }
    }
    if values.len() < 16 {
        return None;
    }
    let mid = values.len() / 2;
    Some(*values.select_nth_unstable_by(mid, f32::total_cmp).1)
}
#[test]
fn recovers_exposure_and_offset() {
    let scene = |x: u32, y: u32| {
        1000 + ((x.wrapping_mul(1237) ^ y.wrapping_mul(3271) ^ (x * y * 17)) % 26000) as u16
    };
    let a = Linear::from_fn(160, 100, |x, y| image::Rgb([scene(x, y); 3]));
    let b = Linear::from_fn(160, 100, |x, y| image::Rgb([scene(x + 60, y + 4) * 2; 3]));
    assert_eq!(find(&a, &b, true).unwrap(), (60, 4));
    assert_eq!(ratio(&a, &b, 60, 4), Some(0.5));
    assert!(find(&Linear::new(80, 60), &Linear::new(80, 60), false).is_err());
}
