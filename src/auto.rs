//! Deterministic tonal statistics, neutral sampling and line voting. No network or models.
use crate::{
    C,
    develop::{Linear, Recipe},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Both,
    Horizontal,
    Vertical,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Diagnostic {
    #[default]
    Normal,
    Blacks,
    Whites,
    Gray,
    Edges,
    Dust(u8),
    Focus(u8),
    Red,
    Green,
    Blue,
    Masking,
    PointRange(u8),
}
pub fn warning(rgb: [u8; 3], clip: [bool; 2], mode: Diagnostic) -> C {
    let [r, g, b] = match mode {
        Diagnostic::Red => [rgb[0]; 3],
        Diagnostic::Green => [rgb[1]; 3],
        Diagnostic::Blue => [rgb[2]; 3],
        Diagnostic::Whites => rgb.map(|v| if v == 255 { 255 } else { 0 }),
        Diagnostic::Blacks => rgb.map(|v| if v == 0 { 0 } else { 255 }),
        _ if clip[1] && rgb.contains(&255) => return C::RED,
        _ if clip[0] && rgb.contains(&0) => return C::from_rgb(0, 70, 255),
        _ => rgb,
    };
    C::from_rgb(r, g, b)
}
fn lum(i: &Linear, x: u32, y: u32) -> f32 {
    let [r, g, b] = i[(x, y)].0;
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 65535.
}
pub fn gray(img: &Linear, x: u32, y: u32, r: &Recipe, mode: Diagnostic) -> C {
    let center = lum(img, x, y);
    let at = |dx: i32, dy: i32| {
        lum(
            img,
            x.saturating_add_signed(dx).min(img.width() - 1),
            y.saturating_add_signed(dy).min(img.height() - 1),
        )
    };
    let value = match mode {
        Diagnostic::Masking => {
            let grad = (at(1, 0) - at(-1, 0))
                .abs()
                .max((at(0, 1) - at(0, -1)).abs());
            crate::detail::edge_weight(grad * 65535., r.masking * 80.)
        }
        Diagnostic::Focus(s) => {
            // Mark fine contrast that persists over adjacent scanlines.
            // Wide smooth transitions have little second derivative.
            let response = |a: f32, b: f32| ((center - a) + (center - b)).abs().min((a - b).abs());
            let hx = response(at(-1, 0), at(1, 0));
            let hy = response(at(0, -1), at(0, 1));
            let threshold = 0.16 - 0.0014 * s.min(100) as f32;
            let supported = if hx > hy {
                (at(-1, 1) - at(1, 1))
                    .abs()
                    .max((at(-1, -1) - at(1, -1)).abs())
            } else {
                (at(1, -1) - at(1, 1))
                    .abs()
                    .max((at(-1, -1) - at(-1, 1)).abs())
            };
            if hx.max(hy) > threshold && supported > threshold {
                return C::from_rgb(50, 255, 140);
            }
            center * 0.78
        }
        Diagnostic::Dust(s) => {
            // Opposite samples suppress straight edges and linear gradients.
            let ring = |k: i32| {
                let h = (at(k, 0) - center).min(at(-k, 0) - center);
                let v = (at(0, k) - center).min(at(0, -k) - center);
                h.min(v)
            };
            ring(3).max(ring(7)) * (6. + s as f32 * 0.8)
        }
        Diagnostic::Edges => {
            let k = r.radius.ceil() as i32;
            let smooth = (at(k, 0) + at(-k, 0) + at(0, k) + at(0, -k)) * 0.25;
            0.5 + (center - smooth) * (2. + r.detail * 0.04)
        }
        _ => center,
    };
    C::from_gray((value * 255. + 0.5) as u8)
}
fn linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
// Measure each source independently, before the creative grade and exposure.
// Sample a small render using the existing working-to-display transform.
pub(crate) fn photo_balance(src: &Linear) -> Option<(f32, f32)> {
    balance(&crate::develop::render_part(
        src,
        Recipe::default(),
        400,
        None,
    ))
}
pub fn balance(img: &Linear) -> Option<(f32, f32)> {
    let mut sum = [0.; 3];
    let mut count = 0;
    for p in img.pixels() {
        if p.0.iter().any(|&v| !(1200..64500).contains(&v)) {
            continue;
        }
        count += 1;
        for (s, v) in sum.iter_mut().zip(p.0) {
            *s += linear(v as f32 / 65535.);
        }
    }
    if count == 0 {
        return None;
    }
    let [r, g, b] = sum;
    let temperature = 75. * (b / r).log2();
    let tint = 90. * (g / (r * b).sqrt()).log2();
    Some((temperature.clamp(-100., 100.), tint.clamp(-100., 100.)))
}
pub fn tone(img: &Linear, r: &mut Recipe) -> bool {
    let mut hist = [0u32; 1024];
    for (x, y, _) in img.enumerate_pixels() {
        hist[(lum(img, x, y) * 1023.).round() as usize] += 1;
    }
    let percentile = |p: f32| {
        let mut left = ((img.width() * img.height() - 1) as f32 * p) as i32;
        for (k, n) in hist.iter().enumerate() {
            left -= *n as i32;
            if left < 0 {
                return linear(k as f32 / 1023.);
            }
        }
        1.
    };
    let (black, shadow, median, top) = (
        percentile(0.005),
        percentile(0.15),
        percentile(0.50),
        percentile(0.995),
    );
    if top - black < 0.003 {
        return false;
    }
    let mid = (0.18 / median.max(0.005)).log2();
    let headroom = (0.94 / top.max(0.01)).log2();
    r.exposure = (0.60 * mid + 0.40 * headroom)
        .clamp(-2., 2.)
        .min(headroom + 0.7);
    let gain = r.exposure.exp2();
    let contrast = ((0.8 - (top - black) * gain) * 14.).clamp(-6., 9.);
    r.contrast = contrast;
    r.shadows = ((0.06 - shadow * gain) * 510.).clamp(-22., 42.);
    r.highlights = ((0.90 - top * gain) * 63.).clamp(-58., 12.);
    r.whites = ((0.97 - top * gain * (1. + 0.009 * r.highlights)) * 68.).clamp(-27., 35.);
    r.blacks = ((0.003 - black * gain + contrast * 0.0016) / 0.00055).clamp(-32., 14.);
    true
}

// Gradient direction selects the candidate family. A small Hough accumulator
// rewards long collinear edges over isolated texture. Return the correction,
// not the measured tilt. Reject ambiguous votes instead of guessing.
pub fn angle(img: &Linear, mode: Axis) -> Option<f32> {
    let (w, h) = img.dimensions();
    if w < 24 || h < 24 {
        return None;
    }
    let stride = (w + h + 8) as usize;
    let mut best = [0_f32; 121];
    for vertical in [false, true] {
        if (mode == Axis::Vertical && !vertical) || (mode == Axis::Horizontal && vertical) {
            continue;
        }
        let mut edges = Vec::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let dx = lum(img, x + 1, y) - lum(img, x - 1, y);
                let dy = lum(img, x, y + 1) - lum(img, x, y - 1);
                let (u, v, a, b) = if vertical {
                    (y, x, dx, dy)
                } else {
                    (x, y, dy, dx)
                };
                if a.abs() > 0.08 && b.abs() <= a.abs() * 0.75 {
                    edges.push((u as f32, v as f32, a.abs().min(0.35)));
                }
            }
        }
        if edges.len() < 16 {
            continue;
        }
        let mut bins = vec![0_f32; stride];
        for (i, s) in best.iter_mut().enumerate() {
            bins.fill(0.);
            let slope =
                ((i as f32 - 60.) * 0.25).to_radians().tan() * if vertical { -1. } else { 1. };
            for &(u, v, a) in &edges {
                let k = (v + (w + h) as f32 * 0.3 - u * slope).round() as usize;
                if let Some(slot) = bins.get_mut(k) {
                    *slot += a
                }
            }
            let mut score = 0.;
            for chunk in bins.windows(3) {
                if chunk[1] >= chunk[0] && chunk[1] > chunk[2] {
                    let n = chunk[1] + (chunk[0] + chunk[2]) * 0.55;
                    score += n * n * n;
                }
            }
            *s += score;
        }
    }
    let (peak, &score) = best.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let mean = best.iter().sum::<f32>() / best.len() as f32;
    if score < 80. || score < mean * 1.6 {
        return None;
    }
    Some((60. - peak as f32) * 0.25)
}
#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    #[test]
    fn neutral_and_clipped() {
        let gray = Linear::from_pixel(5, 5, Rgb([29000; 3]));
        assert_eq!(balance(&gray), Some((0., 0.)));
        assert!(balance(&Linear::from_pixel(5, 5, Rgb([65535; 3]))).is_none());
        assert_eq!(
            warning([255, 30, 12], [false; 2], Diagnostic::Whites),
            C::RED
        );
        assert_eq!(
            warning([0, 31, 255], [true, false], Diagnostic::Normal),
            C::from_rgb(0, 70, 255)
        );
        assert_eq!(warning([1, 1, 1], [true; 2], Diagnostic::Blacks), C::WHITE);
    }
    #[test]
    fn exposure_and_no_line() {
        let mut r = Recipe::default();
        let image = Linear::from_fn(160, 150, |x, _| Rgb([2000 + x as u16 * 100; 3]));
        assert!(tone(&image, &mut r) && r.exposure > 0.);
        assert!(angle(&image, Axis::Both).is_none());
    }
    #[test]
    fn horizontal_and_vertical_tilts() {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let i = Linear::from_fn(380, 280, |x, y| {
                let (u, v) = if axis == Axis::Horizontal {
                    (x, y)
                } else {
                    (y, x)
                };
                Rgb([if v as f32 > 60. + 0.1 * u as f32 {
                    60000
                } else {
                    5000
                }; 3])
            });
            let expected = if axis == Axis::Horizontal {
                -5.71
            } else {
                5.71
            };
            assert!((angle(&i, axis).unwrap() - expected).abs() < 0.6);
            assert!((angle(&i, Axis::Both).unwrap() - expected).abs() < 0.6);
        }
    }
}

#[test]
fn focus_on_edges_only() {
    let img = Linear::from_fn(11, 11, |x, _| {
        image::Rgb([if x < 5 { 1000 } else { 51000 }; 3])
    });
    let r = Recipe::default();
    let edge = gray(&img, 5, 5, &r, Diagnostic::Focus(60));
    assert!(edge.g() > edge.r());
    let flat = gray(&img, 7, 5, &r, Diagnostic::Focus(60));
    assert_eq!(flat.g(), flat.r());
    assert_eq!(
        warning([40, 70, 90], [false; 2], Diagnostic::Green),
        C::from_gray(70)
    );
}
