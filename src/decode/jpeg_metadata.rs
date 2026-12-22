//! The JPEG metadata decoder copies its input. Pass only the complete header
//! when a platform scaler can read pixels from the original borrowed buffer.
pub(super) fn prefix(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < 256 * 1024 || !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    header(bytes, false)
}

pub(super) fn header(bytes: &[u8], require_baseline: bool) -> Option<&[u8]> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut baseline = false;
    let mut pos = 2;
    for _ in 0..512 {
        let marker = bytes.get(pos..pos + 4)?;
        if marker[0] != 0xff || !matches!(marker[1], 0xc0..=0xcf | 0xda..=0xfe) {
            return None;
        }
        let len = u16::from_be_bytes([marker[2], marker[3]]) as usize;
        if len < 2 {
            return None;
        }
        if require_baseline
            && matches!(marker[1],0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
        {
            if marker[1] != 0xc0
                || baseline
                || len != 17
                || *bytes.get(pos + 4)? != 8
                || *bytes.get(pos + 9)? != 3
            {
                return None;
            }
            baseline = true;
        }
        pos += 2 + len;
        // Advance over whole segments, including embedded EXIF thumbnails.
        if marker[1] == 0xda {
            if require_baseline && (!baseline || len != 12 || bytes.get(pos - len + 2) != Some(&3))
            {
                return None;
            }
            return bytes.get(..pos).filter(|s| s.len() < bytes.len());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{Orientation, standard, standard_input};
    use super::prefix;
    use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder};

    #[test]
    fn skips_nested_markers_and_rejects_bad_lengths() {
        let mut data = vec![255, 216, 255, 225, 0, 6, 255, 218, 0, 2, 255, 218, 0, 8];
        data.resize(300_000, 0);
        assert_eq!(prefix(&data).unwrap().len(), 20);
        data[5] = 1;
        assert!(prefix(&data).is_none());
        data[5] = 6;
        data[11] = 0xd9;
        assert!(prefix(&data).is_none());
        assert!(prefix(&data[..4]).is_none());
    }

    #[test]
    fn scaled_jpeg_matches_full_metadata_reader_and_native_fallback() {
        let mut bytes = Vec::new();
        let pixels: Vec<u8> = (0..1024u32 * 768 * 3)
            .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
            .collect();
        JpegEncoder::new_with_quality(&mut bytes, 96)
            .write_image(&pixels, 1024, 768, ExtendedColorType::Rgb8)
            .unwrap();
        // EXIF orientation 6 and an invalid profile verify rotation and warnings.
        let mut app = Vec::new();
        for (marker, payload) in [
            (
                0xe1,
                &b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0"[..],
            ),
            (0xe2, &b"ICC_PROFILE\0\x01\x01invalid"[..]),
        ] {
            app.extend([255, marker]);
            app.extend(((payload.len() + 2) as u16).to_be_bytes());
            app.extend(payload);
        }
        bytes.splice(2..2, app);
        let header = prefix(&bytes).unwrap();
        assert!(header.len() < 4096);
        for edge in [256, 2048] {
            let (mut size, mut reference) = (None, None);
            let fallback = Orientation::FlipHorizontal;
            let (actual, warn) = standard(&bytes, fallback, Some((edge, &mut size))).unwrap();
            let (old, old_warn) =
                standard_input(&bytes, &bytes, fallback, Some((edge, &mut reference))).unwrap();
            assert_eq!(warn, old_warn);
            assert!(warn.is_some());
            assert_eq!(size, reference);
            assert!(actual.height() > actual.width());
            assert!(actual.as_bytes() == old.as_bytes());
            if edge == 256 {
                assert_eq!(size, Some((768, 1024)));
                assert!(standard_input(header, &bytes, fallback, Some((edge, &mut None))).is_ok());
            } else {
                assert_eq!(size, None);
            }
        }
    }
}
