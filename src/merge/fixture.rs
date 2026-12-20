//! Run both merge paths end to end using only bundled RAW image content.
use super::*;
use std::fs;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("grainstride-merge-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        for name in [
            "middle.png",
            "dark.png",
            "light.png",
            "right.png",
            "hdr.tif",
            "pano.tif",
        ] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}
#[test]
fn raw_scene_bracket_and_panorama() {
    let tmp = Scratch::new();
    let token = speed::Cancel::default();
    let settings = Settings {
        edge: 480,
        ..Default::default()
    };
    let raw = load(Path::new("samples/Canon EOS 350D.CR2"), settings, &token).unwrap();
    let lut = develop::transfer();
    let frame = |name: &str, dx: u32, dy: u32, gain: f32| {
        let p = tmp.0.join(name);
        let image = Linear::from_fn(320, 192, |x, y| {
            Rgb(raw[(x + dx, y + dy)]
                .0
                .map(|v| lut[(v as f32 * gain).round().min(65535.) as usize]))
        });
        image.save(&p).unwrap();
        p
    };
    let middle = frame("middle.png", 16, 48, 1.);
    let dark = frame("dark.png", 24, 52, 0.5);
    let light = frame("light.png", 8, 44, 2.);
    let right = frame("right.png", 144, 56, 1.);
    let paths = [middle.clone(), dark, light];
    let merged = process(&paths, settings, &token).unwrap();
    let mut disk = bracket::disk_test(&paths, settings, &token).unwrap();
    for v in disk.as_mut() {
        *v = lut[*v as usize];
    }
    assert!(disk == merged);
    assert_eq!(merged.dimensions(), (304, 184));
    let pano = process(
        &[middle, right],
        Settings {
            mode: Mode::Panorama,
            ..settings
        },
        &token,
    )
    .unwrap();
    assert_eq!(pano.dimensions(), (448, 184));
    // The overlap is identical scene content. A one-pixel error would be visible at seams.
    let mut error = 0_u64;
    for (x, y, p) in pano.enumerate_pixels() {
        for (v, w) in p.0.into_iter().zip(raw[(x + 16, y + 56)].0) {
            error += u64::from(v.abs_diff(lut[w as usize]));
        }
    }
    let mean = error as f64 / pano.as_raw().len() as f64;
    assert!(
        mean < 8.,
        "Panorama mean absolute channel error {mean}/65535"
    );
    for (name, img) in [("hdr.tif", merged), ("pano.tif", pano)] {
        let p = tmp.0.join(name);
        let save = || {
            develop::export_tagged(
                &p,
                &img,
                crate::colour::Space::Srgb,
                300,
                &Default::default(),
            )
        };
        save().unwrap();
        assert!(save().is_err());
        let reopened = image::open(&p).unwrap();
        assert_eq!(reopened.color(), image::ColorType::Rgb16);
        assert!(reopened.into_rgb16() == img);
    }
}

#[test]
fn full_width_and_striped_export() {
    let tmp = Scratch::new();
    let token = speed::Cancel::default();
    let settings = Settings {
        full: true,
        align: false,
        ..Default::default()
    };
    assert!(size_guard(10_000, 8_000, settings).is_err());
    assert!(size_guard(10_000, 8_000, Settings::default()).is_ok());
    let file = tmp.0.join("middle.png");
    let image = Linear::from_fn(4128, 136, |x, y| Rgb([(3000 + x + 17 * y) as u16; 3]));
    image.save(&file).unwrap();
    let paths = [file.clone(), file.clone(), file];
    let a = bracket::disk_test(&paths, settings, &token).unwrap();
    assert_eq!(a.dimensions(), (4128, 136));
    assert!(a == bracket::hdr(&paths, settings, &token).unwrap());
    let output = tmp.0.join("hdr.tif");
    let result = process(&paths, settings, &token).unwrap();
    develop::export_tagged(
        &output,
        &result,
        crate::colour::Space::Srgb,
        300,
        &Default::default(),
    )
    .unwrap();
    assert!(image::open(output).unwrap().into_rgb16() == result);
    speed::stop(&token);
    assert!(process(&paths, settings, &token).is_err());
}
