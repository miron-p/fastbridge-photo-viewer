//! Optional comparison at native scale. Measure the effect on fine texture
//! relative to each renderer's own baseline to avoid penalizing misalignment.
use super::*;
use crate::develop::render;
use image::imageops::crop_imm;

fn texture(img: &Linear) -> [f64; 2] {
    let mut sum = [0.; 2];
    let w = img.width() as usize;
    let pixels = img.as_raw().as_chunks::<3>().0;
    for y in 2..img.height() as usize - 2 {
        for x in 2..w - 2 {
            let i = y * w + x;
            let center = components(&pixels[i]);
            let mut residual = center;
            for index in [i - 2, i + 2, i - 2 * w, i + 2 * w] {
                let other = components(&pixels[index]);
                for k in 0..3 {
                    residual[k] -= other[k] * 0.25;
                }
            }
            sum[0] += residual[0].abs() as f64;
            sum[1] += f64::from(residual[1].abs() + residual[2].abs());
        }
    }
    sum
}

fn tiles(img: &Linear, dims: (u32, u32)) -> Vec<Linear> {
    let (w, h) = dims;
    let dx = (img.width() - w) / 2;
    let dy = (img.height() - h) / 2;
    (1..=4)
        .flat_map(|j| {
            (1..=4).map(move |i| {
                crop_imm(img, dx + i * w / 5 - 96, dy + j * h / 5 - 96, 192, 192).to_image()
            })
        })
        .collect()
}

fn measure(images: &[Linear], channel: usize) -> f64 {
    images.iter().map(|img| texture(img)[channel]).sum()
}
#[test]
fn adobe_detail() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_DETAIL").map(std::path::PathBuf::from) else {
        return;
    };
    for ext in ["CR2", "NEF", "ORF", "DNG", "ARW"] {
        let path = root.join(format!("{ext}_Neutral.{ext}"));
        let src = crate::decode::linear(&path, &Default::default()).unwrap();
        let jpg = |name: &str| root.join("Adobe086").join(format!("{ext}_{name}.jpg"));
        let dims = image::image_dimensions(jpg("Neutral")).unwrap();
        let adobe = |name: &str| tiles(&image::open(jpg(name)).unwrap().into_rgb16(), dims);
        let reference = adobe("Neutral");
        let base: Vec<_> = tiles(&src, dims)
            .iter()
            .map(|tile| render(tile, Recipe::default(), 192))
            .collect();
        drop(src);
        for (name, channel) in [("Sharpen", 0), ("Luma", 0), ("Chroma", 1)] {
            let target = measure(&adobe(name), channel) / measure(&reference, channel);
            let score = [false, true].map(|refined_detail| {
                let mut r = Recipe {
                    refined_detail,
                    ..Default::default()
                };
                match name {
                    "Sharpen" => r.sharpening = 80.,
                    "Luma" => r.luminance = 50.,
                    _ => r.chroma = 50.,
                }
                let mut output = base.clone();
                for img in &mut output {
                    apply(img, r.clone(), 1.);
                }
                measure(&output, channel) / measure(&base, channel)
            });
            assert!(target.is_finite() && score.iter().all(|v| v.is_finite()));
            println!(
                "DETAIL {ext} {name} {target:.4} {:.4} {:.4}",
                score[0], score[1]
            );
        }
    }
}
