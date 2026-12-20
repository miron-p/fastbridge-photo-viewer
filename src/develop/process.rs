//! Optional post-decode processing. Input is linear RGB, not sensor mosaics.
use super::Linear;

// Estimate channel ratios only where a bright, unsaturated anchor survives.
// Require agreement from multiple neighbours. Never colourize a blown white.
#[inline]
pub(super) fn recover(src: &Linear, x: u32, y: u32, c: [f32; 3]) -> [f32; 3] {
    if c[0].max(c[1]).max(c[2]) < 64500. {
        return c;
    }
    let Some(j) = (0..3)
        .filter(|&i| (2048.0..63000.0).contains(&c[i]))
        .max_by_key(|&i| c[i] as u16)
    else {
        return c;
    };
    let mut out = c;
    for i in 0..3 {
        if c[i] < 64500. {
            continue;
        }
        let mut ratios = [0f32; 8];
        let mut n = 0;
        for (dx, dy) in [
            (0, 1),
            (0, -1),
            (1, 0),
            (-1, 0),
            (2, 0),
            (-2, 0),
            (0, 2),
            (0, -2),
        ] {
            let (Some(a), Some(b)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
                continue;
            };
            if a >= src.width() || b >= src.height() {
                continue;
            }
            let p = src[(a, b)];
            let anchor = p[j] as f32;
            if p[i] < 64500 && anchor > c[j] * 0.55 && anchor < 63000. {
                ratios[n] = p[i] as f32 / anchor;
                n += 1;
            }
        }
        if n < 3 {
            continue;
        }
        ratios[..n].sort_unstable_by(f32::total_cmp);
        let mid = ratios[n / 2];
        if ratios[3 * n / 4] - ratios[n / 4] < mid * 0.15 {
            out[i] += (mid * c[j] - c[i]).clamp(0., 32768.) * ((c[i] - 64500.) / 1035.);
        }
    }
    out
}

