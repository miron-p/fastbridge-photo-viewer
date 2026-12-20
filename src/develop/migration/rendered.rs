//! Compare persisted migration results with the existing Camera Raw exports.
use super::*;
use crate::develop::{camera_colour::tests::patches, load, render};
use image::ImageDecoder;

#[test]
fn migrated_rendering() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_RENDER_MIGRATION").map(PathBuf::from) else {
        return;
    };
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        .unwrap();
    let files = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| crate::decode::raw(p))
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 45);
    let mut rows = scan_db(files, &db).unwrap();
    for row in &mut rows {
        row.selected = row.candidate.is_some();
    }
    assert_eq!(apply_db(&rows, &mut db).unwrap(), 40);
    for ext in ["ARW", "CR2", "DNG", "NEF", "ORF"] {
        let mut baseline = Vec::new();
        let mut target = Vec::new();
        for edit in [
            "Neutral",
            "Exposure",
            "Contrast",
            "Highlights",
            "Shadows",
            "Blacks",
            "Whites",
            "Saturation",
            "Vibrance",
        ] {
            let id = format!("{ext}_{edit}");
            let file = root.join(format!("{id}.{ext}"));
            let mut r = load(&db, &file, stamp(&file).unwrap()).unwrap();
            assert_eq!(r == Recipe::default(), edit == "Neutral");
            let mut decoder =
                image::ImageReader::open(root.join("Adobe085").join(format!("{id}.jpg")))
                    .unwrap()
                    .into_decoder()
                    .unwrap();
            let orientation = decoder.orientation().unwrap();
            let mut reference = image::DynamicImage::from_decoder(decoder).unwrap();
            reference.apply_orientation(orientation);
            let src = crate::decode::linear_recipe(&file, &Default::default(), r.clone()).unwrap();
            let margin = |v: u32, d: u32| v.saturating_sub(d) as f32 / (2. * v as f32);
            let x = margin(src.width(), reference.width());
            let y = margin(src.height(), reference.height());
            r.crop = [x, y, x, y];
            let out = render(&src, r, 1024);
            drop(src);
            let a = patches(&out);
            let b = patches(
                &reference
                    .resize_exact(
                        out.width(),
                        out.height(),
                        image::imageops::FilterType::Triangle,
                    )
                    .into_rgb16(),
            );
            assert_eq!(a.len(), b.len());
            assert!(!a.is_empty());
            if edit == "Neutral" {
                baseline = a.clone();
                target = b.clone();
            }
            assert_eq!(baseline.len(), a.len());
            let mut sums = [0.; 4];
            for i in 0..a.len() {
                for k in 0..3 {
                    let change = a[i][k] - baseline[i][k];
                    let goal = b[i][k] - target[i][k];
                    sums[0] += (a[i][k] - b[i][k]).abs();
                    sums[1] += goal.abs();
                    sums[2] += change.abs();
                    sums[3] += (change - goal).abs();
                }
            }
            let [rgb, adobe, gs, error] = sums.map(|v| v / (3 * a.len()) as f64);
            println!("IMPORT_RGB {ext} {edit} {rgb:.3} {adobe:.3} {gs:.3} {error:.3}");
            if edit != "Neutral" {
                assert!(gs > 0.01 && adobe > 0.01, "{id}");
            }
        }
    }
}
