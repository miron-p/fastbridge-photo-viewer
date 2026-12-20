//! JPEG browsing only. WIC can reduce JPEGs before expanding full-size RGB.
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
    // The memory stream borrows data. All COM objects are local to this
    // worker, released before the slice and the apartment guard expire.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(data).ok()?;
        let decoder = factory
            .CreateDecoder(&GUID_ContainerFormatJpeg, &GUID_VendorMicrosoft)
            .ok()?;
        decoder
            .Initialize(&stream, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut fw, mut fh) = (0, 0);
        frame.GetSize(&mut fw, &mut fh).ok()?;
        if (fw, fh) != (w, h) || frame.GetPixelFormat().ok()? != GUID_WICPixelFormat24bppBGR {
            return None;
        }
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, width, height, WICBitmapInterpolationModeFant)
            .ok()?;
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &scaler).ok()?;
        let mut pixels = RgbaImage::new(width, height);
        source.CopyPixels(null(), width * 4, pixels.as_mut()).ok()?;
        Some(DynamicImage::ImageRgba8(pixels))
    }
}