// Common gain avoids clipping the strongest channel independently.
pub(super) fn shoulder(c: [f32; 3]) -> [f32; 3] {
    let peak = c[0].max(c[1]).max(c[2]);
    if peak <= 0.8 {
        return c;
    }
    let d = peak - 0.8;
    let gain = (0.8 + d / (1. + 5. * d)) / peak;
    c.map(|v| v * gain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decode,
        develop::{Recipe, native_tile, render},
    };
    use image::Rgb;
    #[test]
    fn highlight_anchors_and_soft_knee() {
        let src = Linear::from_pixel(5, 5, Rgb([60000, 30000, 20000]));
        assert_eq!(recover(&src, 2, 2, [65535.; 3]), [65535.; 3]);
        assert_eq!(
            recover(&src, 2, 2, [65535., 40000., 25600.]),
            [80000., 40000., 25600.]
        );
        let mut last = -1.;
        for i in 0..=2000 {
            let f = i as f32 / 1000.;
            let [r, g, _] = shoulder([f, f * 0.5, 0.]);
            assert!(r > last && r <= 1. && g == r * 0.5);
            last = r;
        }
    }
    #[test]
    fn reference_chart() {
        // Digital sRGB reference patches. Quantization error near black is
        // larger than in the midtones because the source is linear 16-bit.
        let steps = [0u8, 12, 48, 96, 180, 255];
        let linear = |i: u8| {
            let v = i as f64 / 255.;
            (65535.
                * if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                })
            .round() as u16
        };
        let at = |x: u32, y: u32| {
            [
                steps[x as usize % 6],
                steps[x as usize / 6],
                steps[y as usize],
            ]
        };
        let src = Linear::from_fn(36, 6, |x, y| Rgb(at(x, y).map(linear)));
        let out = render(&src, Recipe::default(), 36);
        let mut worst = 0;
        for (x, y, p) in out.enumerate_pixels() {
            for (actual, expected) in p.0.into_iter().zip(at(x, y)) {
                worst = worst.max(actual.abs_diff(expected as u16 * 257));
            }
        }
        eprintln!("216-patch maximum channel error {worst}/65535");
        assert!(worst <= 7);
    }

    #[test]
    fn floating_gamut_patch_round_trip() {
        // Linear sRGB to linear Display P3 (D65). Exercise extended values
        // on small patches before deciding whether to change the working space.
        let matrix = [
            [0.8225929, 0.177534, 0.],
            [0.0331995, 0.9667835, 0.],
            [0.0170853, 0.0723957, 0.9103015],
        ];
        let inverse = [
            [1.224745, -0.224904, 0.],
            [-0.042058, 1.042081, 0.],
            [-0.019642, -0.078655, 1.098537],
        ];
        let apply = |m: [[f32; 3]; 3], c: [f32; 3]| {
            m.map(|row| row[0] * c[0] + row[1] * c[1] + row[2] * c[2])
        };
        for c in [
            [1.25, 0., 0.],
            [-0.04, 1., 0.],
            [0.25, 0.25, 0.25],
            [0., 0., 1.5],
        ] {
            let back = apply(inverse, apply(matrix, c));
            for k in 0..3 {
                assert!((back[k] - c[k]).abs() < 0.0001)
            }
        }
    }
    #[test]
    fn synthetic_illumination_ramps_native_agree() {
        for light in [[1., 1., 1.], [1.7, 1., 0.5], [0.7, 1., 1.35], [3., 2., 1.]] {
            let src = Linear::from_fn(160, 80, |x, y| {
                Rgb(light.map(|v| (v * x as f32 * 420. + y as f32) as u16))
            });
            let r = Recipe {
                recover: true,
                sharpening: 45.,
                chroma: 33.,
                luminance: 25.,
                ..Default::default()
            };
            let full = render(&src, r.clone(), u32::MAX);
            let tile = native_tile(&src, r, [48, 12, 100, 56]);
            for (x, y, p) in tile.enumerate_pixels() {
                assert_eq!(p, &full[(x + 48, y + 12)])
            }
        }
    }
    #[test]
    #[ignore = "local public camera fixtures"]
    fn seven_family_sheet() {
        use std::path::Path;
        let mut paths = decode::files(Path::new("samples")).unwrap_or_default();
        paths.sort();
        paths.extend(["target/more-raw/sample.raf", "target/more-raw/sample.x3f"].map(Into::into));
        if paths.len() != 7 || paths.iter().any(|p| !p.is_file()) {
            eprintln!("Missing comparison fixtures");
            return;
        }
        let mut sheet = image::RgbImage::new(720, 1120);
        for (row, path) in paths.iter().enumerate() {
            let base = Recipe::default();
            let src = decode::linear_recipe(path, &Default::default(), base.clone()).unwrap();
            let modern = Recipe {
                recover: true,
                exposure: 0.35,
                shadows: 18.,
                highlights: -24.,
                chroma: 45.,
                luminance: 20.,
                sharpening: 42.,
                ..base.clone()
            };
            let old = Recipe {
                process18: false,
                ..modern.clone()
            };
            let mut stats = vec![];
            for (i, r) in [base, old, modern].into_iter().enumerate() {
                let img = render(&src, r, 640);
                let n = img.as_raw().len();
                let sum: u64 = img.as_raw().iter().map(|&v| v as u64).sum();
                assert!(sum > 0 && sum < n as u64 * 65535);
                stats.push((
                    sum / n as u64,
                    img.as_raw().iter().filter(|&&v| v == 65535).count(),
                ));
                let t = image::DynamicImage::ImageRgb16(img)
                    .thumbnail(240, 160)
                    .to_rgb8();
                image::imageops::replace(&mut sheet, &t, i as i64 * 240, row as i64 * 160);
            }
            eprintln!("{:?} {:?}", path.file_name(), stats);
        }
        sheet.save("target/seven18.png").unwrap();
    }
}
