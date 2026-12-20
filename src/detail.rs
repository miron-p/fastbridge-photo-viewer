//! Edge-preserving denoising followed by two-scale unsharp masking.
//! The input at this stage is display-referred RGB16. Each pass caches only
//! horizontally filtered scanlines still needed by the vertical pass.
use crate::develop::{Linear, Recipe};
#[cfg(test)]
#[path = "detail_comparison.rs"]
mod comparison;

pub fn active(r: Recipe) -> bool {
    r.luminance > 0. || r.chroma > 0. || r.sharpening > 0.
}

pub fn halo(r: Recipe) -> u32 {
    let noise = if r.luminance > 0. || r.chroma > 0. {
        2
    } else {
        0
    };
    noise
        * if r.refined_detail && r.chroma > 0. {
            2
        } else {
            1
        }
        + if r.sharpening > 0. {
            (2. * r.radius.clamp(0.5, 3.)).ceil() as u32
        } else {
            0
        }
}

type Sample = [f32; 3];

fn luma(px: &[u16]) -> f32 {
    0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32
}

fn components(px: &[u16]) -> Sample {
    let y = luma(px);
    [y, px[0] as f32 - y, px[2] as f32 - y]
}

fn rgb([y, red, blue]: Sample) -> [u16; 3] {
    let green = -(0.2126 * red + 0.0722 * blue) / 0.7152;
    [red, green, blue].map(|c| (y + c + 0.5) as u16)
}

// Horizontal source rows are consumed before overwriting any of their pixels.
// Repeat the nearest pixel at the image boundary, including on single-row crops.
fn rows(
    img: &mut Linear,
    radius: usize,
    horizontal: impl Fn(&[u16], &mut [Sample]) + Sync,
    vertical: impl Fn(&[&[Sample]], &mut [u16]) + Sync,
) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let stride = w * 3;
    let span = radius * 2 + 1;
    let pixels: &mut [u16] = img.as_mut();
    let run = |pixels: &mut [u16], before: &[u16], after: &[u16]| {
        let prefix = before.len() / stride;
        let height = pixels.len() / stride;
        let last = prefix + height + after.len() / stride - 1;
        let mut ring = vec![vec![[0.; 3]; w]; span];
        let mut next = 0;
        for row in 0..height {
            let y = prefix + row;
            while next <= (y + radius).min(last) {
                let source = if next < prefix {
                    &before[next * stride..]
                } else if next >= prefix + height {
                    &after[(next - prefix - height) * stride..]
                } else {
                    &pixels[(next - prefix) * stride..]
                };
                horizontal(&source[..stride], &mut ring[next % span]);
                next += 1;
            }
            let mut window = [&[][..]; 13];
            for (i, line) in window[..span].iter_mut().enumerate() {
                *line = &ring[(y + i).saturating_sub(radius).min(last) % span];
            }
            vertical(
                &window[..span],
                &mut pixels[row * stride..(row + 1) * stride],
            );
        }
    };
    // Small previews stay serial. Copy only seam rows before disjoint in-place writes.
    let bands = if w * h < 180_000 {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(5)
            .min(h / 64)
    };
    if bands < 2 {
        run(pixels, &[], &[]);
        return;
    }
    let block = h.div_ceil(bands) * stride;
    let seams: Vec<_> = (block..pixels.len())
        .step_by(block)
        .map(|p| {
            let n = radius * stride;
            (
                pixels[p - n..p].to_vec(),
                pixels[p..(p + n).min(pixels.len())].to_vec(),
            )
        })
        .collect();
    std::thread::scope(|scope| {
        for (i, band) in pixels.chunks_mut(block).enumerate() {
            let before = if i == 0 { &[][..] } else { &seams[i - 1].0[..] };
            if let Some((_, after)) = seams.get(i) {
                let run = &run;
                scope.spawn(move || run(band, before, after));
            } else {
                run(band, before, &[]);
            }
        }
    });
}

struct Noise {
    luma: f32,
    color: f32,
    inv_y: f32,
    inv_c: f32,
    adaptive: bool,
    modern: bool,
}

