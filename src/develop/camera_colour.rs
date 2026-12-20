//! Camera Color uses the RAW decoder's camera matrix, as-shot white balance,
//! and a neutral-preserving photographic curve. A sparse meter varies midtone
//! strength smoothly, before any crop or edit. Work in linear light between stages.
use std::sync::OnceLock;

fn curve() -> &'static [u16] {
    static LUT: OnceLock<Vec<u16>> = OnceLock::new();
    LUT.get_or_init(|| {
        super::transfer()
            .iter()
            .map(|&v| {
                let x = v as f32 / 65535.;
                // Mild toe below 14% display grey, then lift the midtones and
                // smoothly approach white. Keep the derivative positive at 1.
                let y = x + 1.12 * x * (1. - x) * (x - 0.14);
                let linear = if y <= 0.04045 {
                    y / 12.92
                } else {
                    ((y + 0.055) / 1.055).powf(2.4)
                };
                (linear * 65535.).round() as u16
            })
            .collect()
    })
}
fn meter(samples: &[u16]) -> f32 {
    let mut histogram = [0usize; 256];
    let map = curve();
    let display = super::transfer();
    let mut n = 0;
    // Sample at most 16k pixels regardless of sensor size. Meter display
    // luma so that a few specular highlights cannot drive the exposure.
    let step = (samples.len() / 3).div_ceil(16384).max(1);
    for rgb in samples.as_chunks::<3>().0.iter().step_by(step) {
        let c = |i: usize| display[map[rgb[i] as usize] as usize] as usize;
        histogram[(54 * c(0) + 183 * c(1) + 19 * c(2)) >> 16] += 1;
        n += 1;
    }
    let mut count = 0;
    for (level, hits) in histogram.into_iter().enumerate() {
        count += hits;
        if count > n / 2 {
            return level as f32;
        }
    }
    128.
}

fn adjusted(level: f32, baseline_ev: f32) -> Vec<u16> {
    // Apply the camera's reference exposure once, independently of the
    // photographer's Exposure slider. Roll off smoothly toward sensor white.
    let gain = baseline_ev.exp2();
    // Limit compensation in very dark scenes to retain intentional low key.
    // Broad plateau across normal exposures avoids compensating away
    // intentional changes in a series. Ease out for brighter frames.
    let lift = ((133. - level) * 0.72).clamp(0., 33.) * (level / 42.).min(1.);
    let toe = 10.;
    let display = super::transfer();
    curve()
        .iter()
        .map(|&v| {
            let x = display[v as usize] as f32 / 65535.;
            let z = 1. - x;
            let y = x + (lift * 16. * x * x * z * z - toe * 8. * x * z.powi(5)) / 255.;
            let linear = if y <= 0.04045 {
                y / 12.92
            } else {
                ((y + 0.055) / 1.055).powf(2.4)
            };
            let scaled = linear * gain / (1. + linear * (gain - 1.));
            (scaled * 65535.).round() as u16
        })
        .collect()
}

