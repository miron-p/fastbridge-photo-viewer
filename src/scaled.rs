//! WIC JPEG previews and unscaled loupe regions. Export uses the regular decoder.
use image::{DynamicImage, RgbaImage};
use std::ptr::null;
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub fn jpeg(data: &[u8], w: u32, h: u32, edge: u32) -> Option<DynamicImage> {
    if !data.starts_with(&[0xff, 0xd8]) || w.max(h) <= edge || edge == 0 || w == 0 || h == 0 {
        return None;
    }
    let ratio = f64::from(edge) / f64::from(w.max(h));
    let width = ((w as f64 * ratio).round() as u32).max(1);
    let height = ((h as f64 * ratio).round() as u32).max(1);
    bands::try_split(data, w, h, width, height).or_else(|| scaled(data, w, h, width, height))
}

// Use Windows' optional decoder only for simple opaque VP8 images.
// Extended files (including animation, alpha and profiles) stay in Rust.
pub(crate) fn webp(data: &[u8], w: u32, h: u32, edge: u32) -> Option<DynamicImage> {
    if data.get(8..16)? != b"WEBPVP8 "
        || !data.starts_with(b"RIFF")
        || edge == 0
        || w.min(h) == 0
        || w.max(h) <= edge
        || w.max(h) > 20000
        || u64::from(w) * u64::from(h) > 96_000_000
    {
        return None;
    }
    let ratio = f64::from(edge) / f64::from(w.max(h));
    scaled(
        data,
        w,
        h,
        ((w as f64 * ratio).round() as u32).max(1),
        ((h as f64 * ratio).round() as u32).max(1),
    )
}

#[test]
fn webp_native_excludes_extended_and_oversized_images() {
    assert!(webp(b"RIFF1234WEBPVP8X", 400, 200, 224).is_none());
    assert!(webp(b"RIFF1234WEBPVP8 ", 20000, 20000, 224).is_none());
}

#[path = "scaled/bands.rs"]
mod bands;

fn scaled(data: &[u8], w: u32, h: u32, width: u32, height: u32) -> Option<DynamicImage> {
    let mut pixels = RgbaImage::new(width, height);
    scaled_into(data, w, h, width, height, pixels.as_mut())?;
    Some(DynamicImage::ImageRgba8(pixels))
}

fn scaled_into(
    data: &[u8],
    w: u32,
    h: u32,
    width: u32,
    height: u32,
    pixels: &mut [u8],
) -> Option<()> {
    with_frame(data, w, h, |factory, frame| unsafe {
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(frame, width, height, WICBitmapInterpolationModeFant)
            .ok()?;
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &scaler).ok()?;
        source.CopyPixels(null(), width * 4, pixels).ok()
    })
}

pub(crate) fn jpeg_patch(
    data: &[u8],
    w: u32,
    h: u32,
    [x, y, width, height]: [u32; 4],
) -> Option<DynamicImage> {
    if !data.starts_with(&[0xff, 0xd8])
        || width.min(height) == 0
        || width.max(height) > 1024
        || w.max(h) > 20000
        || x.checked_add(width)? > w
        || y.checked_add(height)? > h
    {
        return None;
    }
    with_frame(data, w, h, |_, frame| {
        let region = WICRect {
            X: x as i32,
            Y: y as i32,
            Width: width as i32,
            Height: height as i32,
        };
        let mut pixels = image::RgbImage::new(width, height);
        // SAFETY: the decoder's validated 24-bit BGR output fits this exact
        // three-byte stride and CopyPixels is synchronous.
        unsafe {
            frame.CopyPixels(&region, width * 3, pixels.as_mut()).ok()?;
        }
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Some(DynamicImage::ImageRgb8(pixels))
    })
}

fn with_frame<T>(
    data: &[u8],
    w: u32,
    h: u32,
    read: impl FnOnce(&IWICImagingFactory, &IWICBitmapFrameDecode) -> Option<T>,
) -> Option<T> {
    // The memory stream borrows data. All COM objects are local to this
    // worker, released before the slice and the apartment guard expire.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(data).ok()?;
        let webp = data.starts_with(b"RIFF") && data.get(8..16) == Some(&b"WEBPVP8 "[..]);
        let container = if webp {
            GUID_ContainerFormatWebp
        } else {
            GUID_ContainerFormatJpeg
        };
        let decoder = factory
            .CreateDecoder(&container, &GUID_VendorMicrosoft)
            .ok()?;
        decoder
            .Initialize(&stream, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut fw, mut fh) = (0, 0);
        frame.GetSize(&mut fw, &mut fh).ok()?;
        if (fw, fh) != (w, h)
            || (!webp && frame.GetPixelFormat().ok()? != GUID_WICPixelFormat24bppBGR)
        {
            return None;
        }
        read(&factory, &frame)
    }
}

#[cfg(test)]
#[path = "scaled/profile.rs"]
mod profile;