impl Noise {
    // A compact bilateral approximation. Smooth colour only across similar
    // brightness and hue, preserving isoluminant boundaries as well as edges.
    #[inline]
    fn filter(&self, center: Sample, neighbors: [Sample; 4]) -> Sample {
        let [y, r, b] = center;
        let dark = if self.modern {
            (1. - y / 24576.).clamp(0., 1.)
        } else {
            0.
        };
        let (mut sy, mut sr, mut sb, mut wy, mut wc) = (0., 0., 0., 1., 1.);
        for (i, [a, d, e]) in neighbors.into_iter().enumerate() {
            let (dy, dr, db) = (a - y, d - r, e - b);
            let spatial = if i < 2 { 0.8 } else { 0.35 };
            let ly = dy * dy * self.inv_y;
            let lc = (dr * dr + db * db) * self.inv_c * (1. - 0.55 * dark);
            let a = spatial / (1. + ly * ly);
            let c = spatial / (1. + ly * ly + lc * lc);
            sy += dy * a;
            sr += dr * c;
            sb += db * c;
            wy += a;
            wc += c;
        }
        let tint = (self.color * (1. + 0.5 * dark)).min(1.) / wc;
        // Opposite signs on both sides typically indicate a transition.
        // An isolated impulse has similar neighbours on either side.
        let amount = if self.adaptive {
            let a = neighbors[0][0] - y;
            let b = neighbors[1][0] - y;
            let impulse = (a * b / 4_000_000.).clamp(0., 1.);
            (self.luma * (0.68 + (0.95 + dark * 0.4) * impulse)).min(1.)
        } else {
            self.luma
        };
        [y + sy * (amount / wy), r + sr * tint, b + sb * tint]
    }
}

fn denoise(img: &mut Linear, r: Recipe, scale: f32) {
    let luma = r.luminance * 0.01;
    let color = r.chroma * 0.01;
    let noise = Noise {
        luma: luma * scale.sqrt(),
        color: if r.refined_detail {
            1. - (1. - color * scale.sqrt()).powi(2)
        } else {
            color * scale.sqrt()
        },
        adaptive: r.refined_detail,
        modern: r.process18,
        inv_y: (1600. + 5300. * luma.max(color * 0.45)).powi(-2),
        inv_c: (3000. + 10500. * color).powi(-2),
    };
    rows(
        img,
        2,
        |src, dst| {
            let end = dst.len() - 1;
            let get = |i: usize| components(&src[i * 3..i * 3 + 3]);
            for (x, p) in dst.iter_mut().enumerate() {
                *p = noise.filter(
                    get(x),
                    [
                        get(x.saturating_sub(1)),
                        get((x + 1).min(end)),
                        get(x.saturating_sub(2)),
                        get((x + 2).min(end)),
                    ],
                );
            }
        },
        |lines, dst| {
            for (x, out) in dst.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let value = noise.filter(
                    lines[2][x],
                    [lines[1][x], lines[3][x], lines[0][x], lines[4][x]],
                );
                out.copy_from_slice(&rgb(value));
            }
        },
    );
}

pub fn edge_weight(gradient: f32, threshold: f32) -> f32 {
    if threshold <= 0. {
        return 1.;
    }
    let t = ((gradient - threshold * 0.5) / threshold).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn sharpen(img: &mut Linear, r: Recipe, scale: f32) {
    let sigma = (r.radius * scale).clamp(0.5, 3.);
    let radius = (2. * sigma).ceil() as usize;
    let mut kernel = [0.; 7];
    let weights = &mut kernel[..=radius];
    let mut sum = 1.;
    weights[0] = 1.;
    for (i, k) in weights.iter_mut().enumerate().skip(1) {
        *k = (-0.5 * (i as f32 / sigma).powi(2)).exp();
        sum += 2. * *k;
    }
    for k in weights.iter_mut() {
        *k /= sum;
    }
    let amount = r.sharpening * 0.01 * scale.sqrt();
    let threshold = r.masking * 80.;
    let detail = r.detail * 0.01;
    rows(
        img,
        radius,
        |src, dst| {
            let last = dst.len() - 1;
            let get = |i: usize| luma(&src[i * 3..i * 3 + 3]);
            for (x, line) in dst.iter_mut().enumerate() {
                let y = get(x);
                let mut blur = y * weights[0];
                for (i, k) in weights.iter().enumerate().skip(1) {
                    blur += k * (get(x.saturating_sub(i)) + get((x + i).min(last)));
                }
                *line = [y, blur, get(x.saturating_sub(1)) + get((x + 1).min(last))];
            }
        },
        |lines, dst| {
            let mid = lines[radius];
            for (x, out) in dst.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let [y, horizontal, neighbors] = mid[x];
                let mut blur = horizontal * weights[0];
                for (i, k) in weights.iter().enumerate().skip(1) {
                    blur += k * (lines[radius - i][x][1] + lines[radius + i][x][1]);
                }
                let up = lines[radius - 1][x][0];
                let down = lines[radius + 1][x][0];
                let fine = y - (neighbors + up + down) * 0.25;
                let left = mid[x.saturating_sub(1)][0];
                let right = mid[(x + 1).min(mid.len() - 1)][0];
                let gradient = (left - right).abs().max((up - down).abs());
                let mask = edge_weight(gradient, threshold);
                let mut delta = amount * mask * ((y - blur) + detail * fine);
                if r.refined_detail {
                    // Increase microcontrast while limiting halos on large steps.
                    delta *= 1. + 1.85 / (1. + (delta / 4600.).powi(2));
                    delta = delta.clamp(-y * 0.9, (65535. - y) * 0.9);
                }
                if r.process18 {
                    let span =
                        left.max(right).max(up).max(down) - left.min(right).min(up).min(down);
                    let cap = 450. + 0.13 * span;
                    delta = delta.clamp(-cap, cap);
                }
                for v in out {
                    *v = (*v as f32 + delta + 0.5) as u16;
                }
            }
        },
    );
}