pub(crate) fn apply(
    samples: &mut [u16],
    baseline_ev: f32,
    cancel: &crate::speed::Cancel,
) -> Result<(), String> {
    #[cfg(test)]
    if tests::UNMAPPED.get() {
        return Ok(());
    }
    let map = adjusted(meter(samples), baseline_ev);
    for block in samples.chunks_mut(65536) {
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        for v in block {
            *v = map[*v as usize]
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    thread_local!(pub(super) static UNMAPPED: std::cell::Cell<bool> = const {std::cell::Cell::new(false)});
    use super::*;
    use crate::{
        decode,
        develop::{Linear, Recipe, render},
    };

    #[test]
    fn metering_and_neutrality() {
        assert_eq!(meter(&[0; 24]), 0.);
        assert_eq!(meter(&[65535; 24]), 255.);
        for level in [0., 50., 100., 160., 255.] {
            let map = adjusted(level, 0.);
            assert_eq!(map[0], 0);
            assert_eq!(map[65535], 65535);
            assert!(map.windows(2).all(|p| p[0] <= p[1]));
        }
    }
    #[test]
    fn camera_exposure_keeps_white_and_black() {
        let base = adjusted(100., 0.);
        for ev in [-4., -0.5, 0.5, 4.] {
            let lut = adjusted(100., ev);
            assert_eq!((lut[0], lut[65535]), (0, 65535));
            assert_eq!(lut[10000] > base[10000], ev > 0.);
            assert!(lut.is_sorted());
        }
    }
    #[test]
    fn monotone_and_portable() {
        let map = curve();
        assert_eq!(map[0], 0);
        assert_eq!(map[65535], 65535);
        assert!(map.windows(2).all(|p| p[0] <= p[1]));
        let recipe = Recipe::default();
        assert!(recipe.camera_colour && recipe.refined_detail);
        assert_eq!(
            serde_json::from_slice::<Recipe>(&serde_json::to_vec(&recipe).unwrap()).unwrap(),
            recipe
        );
        let old: Recipe = serde_json::from_str("{}").unwrap();
        assert!(!old.camera_colour && !old.refined_detail);
        assert!(
            old.clone()
                .merge(recipe.clone(), [false, true, false, false, false, false])
                .camera_colour
        );
        assert!(
            old.merge(recipe, [false, false, false, false, true, false])
                .refined_detail
        );
    }

    pub(in crate::develop) fn patches(img: &Linear) -> Vec<[f64; 3]> {
        let mut result = Vec::new();
        for y in (16..img.height() - 16).step_by(32) {
            for x in (16..img.width() - 16).step_by(32) {
                let mut rgb = [0u32; 3];
                for j in y - 12..y + 12 {
                    for i in x - 12..x + 12 {
                        for (dst, v) in rgb.iter_mut().zip(img[(i, j)].0) {
                            *dst += v as u32;
                        }
                    }
                }
                result.push(rgb.map(|v| v as f64 / (576. * 257.)));
            }
        }
        result
    }
    #[test]
    fn scene_comparison() {
        let Some(dir) = std::env::var_os("GRAINSTRIDE_COLOUR087").map(std::path::PathBuf::from)
        else {
            return;
        };
        let subset = std::env::var("GRAINSTRIDE_SPLIT").unwrap_or_default();
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p.is_file() && decode::raw(p))
            .collect();
        paths.sort();
        let mut checked = 0;
        for path in paths {
            let id = path.file_stem().unwrap().to_string_lossy();
            if let Ok(filter) = std::env::var("GRAINSTRIDE_FAMILY")
                && !id.starts_with(&filter)
            {
                continue;
            }
            let split = match id.rsplit('_').next().unwrap().parse::<usize>() {
                Ok(i) if i % 2 == 0 => "holdout",
                _ => "tune",
            };
            if !subset.is_empty() && split != subset {
                continue;
            }
            let jpg = dir.join("Adobe087").join(format!("{id}.jpg"));
            // Bridge may preserve an EXIF orientation instead of rotating
            // JPEG pixels. LibRaw already orients the sensor output.
            use image::ImageDecoder;
            let mut decoder = image::ImageReader::open(&jpg)
                .unwrap()
                .into_decoder()
                .unwrap();
            let rotation = decoder.orientation().unwrap();
            let mut reference = image::DynamicImage::from_decoder(decoder).unwrap();
            reference.apply_orientation(rotation);
            let (w, h) = (reference.width(), reference.height());
            // Decode once with the same camera matrix and WB for both passes.
            UNMAPPED.set(true);
            let raw = decode::linear_recipe(&path, &Default::default(), Recipe::default());
            UNMAPPED.set(false);
            let raw = match raw {
                Ok(raw) => raw,
                Err(e) => {
                    println!("UNAVAILABLE {id} {e}");
                    continue;
                }
            };
            let level = meter(raw.as_raw());
            let margin = |v: u32, d: u32| v.saturating_sub(d) as f32 / (2. * v as f32);
            let x = margin(raw.width(), w);
            let y = margin(raw.height(), h);
            let recipe = Recipe {
                crop: [x, y, x, y],
                ..Default::default()
            };
            let mut target = Vec::new();
            // Compare the historic transform with a real production decode.
            // Rendered LinearRaw does not follow the sensor tone path.
            let mut original = Some(raw);
            let scores = [true, false].map(|old| {
                let src = if old {
                    let mut raw = original.take().unwrap();
                    let map = curve();
                    for v in raw.as_mut() {
                        *v = map[*v as usize];
                    }
                    raw
                } else {
                    decode::linear_recipe(&path, &Default::default(), recipe.clone()).unwrap()
                };
                let img = render(&src, recipe.clone(), 1024);
                drop(src);
                if target.is_empty() {
                    target = patches(
                        &reference
                            .resize_exact(
                                img.width(),
                                img.height(),
                                image::imageops::FilterType::Triangle,
                            )
                            .into_rgb16(),
                    );
                }
                let data = patches(&img);
                assert_eq!(data.len(), target.len());
                assert!(!data.is_empty());
                if split == "tune" && old {
                    // Report signed residuals per tone band, using each
                    // channel of the matched patch pairs on the 0–255 scale.
                    let mut bands = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
                    for (&a, &b) in data.iter().flatten().zip(target.iter().flatten()) {
                        bands[(a / 64.) as usize].push(b - a);
                    }
                    let bias = bands.map(|mut bin| {
                        bin.sort_unstable_by(f64::total_cmp);
                        bin.get(bin.len() / 2).copied().unwrap_or(f64::NAN).round()
                    });
                    println!("BANDS {id} {bias:?}");
                }
                let mae = data
                    .iter()
                    .flatten()
                    .zip(target.iter().flatten())
                    .map(|(a, b)| (a - b).abs())
                    .sum::<f64>()
                    / (target.len() * 3) as f64;
                let chroma = data
                    .iter()
                    .zip(&target)
                    .map(|(a, b)| {
                        let [r, g, b] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                        ((r - y).abs() + (b - y).abs()) * 0.5
                    })
                    .sum::<f64>()
                    / target.len() as f64;
                (mae, chroma)
            });
            println!(
                "SCENE {id} {split} {level} {:.3} {:.3} {:.3} {:.3}",
                scores[0].0, scores[1].0, scores[0].1, scores[1].1
            );
            checked += 1;
        }
        assert!(checked > 0);
    }
    #[test]
    fn adobe_neutral() {
        let Some(dir) = std::env::var_os("GRAINSTRIDE_FIVE").map(std::path::PathBuf::from) else {
            return;
        };
        for ext in ["CR2", "NEF", "ORF", "DNG", "ARW"] {
            let path = dir.join(format!("{ext}_Neutral.{ext}"));
            let jpg = dir.join(format!("Adobe085/{ext}_Neutral.jpg"));
            let dims = image::image_dimensions(&jpg).unwrap();
            let mut target = Vec::new();
            let errors = [false, true].map(|camera_colour| {
                let r = Recipe {
                    camera_colour,
                    ..Default::default()
                };
                let src = decode::linear_recipe(&path, &Default::default(), r.clone()).unwrap();
                let margin = |v: u32, d: u32| v.saturating_sub(d) as f32 / (2. * v as f32);
                let x = margin(src.width(), dims.0);
                let y = margin(src.height(), dims.1);
                let img = render(
                    &src,
                    Recipe {
                        crop: [x, y, x, y],
                        ..r
                    },
                    1024,
                );
                drop(src);
                if target.is_empty() {
                    target = patches(
                        &image::open(&jpg)
                            .unwrap()
                            .resize_exact(
                                img.width(),
                                img.height(),
                                image::imageops::FilterType::Triangle,
                            )
                            .into_rgb16(),
                    );
                }
                let data = patches(&img);
                assert_eq!(data.len(), target.len());
                data.iter()
                    .flatten()
                    .zip(target.iter().flatten())
                    .map(|(a, b)| (a - b).abs())
                    .sum::<f64>()
                    / (target.len() * 3) as f64
            });
            println!(
                "CameraColor {ext} standard {:.3} camera {:.3}",
                errors[0], errors[1]
            );
        }
    }
}
