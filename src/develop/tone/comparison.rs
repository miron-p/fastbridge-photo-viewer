use super::super::{Linear, Recipe, render};

#[test]
fn export_pixel_regression() {
    let (Some(a), Some(b)) = (
        std::env::var_os("GRAINSTRIDE_BEFORE"),
        std::env::var_os("GRAINSTRIDE_AFTER"),
    ) else {
        return;
    };
    let mut total = 0u64;
    let mut samples = 0u64;
    let mut worst = 0.;
    let mut files = 0;
    for file in std::fs::read_dir(a).unwrap() {
        let file = file.unwrap();
        if !file
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg"))
        {
            continue;
        }
        let old = image::open(file.path()).unwrap().into_rgb8();
        let new = image::open(std::path::Path::new(&b).join(file.file_name()))
            .unwrap()
            .into_rgb8();
        assert_eq!(old.dimensions(), new.dimensions());
        let diff: u64 = old
            .as_raw()
            .iter()
            .zip(new.as_raw())
            .map(|(&x, &y)| u64::from(x.abs_diff(y)))
            .sum();
        let mean = diff as f64 / old.as_raw().len() as f64;
        assert!(mean < 0.1, "{:?} RGB error {mean}", file.file_name());
        worst = f64::max(worst, mean);
        samples += old.as_raw().len() as u64;
        total += diff;
        files += 1;
    }
    let detail = std::path::Path::new(&b)
        .join("ARW_Sharpen-edited.jpg")
        .exists();
    assert_eq!(files, if detail { 20 } else { 45 });
    println!(
        "JPEG {files} mean {:.6}, worst image {worst:.6}",
        total as f64 / samples as f64
    );
}

#[test]
fn chroma_preserves_neutrals_and_clamps() {
    for val in [0, 350, 24051, 65535] {
        assert_eq!(super::vibrance([val; 3], 1.), [val; 3]);
    }
    let c = [65535, 0, 3200];
    assert_eq!(super::vibrance(c, 1.), c);
    let muted = super::vibrance([11000, 15000, 23000], -1.);
    assert!(muted[0] <= muted[1] && muted[1] <= muted[2]);
    let legacy: Recipe = serde_json::from_str("{}").unwrap();
    assert!(!legacy.display_chroma);
    assert!(Recipe::default().display_chroma);
}

// Compare patch-averaged RGB changes relative to each renderer's own baseline.
// Independent RAW cropping, profiles and resampling still influence the score.
fn patches(img: &Linear) -> Vec<[f64; 3]> {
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
fn distance(a: &[[f64; 3]], base: &[[f64; 3]], target: &[[f64; 3]], neutral: &[[f64; 3]]) -> f64 {
    let mut err = 0.;
    for i in 0..a.len() {
        for k in 0..3 {
            err += ((a[i][k] - base[i][k]) - (target[i][k] - neutral[i][k])).abs();
        }
    }
    err / (3 * a.len()) as f64
}

#[test]
fn five_families() {
    let Some(dir) = std::env::var_os("GRAINSTRIDE_FIVE").map(std::path::PathBuf::from) else {
        return;
    };
    for ext in ["CR2", "NEF", "ORF", "DNG", "ARW"] {
        let path = dir.join(format!("{ext}_Neutral.{ext}"));
        let src =
            crate::decode::linear_recipe(&path, &Default::default(), Recipe::default()).unwrap();
        // The Sony sample has a 16:9 in-camera crop but LibRaw returns
        // 3:2. Match the reference pixel extent before sampling either
        // set of patches. This assumes a centred, unscaled Adobe crop.
        let dims = image::image_dimensions(dir.join("Adobe085").join(format!("{ext}_Neutral.jpg")))
            .unwrap();
        let margin =
            |raw: u32, reference: u32| raw.saturating_sub(reference) as f32 / (2. * raw as f32);
        let x = margin(src.width(), dims.0);
        let y = margin(src.height(), dims.1);
        let crop = [x, y, x, y];
        let base = render(
            &src,
            Recipe {
                crop,
                ..Default::default()
            },
            1024,
        );
        let jpg = |name: &str| {
            let path = dir.join("Adobe085").join(format!("{ext}_{name}.jpg"));
            let jpg = image::open(path)
                .unwrap()
                .resize_exact(
                    base.width(),
                    base.height(),
                    image::imageops::FilterType::Triangle,
                )
                .into_rgb16();
            patches(&jpg)
        };
        let neutral = jpg("Neutral");
        let baseline = patches(&base);
        let zero = vec![[0.; 3]; baseline.len()];
        println!(
            "RGB {ext} Neutral {:.3}",
            distance(&baseline, &zero, &neutral, &zero)
        );
        for (name, key, value) in [
            ("Exposure", "exposure", 1.),
            ("Contrast", "contrast", 50.),
            ("Highlights", "highlights", -50.),
            ("Shadows", "shadows", 50.),
            ("Blacks", "blacks", 50.),
            ("Whites", "whites", -50.),
            ("Saturation", "saturation", 50.),
            ("Vibrance", "vibrance", 50.),
        ] {
            let target = jpg(name);
            if std::env::var_os("GRAINSTRIDE_PATCH_LOG").is_some() {
                for ((a, b), c) in baseline.iter().zip(&neutral).zip(&target) {
                    println!(
                        "PATCH {ext} {name} {} {} {} {} {} {} {} {} {}",
                        a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]
                    );
                }
            }
            let signal = distance(&neutral, &neutral, &target, &neutral);
            assert!(signal > 0.01, "{ext} {name} has no Adobe effect");
            let compare = |display: bool| {
                let mut recipe: Recipe = serde_json::from_value(
                    serde_json::json!({(key):value,"soft_tone":true,"display_chroma":display}),
                )
                .unwrap();
                recipe.crop = crop;
                let output = patches(&render(&src, recipe, 1024));
                distance(&output, &baseline, &target, &neutral)
            };
            let new = compare(true);
            let old = if matches!(key, "vibrance" | "saturation") {
                compare(false)
            } else {
                new
            };
            println!("RGB {ext} {name} {signal:.3} {old:.3} {new:.3}");
        }
    }
}