pub fn apply(img: &mut Linear, r: Recipe, scale: f32) {
    if !active(r.clone()) || img.width() == 0 || img.height() == 0 {
        return;
    }
    let scale = scale.clamp(0., 1.);
    if r.luminance > 0. || r.chroma > 0. {
        denoise(img, r.clone(), scale);
        if r.refined_detail && r.chroma > 0. {
            denoise(
                img,
                Recipe {
                    luminance: 0.,
                    chroma: r.chroma * 0.65,
                    ..r.clone()
                },
                scale,
            );
        }
    }
    if r.sharpening > 0. {
        sharpen(img, r, scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, imageops::crop_imm};
    fn all() -> Recipe {
        Recipe {
            luminance: 80.,
            chroma: 90.,
            sharpening: 65.,
            radius: 3.,
            masking: 5.,
            detail: 40.,
            ..Default::default()
        }
    }

    #[test]
    fn neutral_and_flat_fields_are_exact() {
        let mut img = Linear::from_fn(11, 7, |x, y| {
            Rgb([(x * 1837) as u16, (y * 6201) as u16, 1304])
        });
        let original = img.clone();
        let r = Recipe::default();
        assert_eq!(halo(r.clone()), 0);
        apply(&mut img, r, 1.);
        assert_eq!(img, original);
        for size in [(1, 1), (3, 1), (1, 4), (48, 24)] {
            let mut field = Linear::from_pixel(size.0, size.1, Rgb([55234, 28764, 2345]));
            let original = field.clone();
            apply(&mut field, all(), 1.);
            assert_eq!(field, original);
        }
    }

    #[test]
    fn noise_controls_reduce_variation_and_keep_edges() {
        let mut luminance = Linear::from_fn(24, 16, |x, y| {
            let base = if x < 12 { 15000 } else { 50000 };
            Rgb([base + ((x + y) % 2) as u16 * 1700; 3])
        });
        apply(
            &mut luminance,
            Recipe {
                luminance: 100.,
                ..Default::default()
            },
            1.,
        );
        let at = |x| luminance[(x, 7)][0];
        assert!(at(4).abs_diff(at(5)) < 300);
        assert!(at(11) < 17000 && at(12) > 49000);
        let mut color = Linear::from_fn(12, 12, |x, y| {
            if (x + y) % 2 == 0 {
                Rgb([32000, 30000, 28000])
            } else {
                Rgb([28000, 30000, 32000])
            }
        });
        apply(
            &mut color,
            Recipe {
                chroma: 100.,
                ..Default::default()
            },
            1.,
        );
        let p = color[(5, 5)];
        assert!(p[0].abs_diff(p[2]) < 1000);
        assert!((luma(&p.0) - 30280.).abs() < 2.);
    }

    #[test]
    fn sharpening_increases_edge_contrast_mask_spares_texture() {
        let source = Linear::from_fn(30, 18, |x, y| {
            Rgb([if x < 15 {
                18000 + ((x + y) % 2) as u16 * 150
            } else {
                44000
            }; 3])
        });
        let mut img = source.clone();
        let mut r = Recipe {
            radius: 1.2,
            sharpening: 50.,
            detail: 40.,
            ..Default::default()
        };
        apply(&mut img, r.clone(), 1.);
        assert!(img[(14, 5)][0] < 18000 && img[(15, 5)][0] > 44000);
        assert_ne!(img[(6, 6)], source[(6, 6)]);
        r.masking = 100.;
        let mut masked = source.clone();
        apply(&mut masked, r, 1.);
        assert_eq!(masked[(6, 6)], source[(6, 6)]);
        assert_eq!(masked[(14, 5)], img[(14, 5)]);
    }

    #[test]
    fn tile_matches_full_frame() {
        let mut img = Linear::from_fn(85, 62, |x, y| {
            Rgb([
                ((x * 913 + y * 27) % 65536) as u16,
                (y * 934) as u16,
                (x * y * 53) as u16,
            ])
        });
        let r = all();
        let h = halo(r.clone());
        assert_eq!(h, 10);
        assert_eq!(
            halo(Recipe {
                refined_detail: false,
                ..r.clone()
            }),
            8
        );
        let mut tile = crop_imm(&img, 22 - h, 19 - h, 31 + 2 * h, 25 + 2 * h).to_image();
        apply(&mut img, r.clone(), 1.);
        apply(&mut tile, r, 1.);
        assert_eq!(
            crop_imm(&img, 22, 19, 31, 25).to_image(),
            crop_imm(&tile, h, h, 31, 25).to_image()
        );
    }
}
