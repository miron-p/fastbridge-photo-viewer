//! Adobe lossy LinearRaw. Only accept three-channel images whose D50 matrix
//! describes sRGB primaries. Never interpret a reduced preview as sensor data.
use crate::{develop::Linear, speed};
use image::{DynamicImage, ImageDecoder, metadata::Orientation};
use std::io::{BufReader, Read, Seek, SeekFrom};
use tiff::{
    decoder::Decoder,
    tags::{IfdPointer, Tag},
};

fn srgb(matrix: &[i32]) -> bool {
    let expected = [
        3.1336, -1.6168, -0.4907, -0.9787, 1.9161, 0.0335, 0.0721, -0.2291, 1.4054,
    ];
    matrix.len() == 18
        && matrix
            .as_chunks::<2>()
            .0
            .iter()
            .zip(expected)
            .all(|(&[a, b], v)| b != 0 && (a as f64 / b as f64 - v).abs() < 0.003)
}
pub(crate) fn load(path: &std::path::Path, cancel: &speed::Cancel) -> Option<Linear> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > 256 << 20 || speed::cancelled(cancel) {
        return None;
    }
    let mut limits = tiff::decoder::Limits::default();
    limits.ifd_value_size = 1 << 20;
    let mut t = Decoder::new(BufReader::new(&mut file))
        .ok()?
        .with_limits(limits);
    let rotation = Orientation::from_exif(t.get_tag_u32(Tag::Orientation).unwrap_or(1) as u8)?;
    if !srgb(&t.get_tag(Tag::Unknown(50721)).ok()?.into_i32_vec().ok()?) {
        return None;
    }
    let offsets = t.get_tag_u64_vec(Tag::SubIfd).ok()?;
    for offset in offsets.into_iter().take(16) {
        let dir = t.read_directory(IfdPointer(offset)).ok()?;
        let mut d = t.read_directory_tags(&dir);
        if d.get_tag_u32(Tag::NewSubfileType).unwrap_or(0) != 0
            || d.get_tag_u32(Tag::Compression).ok() != Some(34892)
        {
            continue;
        }
        if d.get_tag_u32(Tag::PhotometricInterpretation).ok()? != 34892
            || d.get_tag_u32(Tag::SamplesPerPixel).ok()? != 3
            || d.get_tag_u32(Tag::PlanarConfiguration).unwrap_or(1) != 1
            || d.get_tag_u16_vec(Tag::BitsPerSample).ok()? != [8, 8, 8]
        {
            return None;
        }
        let w = d.get_tag_u32(Tag::ImageWidth).ok()?;
        let h = d.get_tag_u32(Tag::ImageLength).ok()?;
        let tw = d.get_tag_u32(Tag::TileWidth).ok()?;
        let th = d.get_tag_u32(Tag::TileLength).ok()?;
        if [w, h, tw, th].contains(&0)
            || u64::from(w) * u64::from(h) > 100_000_000
            || u64::from(tw) * u64::from(th) > 100_000_000
        {
            return None;
        }
        let lut = d.get_tag_u16_vec(Tag::Unknown(50712)).ok()?;
        if lut.len() != 256 || !lut.is_sorted() {
            return None;
        }
        if let Ok(black) = d.get_tag(Tag::Unknown(50714))
            && !zero_black(black)
        {
            return None;
        }
        if let Ok(white) = d.get_tag_u32_vec(Tag::Unknown(50717))
            && white.iter().any(|&v| v != 65535)
        {
            return None;
        }
        let starts = d.get_tag_u64_vec(Tag::TileOffsets).ok()?;
        let sizes = d.get_tag_u64_vec(Tag::TileByteCounts).ok()?;
        let cols = w.div_ceil(tw);
        if starts.len() != sizes.len()
            || starts.len() != (cols * h.div_ceil(th)) as usize
            || starts.len() > 65536
        {
            return None;
        }
        drop(t);
        let mut out = Linear::new(w, h);
        let mut budget = len;
        for (i, (start, n)) in starts.into_iter().zip(sizes).enumerate() {
            if speed::cancelled(cancel) || start.checked_add(n)? > len || n > 128 << 20 {
                return None;
            }
            budget = budget.checked_sub(n)?;
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut bytes = vec![0; n as usize];
            file.read_exact(&mut bytes).ok()?;
            let jpeg = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(bytes)).ok()?;
            if jpeg.dimensions() != (tw, th) || jpeg.color_type() != image::ColorType::Rgb8 {
                return None;
            }
            let mut data = vec![0; jpeg.total_bytes() as usize];
            jpeg.read_image(&mut data).ok()?;
            let left = i as u32 % cols * tw;
            let top = i as u32 / cols * th;
            let width = (w - left).min(tw) as usize * 3;
            for row in 0..(h - top).min(th) {
                if speed::cancelled(cancel) {
                    return None;
                }
                let dst = ((top + row) * w + left) as usize * 3;
                let src = (row * tw) as usize * 3;
                for (a, &v) in out.as_mut()[dst..dst + width]
                    .iter_mut()
                    .zip(&data[src..src + width])
                {
                    *a = lut[v as usize];
                }
            }
        }
        let mut img = DynamicImage::ImageRgb16(out);
        img.apply_orientation(rotation);
        return Some(img.into_rgb16());
    }
    None
}
fn zero_black(value: tiff::decoder::ifd::Value) -> bool {
    use tiff::decoder::ifd::Value;
    match value {
        Value::Rational(n, d) => n == 0 && d != 0,
        Value::List(items) => !items.is_empty() && items.into_iter().all(zero_black),
        v => v.into_u32().ok() == Some(0),
    }
}
#[test]
fn lossy_linear_fixtures() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_DNG_TEST") else {
        return;
    };
    for id in [1, 2, 3, 6] {
        let p = std::path::Path::new(&root).join(format!("DNG_{id:02}.DNG"));
        let image =
            load(&p, &Default::default()).unwrap_or_else(|| panic!("missing linear decode {id}"));
        assert_eq!(image.width() * image.height(), 12_000_000);
        assert!(image.as_raw().iter().any(|v| v % 257 != 0));
        let actual =
            crate::decode::linear_recipe(&p, &Default::default(), Default::default()).unwrap();
        assert!(
            actual == image,
            "Camera Color must preserve LinearRaw RGB for {id}"
        );
    }
    assert!(
        load(
            &std::path::Path::new(&root).join("DNG_04.DNG"),
            &Default::default()
        )
        .is_none()
    );
}
