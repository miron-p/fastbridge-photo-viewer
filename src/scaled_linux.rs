//! Reduced IDCT for baseline JPEG previews on Linux. Export and native view bypass it.
use image::{DynamicImage, RgbImage};
unsafe extern "C" {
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
