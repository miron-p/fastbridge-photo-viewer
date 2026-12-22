//! Reduced JPEG previews and native Survey patches on Linux.
use image::{DynamicImage, RgbImage};
unsafe extern "C" {
    fn gs_jpeg_patch(
        src: *const u8,
        bytes: std::ffi::c_ulong,
        w: u32,
        h: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        out: *mut u8,
        len: usize,
    ) -> std::ffi::c_int;
    fn gs_scaled_jpeg(
        src: *const u8,
        bytes: std::ffi::c_ulong,
        w: u32,
        h: u32,
        scale: u32,
        out: *mut u8,
        len: usize,
    ) -> std::ffi::c_int;
}
// Older libjpeg ABIs do not expose is_baseline. Skip complete segments
// (including EXIF thumbnails) and accept only SOF0 before decoding.
fn baseline(data: &[u8]) -> bool {
    let Some(mut tail) = data.strip_prefix(&[0xff, 0xd8]) else {
        return false;
    };
    for _ in 0..512 {
        match tail {
            [0xff, 0xc0, ..] => return true,
            [0xff, 0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe, hi, lo, ..] => {
                let len = u16::from_be_bytes([*hi, *lo]) as usize;
                let Some(next) = tail.get(2 + len..).filter(|_| len >= 2) else {
                    return false;
                };
                tail = next;
            }
            _ => return false,
        }
    }
    false
}

pub(crate) fn jpeg_patch(
    data: &[u8],
    w: u32,
    h: u32,
    [x, y, width, height]: [u32; 4],
) -> Option<DynamicImage> {
    if w.max(h) > 20000
        || width.min(height) == 0
        || width.max(height) > 1024
        || x.checked_add(width)? > w
        || y.checked_add(height)? > h
        || !baseline(data)
    {
        return None;
    }
    let mut dst = RgbImage::new(width, height);
    // SAFETY: data and dst are live, disjoint slices for this synchronous
    // call. The shim verifies the source dimensions, bounds and output length.
    let ok = unsafe {
        gs_jpeg_patch(
            data.as_ptr(),
            data.len() as _,
            w,
            h,
            x,
            y,
            width,
            height,
            dst.as_mut_ptr(),
            dst.len(),
        )
    };
    (ok != 0).then_some(DynamicImage::ImageRgb8(dst))
}

pub fn jpeg(data: &[u8], w: u32, h: u32, edge: u32) -> Option<DynamicImage> {
    let max = w.max(h);
    if !data.starts_with(&[255, 216]) || edge == 0 || w.min(h) == 0 || edge >= max || max > 20000 {
        return None;
    }
    let scale = (edge * 8).div_ceil(max);
    if scale >= 8 {
        return None;
    }
    let (a, b) = ((w * scale).div_ceil(8), (h * scale).div_ceil(8));
    if a * b > 16_000_000 {
        return None;
    }
    let mut dst = RgbImage::new(a, b);
    // SAFETY: immutable bytes and an exclusive RGB buffer live for the duration
    // of this synchronous call. The C shim checks all dimensions before writing.
    let ok = unsafe {
        gs_scaled_jpeg(
            data.as_ptr(),
            data.len() as _,
            w,
            h,
            scale,
            dst.as_mut_ptr(),
            dst.len(),
        )
    };
    if ok == 0 {
        return None;
    }
    let img = DynamicImage::ImageRgb8(dst);
    Some(if a.max(b) > edge {
        img.thumbnail(edge, edge)
    } else {
        img
    })
}
#[test]
fn odd_size_reduced_jpeg() {
    let img = RgbImage::from_pixel(1201, 801, image::Rgb([54, 82, 196]));
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut data)
        .encode_image(&img)
        .unwrap();
    let result = jpeg(&data, 1201, 801, 400).unwrap().to_rgb8();
    assert_eq!(result.dimensions(), (400, 267));
    assert!(result[(200, 130)][2].abs_diff(196) <= 3);
    assert!(jpeg(&data, 1201, 800, 400).is_none());
    assert!(jpeg(&data[..data.len() / 2], 1201, 801, 400).is_none());
    assert!(jpeg(&data, 1201, 801, 1201).is_none());
}

#[test]
fn native_jpeg_patch_preserves_edges_and_rejects_bad_inputs() {
    let img = RgbImage::from_fn(163, 109, |x, y| {
        image::Rgb([x as u8, (2 * y) as u8, ((x + y) / 2) as u8])
    });
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 96)
        .encode_image(&img)
        .unwrap();
    let read = |r| jpeg_patch(&data, 163, 109, r);
    let full = read([0, 0, 163, 109]).unwrap().into_rgb8();
    for [x, y, w, h] in [[0, 0, 13, 11], [17, 29, 41, 47], [162, 108, 1, 1]] {
        let patch = read([x, y, w, h]).unwrap().into_rgb8();
        assert_eq!(
            patch,
            image::imageops::crop_imm(&full, x, y, w, h).to_image()
        );
        assert!(patch[(0, 0)][0].abs_diff(x as u8) < 5);
        assert!(patch[(0, 0)][1].abs_diff((2 * y) as u8) < 5);
    }
    for r in [
        [163, 0, 1, 1],
        [1, 1, 162, 109],
        [u32::MAX, 0, 2, 1],
        [0, 0, 0, 1],
    ] {
        assert!(read(r).is_none());
    }
    assert!(jpeg_patch(&data, 162, 109, [0, 0, 10, 10]).is_none());
    assert!(jpeg_patch(&data[..data.len() / 2], 163, 109, [0, 0, 1, 1]).is_none());
    assert!(!baseline(&[255, 216, 255, 225, 0, 4, 255, 192, 255, 194]));
}
