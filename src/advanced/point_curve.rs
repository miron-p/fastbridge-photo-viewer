//! Horizontal positions are optional in saved recipes. Legacy ordinates stay
//! in Q8 offsets from their original evenly spaced nine-knot grid.
use super::*;
pub(super) const LINEAR: [u8; 9] = [0, 32, 64, 96, 128, 159, 191, 223, 255];
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Inputs(pub [[u8; 9]; 4]);
impl Default for Inputs {
    fn default() -> Self {
        Self([LINEAR; 4])
    }
}
impl Inputs {
    pub fn untouched(&self) -> bool {
        self.0 == [LINEAR; 4]
    }
    pub fn valid(&self) -> bool {
        self.0
            .iter()
            .all(|c| c.windows(2).all(|pair| pair[0] < pair[1]))
    }
}
pub(super) fn limits(x: &[u8; 9], i: usize) -> std::ops::RangeInclusive<u8> {
    let lo = if i == 0 { 0 } else { x[i - 1] + 1 };
    let hi = if i == 8 { 255 } else { x[i + 1] - 1 };
    lo..=hi
}
pub(super) fn nearest(x: &[u8; 9], v: f32) -> usize {
    let t = (v.clamp(0., 1.) * 255.).round() as u8;
    (0..9).min_by_key(|&i| x[i].abs_diff(t)).unwrap()
}
// Preserve the legacy grid's exact coordinates when individual points
// remain at their original values, avoiding shifts in adjacent segments.
pub(super) fn input(xs: &[u8; 9], i: usize) -> f32 {
    if xs[i] == LINEAR[i] {
        i as f32 / 8.
    } else {
        xs[i] as f32 / 255.
    }
}
pub(super) fn output(ys: &[i16; 9], i: usize) -> f32 {
    (ys[i] as f32 + 32. * i as f32) / 256.
}
// Precompute a monotone Hermite segment for each pair of knots. Flat tails
// make moving black/white endpoints independent of resizing the graph.
pub(super) struct Spline {
    xs: [f32; 9],
    ys: [f32; 9],
    tangents: [f32; 9],
    legacy: Option<[i16; 9]>,
}
impl Spline {
    pub fn new(x: &[u8; 9], y: &[i16; 9]) -> Self {
        let xs = std::array::from_fn(|i| input(x, i));
        let ys = std::array::from_fn(|i| output(y, i));
        let width = |i: usize| xs[i + 1] - xs[i];
        let slope = |i: usize| (ys[i + 1] - ys[i]) / width(i);
        let tangents = std::array::from_fn(|i| match i {
            0 => slope(0),
            8 => slope(7),
            i => {
                let (l, r) = (slope(i - 1), slope(i));
                if l * r <= 0. {
                    0.
                } else {
                    let a = 2. * width(i) + width(i - 1);
                    let b = width(i) + 2. * width(i - 1);
                    (a + b) / (a / l + b / r)
                }
            }
        });
        Self {
            xs,
            ys,
            tangents,
            legacy: (*x == LINEAR).then_some(*y),
        }
    }
    pub fn sample(&self, v: f32) -> f32 {
        if let Some(y) = &self.legacy {
            return curve(y, v);
        }
        if v <= self.xs[0] {
            return self.ys[0];
        }
        if v >= self.xs[8] {
            return self.ys[8];
        }
        let i = self
            .xs
            .partition_point(|&x| x <= v)
            .saturating_sub(1)
            .min(7);
        let w = self.xs[i + 1] - self.xs[i];
        let t = (v - self.xs[i]) / w;
        let (a, b) = (self.ys[i], self.ys[i + 1]);
        (a + (b - a) * smooth(t)
            + w * t * (1. - t) * (self.tangents[i] * (1. - t) - self.tangents[i + 1] * t))
            .clamp(0., 1.)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_curves_and_flat_endpoints() {
        let mut y = [0; 9];
        y[4] = 13;
        let old = Spline::new(&LINEAR, &y);
        for k in 0..=1024 {
            let v = k as f32 / 1024.;
            assert_eq!(old.sample(v), curve(&y, v));
        }
        let mut x = LINEAR;
        x[0] = 15;
        x[4] = 152;
        x[8] = 241;
        y[8] = -30;
        let adjusted = Spline::new(&x, &y);
        assert_eq!(adjusted.sample(0.), adjusted.sample(15. / 255.));
        assert_eq!(adjusted.sample(1.), adjusted.sample(241. / 255.));
        assert_eq!(nearest(&x, 151. / 255.), 4);
        for i in 0..9 {
            assert!((adjusted.sample(input(&x, i)) - output(&y, i)).abs() < 0.00001);
        }
        let mut previous = 0.;
        for k in 0..=1024 {
            let v = adjusted.sample(k as f32 / 1024.);
            assert!(v >= previous - 1e-6);
            previous = v;
        }
    }
    #[test]
    fn horizontal_curve_survives_recipe_index_and_paste() {
        let mut a = Advanced::default();
        assert!(!serde_json::to_string(&a).unwrap().contains("curve_inputs"));
        a.curve_inputs.0[2][8] = 241;
        assert!(modified(&a, 0) && valid(&a));
        let json = serde_json::to_string(&a).unwrap();
        let recovered: Advanced = serde_json::from_str(&json).unwrap();
        assert_eq!(a, recovered);
        assert_eq!(a, Compact::from(recovered).expand());
        let mut target = Advanced::default();
        let mut flags = [false; 13];
        target.transfer(&a, flags);
        assert!(neutral(&target));
        flags[4] = true;
        target.transfer(&a, flags);
        assert_eq!(a, target);
        migration::curves(&mut target, &[None, None, Some([0; 9]), None]);
        assert!(neutral(&target));
        a.curve_inputs.0[2][8] = 223;
        assert!(!valid(&a));
        reset(&mut a, 0);
        assert!(neutral(&a));
    }
    #[test]
    fn horizontal_only_composite_and_channel_apply_to_pixels() {
        let mut r = Recipe::default();
        r.advanced.curve_inputs.0[0][0] = 12;
        r.advanced.curve_inputs.0[2][8] = 241;
        let mut pixels = Linear::from_fn(2, 1, |x, _| {
            image::Rgb([if x == 0 { 1024 } else { 62500 }; 3])
        });
        apply(&mut pixels, r, 1., [0, 0, 2, 1], [2, 1], [2, 1]);
        assert_eq!(pixels[(0, 0)].0, [0; 3]);
        assert_eq!(pixels[(1, 0)].0, [62500, 65535, 62500]);
    }
}
