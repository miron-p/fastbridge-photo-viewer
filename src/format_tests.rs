use crate::decode;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixtures(PathBuf);
impl Fixtures {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "grainstride-formats-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn image(&self, name: &str, format: ImageFormat) -> PathBuf {
        let path = self.0.join(name);
        DynamicImage::ImageRgb8(RgbImage::from_fn(12, 8, |x, y| {
            if x < 6 {
                Rgb([220, 30, y as u8 * 8])
            } else {
                Rgb([20, 200, y as u8 * 8])
            }
        }))
        .save_with_format(&path, format)
        .unwrap();
        path
    }
}
impl Drop for Fixtures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn standard_formats_decode_full_and_preview() {
    let fixtures = Fixtures::new();
    for (name, format) in [
        ("photo.JPG", ImageFormat::Jpeg),
        ("photo.tiff", ImageFormat::Tiff),
        ("photo.png", ImageFormat::Png),
        ("photo.webp", ImageFormat::WebP),
    ] {
        let path = fixtures.image(name, format);
        assert!(decode::supported(&path));
        assert!(!decode::raw(&path));
        for preview in [false, true] {
            let image = decode::load(&path, preview).unwrap();
            assert_eq!((image.width(), image.height()), (12, 8), "{name}");
            let rgb = image.to_rgb8();
            assert!(rgb.get_pixel(2, 4)[0] > rgb.get_pixel(2, 4)[1], "{name}");
            assert!(rgb.get_pixel(9, 4)[1] > rgb.get_pixel(9, 4)[0], "{name}");
        }
    }
}

#[test]
fn jpeg_exif_orientation_rotates_pixels_and_dimensions() {
    let fixtures = Fixtures::new();
    let path = fixtures.image("rotated.jpg", ImageFormat::Jpeg);
    let jpeg = std::fs::read(&path).unwrap();
    // APP1 Exif: little-endian TIFF, one SHORT Orientation entry, value 6 (90 degrees clockwise).
    let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut oriented = vec![0xff, 0xd8, 0xff, 0xe1];
    oriented.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    oriented.extend_from_slice(exif);
    oriented.extend_from_slice(&jpeg[2..]);
    std::fs::write(&path, oriented).unwrap();
    #[cfg(windows)]
    {
        let mut source = None;
        let (small, _) = decode::browse(&path, 6, &Default::default(), &mut source).unwrap();
        assert_eq!(source, Some((8, 12)));
        let rgb = small.to_rgb8();
        assert_eq!(rgb.dimensions(), (4, 6));
        assert!(rgb[(2, 0)][0] > rgb[(2, 0)][1]);
        assert!(rgb[(2, 5)][1] > rgb[(2, 5)][0]);
    }
    for preview in [false, true] {
        let image = decode::load(&path, preview).unwrap().to_rgb8();
        assert_eq!(image.dimensions(), (8, 12));
        assert!(image.get_pixel(4, 2)[0] > image.get_pixel(4, 2)[1]);
        assert!(image.get_pixel(4, 9)[1] > image.get_pixel(4, 9)[0]);
    }
}

#[test]
fn subfolders_are_opt_in_and_keep_duplicate_filenames() {
    let root = Fixtures::new();
    for d in ["one", "two", "one/deeper"] {
        let dir = root.0.join(d);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("frame.nef"), b"dummy").unwrap();
    }
    for recursive in [false, true] {
        let pages: Vec<_> = crate::library::scan(root.0.clone(), Default::default(), recursive)
            .iter()
            .collect();
        assert!(pages.last().unwrap().done);
        assert_eq!(pages.iter().map(|p| p.folders.len()).sum::<usize>(), 2);
        assert_eq!(
            pages.iter().map(|p| p.files.len()).sum::<usize>(),
            if recursive { 3 } else { 0 }
        );
    }
}

