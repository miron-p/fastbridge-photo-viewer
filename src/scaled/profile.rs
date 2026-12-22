//! Compare the actual Browse scaler with the nearest native JPEG decode.
//! The native pass is a timing reference only. Its output size differs.
use super::*;
use std::time::Instant;
use windows::core::Interface;

#[test]
#[ignore = "requires the five public RAW fixtures and Windows Imaging Component"]
fn preview_stage_timings() {
    for file in [
        "Canon EOS 350D.CR2",
        "Nikon D40X.NEF",
        "Olympus E-P3.ORF",
        "Pentax K-7.DNG",
        "Sony ILCE-7SM2.ARW",
    ] {
        let path = std::path::Path::new("samples").join(file);
        let mut results = [const { Vec::new() }; 4];
        let mut dims = (0, 0);
        let mut native = (0, 0);
        let mut reference = None;
        for round in 0..12 {
            let start = Instant::now();
            let bytes = crate::decode::profile_thumbnail(&path);
            let extract = start.elapsed();
            let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
                .with_guessed_format()
                .unwrap();
            let (w, h) = reader.into_dimensions().unwrap();
            dims = (w, h);
            let start = Instant::now();
            let scaled = jpeg(&bytes, w, h, 1024).unwrap();
            let scale = start.elapsed();
            assert_eq!(scaled.width().max(scaled.height()), 1024);
            let start = Instant::now();
            with_frame(&bytes, w, h, |_, frame| unsafe {
                let transform: IWICBitmapSourceTransform = frame.cast().ok()?;
                let (mut width, mut height) = (scaled.width(), scaled.height());
                transform.GetClosestSize(&mut width, &mut height).ok()?;
                native = (width, height);
                let mut format = GUID_WICPixelFormat24bppBGR;
                transform.GetClosestPixelFormat(&mut format).ok()?;
                assert_eq!(format, GUID_WICPixelFormat24bppBGR);
                let mut pixels = image::RgbImage::new(width, height);
                transform
                    .CopyPixels(
                        null(),
                        width,
                        height,
                        &format,
                        WICBitmapTransformRotate0,
                        width * 3,
                        pixels.as_mut(),
                    )
                    .ok()?;
                Some(DynamicImage::ImageRgb8(pixels))
            })
            .unwrap();
            let decode = start.elapsed();
            let start = Instant::now();
            let (photo, _) =
                crate::decode::browse(&path, 1024, &Default::default(), &mut None).unwrap();
            let browse = start.elapsed();
            assert_eq!(photo.width().max(photo.height()), 1024);
            if let Some(first) = &reference {
                assert!(
                    first == &photo,
                    "Preview pixels changed on {file} round {round}"
                );
            } else {
                reference = Some(photo);
            }
            if round > 0 {
                for (series, value) in results.iter_mut().zip([extract, decode, scale, browse]) {
                    series.push(value.as_micros());
                }
            }
        }
        let medians = results.map(|mut times| {
            times.sort_unstable();
            times[5]
        });
        println!(
            "{file} {dims:?} native {native:?} median us [extract, native, scaled, browse] {medians:?}"
        );
    }
}
