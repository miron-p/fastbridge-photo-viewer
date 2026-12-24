//! Read baseline JPEG detail in encoded coordinates before ICC conversion and
//! orientation. Any unsupported input goes through the regular full decoder.
use super::{DynamicImage, ImageDecoder, Orientation, Path, Read, input_budget, jpeg_metadata};
use crate::speed::{Cancel, cancelled};

pub(crate) fn read(
    path: &Path,
    token: &Cancel,
    window: impl FnOnce(u32, u32) -> [u32; 4],
) -> Option<DynamicImage> {
    if cancelled(token) || !matches!(super::extension(path).as_str(), "jpeg" | "jpg") {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if !(1..=256 << 20).contains(&len) {
        return None;
    }
    // Share the browse input budget and keep the permit until the patch is
    // decoded. Cancellation is checked between bounded filesystem reads.
    let _permit = input_budget::acquire_for_decode(len as usize + 1, token).ok()?;
    let mut bytes = Vec::with_capacity(len as usize + 1);
    input_budget::read_input(file.take(len + 1), &mut bytes, token).ok()?;
    if bytes.len() != len as usize || cancelled(token) {
        return None;
    }
    decode(&bytes, token, window)
}

fn decode(
    data: &[u8],
    token: &Cancel,
    window: impl FnOnce(u32, u32) -> [u32; 4],
) -> Option<DynamicImage> {
    // Some cameras pad JPEG files to a storage boundary with zero bytes.
    // Keep the end marker check so a padded, truncated scan still falls back.
    let end = data.iter().rposition(|&b| b != 0)?;
    let data = &data[..=end];
    let header = jpeg_metadata::header(data, true)?;
    if header.len() > 8 << 20 || !data.ends_with(&[0xff, 0xd9]) {
        return None;
    }
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(header)).ok()?;
    let (w, h) = decoder.dimensions();
    if w.max(h) > 20000 || w.min(h) == 0 || decoder.total_bytes() > 384 << 20 {
        return None;
    }
    let profile = decoder.icc_profile().ok()?;
    let orient = decoder.orientation().ok()?;
    drop(decoder);
    let (dw, dh) = if orient.to_exif() >= 5 {
        (h, w)
    } else {
        (w, h)
    };
    let [x, y, a, b] = window(dw, dh);
    if a.min(b) == 0
        || a.max(b) > 1024
        || x.checked_add(a)? > dw
        || y.checked_add(b)? > dh
        || cancelled(token)
    {
        return None;
    }
    let rx = dw - x - a;
    let ry = dh - y - b;
    // Invert the display transform on the half-open rectangle, not on its centre.
    let encoded = match orient {
        Orientation::NoTransforms => [x, y, a, b],
        Orientation::FlipHorizontal => [rx, y, a, b],
        Orientation::Rotate180 => [rx, ry, a, b],
        Orientation::FlipVertical => [x, ry, a, b],
        Orientation::Rotate90FlipH => [y, x, b, a],
        Orientation::Rotate90 => [y, rx, b, a],
        Orientation::Rotate270FlipH => [ry, rx, b, a],
        Orientation::Rotate270 => [ry, x, b, a],
    };
    let mut img = crate::scaled::jpeg_patch(data, w, h, encoded)?;
    if cancelled(token) {
        return None;
    }
    crate::colour::apply(&mut img, profile.as_deref()).ok()?;
    img.apply_orientation(orient);
    (img.width() == a && img.height() == b).then_some(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, codecs::jpeg::JpegEncoder};

    fn sample() -> Vec<u8> {
        let photo = image::RgbImage::from_fn(503, 317, |x, y| {
            image::Rgb([(x * 7 + y) as u8, (y * 11 + x) as u8, (x ^ y) as u8])
        });
        let mut bytes = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut bytes, 92);
        enc.set_icc_profile(crate::colour::Space::Adobe.bytes().unwrap())
            .unwrap();
        enc.encode_image(&photo).unwrap();
        bytes
    }
    #[test]
    fn optional_real_jpeg_detail_read_matches_in_memory_decode() {
        let Some(path) = std::env::var_os("FASTBRIDGE_TEST_JPEG") else { return };
        let path = Path::new(&path);
        let bytes = std::fs::read(path).unwrap();
        let window = |_: u32, _: u32| [0, 0, 64, 64];
        let expected = decode(&bytes, &Cancel::default(), window).expect("supported JPEG fixture");
        let actual = read(path, &Cancel::default(), window).expect("JPEG detail read");
        assert_eq!(actual.as_bytes(), expected.as_bytes());
        let full = super::super::controlled(path, false, &Cancel::default()).unwrap().0;
        let fallback = super::super::controlled_detail(path, &Cancel::default()).unwrap().0;
        assert_eq!(fallback.as_bytes(), full.as_bytes());
        let cancelled = Cancel::default();
        crate::speed::stop(&cancelled);
        assert!(read(path, &cancelled, window).is_none());
    }
    #[test]
    fn native_windows_match_full_platform_decode_in_all_orientations() {
        let bytes = sample();
        let mut native = crate::scaled::jpeg_patch(&bytes, 503, 317, [0, 0, 503, 317]).unwrap();
        crate::colour::apply(
            &mut native,
            Some(&crate::colour::Space::Adobe.bytes().unwrap()),
        )
        .unwrap();
        for tag in 1..=8 {
            let mut input = bytes.clone();
            let mut exif=b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x00\0\0\0\0\0\0\0".to_vec();
            exif[28] = tag;
            input.splice(2..2, exif);
            let mut reference = native.clone();
            reference.apply_orientation(Orientation::from_exif(tag).unwrap());
            for [x, y] in [
                [0, 0],
                [137, 119],
                [reference.width() - 97, reference.height() - 71],
            ] {
                let actual = decode(&input, &Default::default(), |w, h| {
                    assert_eq!((w, h), (reference.width(), reference.height()));
                    [x, y, 97, 71]
                })
                .unwrap();
                let expected = reference.crop_imm(x, y, 97, 71);
                assert!(
                    actual.as_bytes() == expected.as_bytes(),
                    "orientation {tag}, origin {x},{y}"
                );
            }
        }
    }

    #[test]
    fn padded_camera_jpegs_require_a_complete_scan() {
        let mut bytes = sample();
        let patch = |b: &[u8]| decode(b, &Default::default(), |_, _| [23, 17, 81, 55]);
        let expected = patch(&bytes).unwrap();
        let n = bytes.len();
        bytes.resize(n + 65_536, 0);
        let actual = patch(&bytes).unwrap();
        assert!(actual.as_bytes() == expected.as_bytes());
        bytes[n - 1] = 0;
        assert!(patch(&bytes).is_none());
    }

    #[test]
    fn refuses_unsupported_inputs_and_invalid_windows() {
        let bytes = sample();
        let patch = |b: &[u8], r| decode(b, &Default::default(), |_, _| r);
        assert!(patch(&bytes, [u32::MAX, 0, 1, 1]).is_none());
        assert!(patch(&bytes, [502, 316, 2, 2]).is_none());
        assert!(patch(&bytes, [0, 0, 0, 2]).is_none());
        assert!(patch(&bytes[..bytes.len() - 2], [1, 1, 4, 4]).is_none());
        let mut progressive = bytes.clone();
        let start = progressive
            .windows(2)
            .position(|b| b == [255, 192])
            .unwrap();
        progressive[start + 1] = 194;
        assert!(patch(&progressive, [1, 1, 4, 4]).is_none());
        let token = Cancel::default();
        crate::speed::stop(&token);
        assert!(decode(&bytes, &token, |_, _| [0, 0, 1, 1]).is_none());
    }
}