#[test]
fn invalid_inputs_return_errors() {
    let fixtures = Fixtures::new();
    for (name, bytes) in [
        ("corrupt.jpg", &b"\xff\xd8truncated"[..]),
        ("unsupported.txt", &b"not an image"[..]),
        ("empty.png", &b""[..]),
    ] {
        let path = fixtures.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        for preview in [false, true] {
            assert!(decode::load(&path, preview).is_err(), "{name}");
        }
    }
    assert!(!decode::supported(&fixtures.0.join("unsupported.txt")));
    for preview in [false, true] {
        assert!(decode::load(&fixtures.0.join("missing.png"), preview).is_err());
    }
}

#[test]
#[ignore = "requires setup.ps1 -Samples"]
fn mixed_folder_scan_and_decode() {
    let dir = Fixtures::new();
    let raw = dir.0.join("Nikon D40X.NEF");
    std::fs::copy("samples/Nikon D40X.NEF", &raw).unwrap();
    let jpg = dir.image("00.jpg", ImageFormat::Jpeg);
    dir.image("01.png", ImageFormat::Png);
    dir.image("02.tiff", ImageFormat::Tiff);
    dir.image("03.webp", ImageFormat::WebP);
    let broken = dir.0.join("broken.jpg");
    std::fs::write(&broken, b"invalid").unwrap();
    let child = dir.0.join("nested");
    std::fs::create_dir(&child).unwrap();
    for i in 0..520 {
        std::fs::copy(&jpg, dir.0.join(format!("copy-{i:04}.jpg"))).unwrap();
    }
    let rx = crate::library::scan(raw.clone(), Default::default(), false);
    let first = rx.recv().unwrap();
    assert_eq!(first.target.as_ref(), Some(&raw));
    assert!(!first.done);
    let mut files = first.files;
    let mut folders = first.folders;
    let mut done = false;
    for page in rx {
        files.extend(page.files);
        folders.extend(page.folders);
        done = page.done;
    }
    assert!(done);
    assert_eq!(files.len(), 526);
    assert_eq!(folders, vec![child]);
    for path in files
        .iter()
        .filter(|p| !crate::name(p).starts_with("copy-"))
    {
        let data = std::fs::read(path).unwrap();
        let tile = crate::render(path, false, true, &Default::default());
        if path == &broken {
            assert!(tile.is_err());
            continue;
        }
        let tile = tile.unwrap();
        assert!(tile.thumb.is_some());
        if path == &raw {
            assert!(tile.metadata.contains("D40X"));
            assert!(!tile.metadata.contains(char::from(0)));
            assert!(
                crate::render(path, true, false, &Default::default())
                    .unwrap()
                    .detail
                    .starts_with("RAW ")
            );
        }
        assert_eq!(data, std::fs::read(path).unwrap());
    }
}
#[test]
fn jpeg_dng_fallback_rejects_sensor_tiles_and_bad_offsets() {
    // Construct a small TIFF directory with a single contiguous JPEG strip.
    let folder = Fixtures::new();
    let jpeg = std::fs::read(folder.image("embedded.jpg", ImageFormat::Jpeg)).unwrap();
    let path = folder.0.join("preview.dng");
    for (subtype, offset, valid) in [(1u32, 256u32, true), (0, 256, false), (1, u32::MAX, false)] {
        let tags = [
            (254u16, 4u16, subtype),
            (256, 4, 12),
            (257, 4, 8),
            (258, 3, 8),
            (259, 3, 7),
            (262, 3, 6),
            (273, 4, offset),
            (274, 3, 1),
            (277, 3, 3),
            (278, 4, 8),
            (279, 4, jpeg.len() as u32),
        ];
        let mut data = b"II*\0\x08\0\0\0".to_vec();
        data.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        for (tag, kind, value) in tags {
            data.extend_from_slice(&tag.to_le_bytes());
            data.extend_from_slice(&kind.to_le_bytes());
            data.extend_from_slice(&1u32.to_le_bytes());
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.resize(256, 0);
        data.extend_from_slice(&jpeg);
        std::fs::write(&path, data).unwrap();
        let image = decode::dng_preview(&path, 1024, &mut None);
        assert_eq!(
            image.map(|i| (i.width(), i.height())),
            valid.then_some((12, 8))
        );
    }
}
#[test]
fn automatic_xmp_sidecars_and_embedded_metadata() {
    use crate::{catalog::key, xmp};
    let f = Fixtures::new();
    let jpg = f.0.join("pair.JPG");
    let raw = f.0.join("pair.NEF");
    let side = f.0.join("pair.XMP");
    let xml = |rating: i32| {
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:a="http://ns.adobe.com/xap/1.0/" a:Rating="{rating}" a:Label="Custom"/>"#
        )
    };
    std::fs::write(&side, xml(5)).unwrap();
    std::fs::write(&raw, b"test").unwrap();
    let mut packet = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    packet.extend_from_slice(xml(2).as_bytes());
    let mut bytes = vec![255, 216, 255, 225];
    bytes.extend_from_slice(&((packet.len() + 2) as u16).to_be_bytes());
    bytes.extend(packet);
    bytes.extend([255, 217]);
    std::fs::write(&jpg, &bytes).unwrap();
    let pages: Vec<_> = crate::library::scan(f.0.clone(), Default::default(), false)
        .iter()
        .collect();
    assert_eq!(pages.iter().map(|p| p.sidecars.len()).sum::<usize>(), 1);
    let paths = [jpg.clone(), raw.clone()];
    let check = |sides: &[PathBuf], stars| {
        let job = xmp::start(
            Default::default(),
            &paths,
            sides,
            None,
            Default::default(),
            false,
        );
        let mut rows = crate::catalog::Rows::new();
        loop {
            let out = job
                .rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            rows.extend(out.rows);
            if out.done {
                break;
            }
        }
        assert_eq!(rows[key(&raw)].stars, stars);
        assert_eq!(rows[key(&jpg)].stars, 2);
        assert_eq!(rows[key(&raw)].label, "Custom");
    };
    check(std::slice::from_ref(&side), 5);
    let specific = f.0.join("pair.NEF.xmp");
    std::fs::write(&specific, xml(3)).unwrap();
    check(&[specific, side.clone()], 3);
    assert_eq!(std::fs::read_to_string(side).unwrap(), xml(5));
    assert_eq!(std::fs::read(jpg).unwrap(), bytes);
}
#[test]
fn xmp_preference_is_opt_out_and_reversible() {
    let f = Fixtures::new();
    let path = f.0.join("catalog.sqlite3");
    let enabled = || !path.with_file_name("xmp.disabled").is_file();
    assert!(enabled());
    crate::catalog::set_xmp(&path, false).unwrap();
    assert!(!enabled());
    crate::catalog::set_xmp(&path, true).unwrap();
    assert!(enabled());
}

#[test]
fn mixed_source_discovers_sidecars_in_unsorted_order() {
    let f = Fixtures::new();
    let first = f.0.join("z.raw");
    let second = f.0.join("a.raw");
    std::fs::write(&first, b"test").unwrap();
    std::fs::write(&second, b"test").unwrap();
    let xml = |rating: i32| {
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:a="http://ns.adobe.com/xap/1.0/" a:Rating="{rating}"/>"#
        )
    };
    std::fs::write(f.0.join("z.xmp"), xml(3)).unwrap();
    std::fs::write(f.0.join("z.raw.xmp"), xml(5)).unwrap();
    std::fs::write(f.0.join("a.xmp"), xml(2)).unwrap();
    let job = crate::xmp::start_sources(Default::default(), &[first.clone(), second.clone()], None);
    let mut rows = crate::catalog::Rows::new();
    loop {
        let report = job
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        rows.extend(report.rows);
        if report.done {
            break;
        }
    }
    assert_eq!(rows[crate::catalog::key(&first)].stars, 5);
    assert_eq!(rows[crate::catalog::key(&second)].stars, 2);
}
