mod input_budget;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage, metadata::Orientation};
use std::{
    ffi::{c_int, c_void},
    io::Read,
    path::Path,
    ptr, slice,
};
type Handle = *mut c_void;
#[repr(C)]
struct Bitmap {
    kind: c_int,
    h: u16,
    w: u16,
    channels: u16,
    bits: u16,
    len: u32,
    data: [u8; 0],
}
// LibRaw 0.22 C ABI. The input buffer outlives Context. Each returned image
// is owned by a separate guard and copied before releasing native storage.
unsafe extern "C" {
    fn libraw_set_progress_handler(
        ctx: Handle,
        cb: unsafe extern "C" fn(Handle, c_int, c_int, c_int) -> c_int,
        data: Handle,
    );
    fn grainstride_metadata(ctx: Handle, model: *mut u8, values: *mut f32) -> c_int;
    fn grainstride_as_shot(ctx: Handle, values: *mut f32);
    fn grainstride_active_size(ctx: Handle, out: *mut u32);
    fn grainstride_lens(ctx: Handle, text: *mut u8, crop: *mut f32, nikon_id: *mut u64);
    fn grainstride_small_preview(ctx: Handle, edge: u32, out: *mut u32) -> c_int;
    fn grainstride_display(ctx: Handle);
    fn grainstride_dng_preview(ctx: Handle, edge: u32);
    fn grainstride_linear(ctx: Handle, recover: c_int, camera_colour: c_int);
    fn grainstride_headroom(ctx: Handle) -> f32;
    fn grainstride_dng_baseline(ctx: Handle) -> f32;
    fn libraw_init(flags: u32) -> Handle;
    #[cfg(windows)]
    fn libraw_open_wfile(ctx: Handle, path: *const u16) -> c_int;
    #[cfg(target_os = "linux")]
    fn libraw_open_file(ctx: Handle, path: *const std::ffi::c_char) -> c_int;
    fn libraw_open_buffer(ctx: Handle, data: *const u8, len: usize) -> c_int;
    fn libraw_close(ctx: Handle);
    fn libraw_get_raw_width(ctx: Handle) -> c_int;
    fn libraw_get_raw_height(ctx: Handle) -> c_int;
    fn libraw_unpack_thumb(ctx: Handle) -> c_int;
    fn libraw_unpack(ctx: Handle) -> c_int;
    fn libraw_dcraw_process(ctx: Handle) -> c_int;
    fn libraw_dcraw_make_mem_image(ctx: Handle, error: *mut c_int) -> *mut Bitmap;
    fn libraw_dcraw_make_mem_thumb(ctx: Handle, error: *mut c_int) -> *mut Bitmap;
    fn libraw_dcraw_clear_mem(img: *mut Bitmap);
}
struct Context(Handle);
impl Context {
    fn open_path(&self, path: &Path) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt;
            let name =
                std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
            check(unsafe { libraw_open_file(self.0, name.as_ptr()) })
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            check(unsafe { libraw_open_wfile(self.0, wide.as_ptr()) })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = path;
            Err("Camera header unavailable".into())
        }
    }
}
fn header(path: &Path) -> Option<Context> {
    if !raw(path) || path.metadata().ok()?.len() > 256 << 20 {
        return None;
    }
    // SAFETY: the Context guard owns one non-null LibRaw handle. The shim writes
    // into the same fixed-size arrays used by the editor and retains no pointers.
    unsafe {
        let ptr = libraw_init(0);
        if ptr.is_null() {
            return None;
        }
        let ctx = Context(ptr);
        ctx.open_path(path).ok()?;
        Some(ctx)
    }
}
pub(crate) struct LensHeader {
    pub model: String,
    pub lens: String,
    pub maker: String,
    pub serial: String,
    pub crop: f32,
    pub iso: u32,
    pub focal: f32,
    pub aperture: f32,
}
pub(crate) fn lens_header(path: &Path) -> Option<LensHeader> {
    let ctx = header(path)?;
    let mut model = [0u8; 64];
    let mut values = [0f32; 4];
    let mut text = [0u8; 448];
    let mut nikon_id = 0;
    let mut crop = 0.;
    // SAFETY: fields are sized for the C shim above, with owned storage for the entire call.
    unsafe {
        grainstride_metadata(ctx.0, model.as_mut_ptr(), values.as_mut_ptr());
        grainstride_lens(ctx.0, text.as_mut_ptr(), &mut crop, &mut nikon_id);
    }
    let clean = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default())
            .trim()
            .to_owned()
    };
    let standard = clean(&text[..128]);
    let notes = clean(&text[128..256]);
    let mut lens = if standard.is_empty() { notes } else { standard };
    let mut maker = clean(&text[256..384]);
    // Full F-mount signatures verified against ExifTool 13.50. Never identify
    // a third-party optic by its one-byte lens number or focal range alone.
    if lens.is_empty()
        && let Some((brand, model)) = match nikon_id {
            0xea40_298e_2c40_df0e => Some((
                "Tamron",
                "Tamron AF 16-300mm f/3.5-6.3 Di II VC PZD B016 Macro",
            )),
            0x0040_182b_2c34_0006 => {
                Some(("Tokina", "Tokina AT-X 107 AF DX Fisheye 10-17mm f/3.5-4.5"))
            }
            _ => None,
        }
        && (maker.is_empty() || maker.eq_ignore_ascii_case(brand))
    {
        maker = brand.into();
        lens = model.into();
    }
    Some(LensHeader {
        model: clean(&model),
        lens,
        maker,
        serial: clean(&text[384..]),
        crop,
        iso: values[0] as u32,
        aperture: values[1],
        focal: values[3],
    })
}
/// Inspect camera metadata only during a requested migration, without unpacking sensor pixels.
pub(crate) fn migration_header(path: &Path) -> Option<(i32, Option<f32>)> {
    let ctx = header(path)?;
    let ptr = ctx.0;
    unsafe {
        let mut wb = [0f32; 15 + 64 * 4];
        grainstride_as_shot(ptr, wb.as_mut_ptr());
        let flip = grainstride_metadata(ptr, [0u8; 64].as_mut_ptr(), [0f32; 4].as_mut_ptr());
        Some((flip, as_shot::estimate(&wb).map(|w| w.kelvin)))
    }
}
pub(crate) fn migration_aspect(path: &Path) -> Option<f32> {
    let ctx = header(path)?;
    let mut size = [0u32; 2];
    unsafe {
        grainstride_active_size(ctx.0, size.as_mut_ptr());
    }
    (size[0] > 0 && size[1] > 0).then(|| size[1] as f32 / size[0] as f32)
}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe { libraw_close(self.0) }
    }
}
struct Output(*mut Bitmap);
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { libraw_dcraw_clear_mem(self.0) }
    }
}
const LIBRAW_FILE_UNSUPPORTED: i32 = -2;
fn check(n: i32) -> Result<(), String> {
    if n == 0 {
        Ok(())
    } else if n == LIBRAW_FILE_UNSUPPORTED {
        Err("Unsupported camera or RAW compression".into())
    } else {
        Err(format!("LibRaw error {n}"))
    }
}
fn standard(
    data: &[u8],
    fallback: Orientation,
    limit: Option<(u32, &mut Option<(u32, u32)>)>,
) -> Result<(DynamicImage, Option<String>), String> {
    #[cfg(any(windows, target_os = "linux"))]
    if let Some((edge, size)) = limit {
        if let Some(header) = jpeg_metadata::prefix(data)
            && let Ok(result) = standard_input(header, data, fallback, Some((edge, size)))
        {
            return Ok(result);
        }
        return standard_input(data, data, fallback, Some((edge, size)));
    }
    standard_input(data, data, fallback, limit)
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod jpeg_detail;
#[cfg(any(windows, target_os = "linux"))]
mod jpeg_metadata;

fn standard_input(
    input: &[u8],
    data: &[u8],
    fallback: Orientation,
    limit: Option<(u32, &mut Option<(u32, u32)>)>,
) -> Result<(DynamicImage, Option<String>), String> {
    let mut reader = ImageReader::new(std::io::Cursor::new(input))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default();
    lim.max_alloc = Some(384 << 20);
    lim.max_image_width = Some(20000);
    lim.max_image_height = Some(20000);
    reader.limits(lim);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    if decoder.total_bytes() > 384 << 20 {
        return Err("Image too large".into());
    }
    let profile = decoder.icc_profile().map_err(|e| e.to_string());
    let apply = |img: &mut DynamicImage| {
        let result = profile.and_then(|icc| crate::colour::apply(img, icc.as_deref()));
        result.err().map(|e| format!("Assuming sRGB • {e}"))
    };
    let mut rotate = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    if rotate == Orientation::NoTransforms {
        rotate = fallback;
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = limit;
    #[cfg(any(windows, target_os = "linux"))]
    if let Some((edge, size)) = limit {
        let (w, h) = decoder.dimensions();
        let scaled = crate::scaled::jpeg(data, w, h, edge);
        #[cfg(windows)]
        let scaled = scaled.or_else(|| crate::scaled::webp(data, w, h, edge));
        if let Some(mut img) = scaled {
            let warning = apply(&mut img);
            img.apply_orientation(rotate);
            *size = Some(
                if matches!(
                    rotate,
                    Orientation::Rotate90
                        | Orientation::Rotate270
                        | Orientation::Rotate90FlipH
                        | Orientation::Rotate270FlipH
                ) {
                    (h, w)
                } else {
                    (w, h)
                },
            );
            return Ok((img, warning));
        }
    }
    // A header can supply metadata but must never be used for pixel decoding.
    if input.len() != data.len() {
        return Err("Full JPEG decoder required".into());
    }
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let warning = apply(&mut image);
    image.apply_orientation(rotate);
    Ok((image, warning))
}
pub fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn raw(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "arw"
            | "sr2"
            | "srf"
            | "nef"
            | "nrw"
            | "orf"
            | "cr2"
            | "cr3"
            | "crw"
            | "dng"
            | "raf"
            | "rw2"
            | "rwl"
            | "raw"
            | "pef"
            | "ptx"
            | "srw"
            | "mrw"
            | "3fr"
            | "fff"
            | "iiq"
            | "mos"
            | "mef"
            | "erf"
            | "dcr"
            | "kdc"
            | "k25"
            | "dcs"
            | "mdc"
            | "cap"
            | "bay"
            | "ori"
            | "qtk"
            | "sti"
            | "x3f"
    )
}
pub fn supported(p: &Path) -> bool {
    raw(p)
        || matches!(extension(p).as_str(), "heic" | "heif" | "hif" | "avif")
        || matches!(
            extension(p).as_str(),
            "jpeg" | "jpg" | "png" | "tif" | "tiff" | "webp"
        )
}
pub fn files(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| supported(p) && p.is_file())
        .collect();
    paths.sort();
    Ok(paths)
}
pub fn load(path: &Path, preview: bool) -> Result<DynamicImage, String> {
    inspect(path, preview).map(|p| p.0)
}

pub fn inspect(path: &Path, preview: bool) -> Result<(DynamicImage, String), String> {
    load_with_policy(path, preview, crate::baseline())
}
fn exif_summary(data: &[u8]) -> String {
    let Ok(fields) = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(data))
    else {
        return String::new();
    };
    use exif::Tag as T;
    [
        T::Model,
        T::LensModel,
        T::PhotographicSensitivity,
        T::FNumber,
        T::ExposureTime,
        T::FocalLength,
    ]
    .iter()
    .filter_map(|t| {
        fields.get_field(*t, exif::In::PRIMARY).map(|f| {
            let v = f.display_value().with_unit(&fields).to_string();
            if *t == T::PhotographicSensitivity {
                format!("ISO {v}")
            } else {
                v.trim_matches('"').to_string()
            }
        })
    })
    .collect::<Vec<_>>()
    .join("   ·   ")
}
unsafe extern "C" fn progress(
    data: Handle,
    _stage: c_int,
    _iteration: c_int,
    _expected: c_int,
) -> c_int {
    // LibRaw invokes this only while the borrowed token outlives Context.
    let flag = unsafe { &*data.cast::<std::sync::atomic::AtomicBool>() };
    flag.load(std::sync::atomic::Ordering::Relaxed) as c_int
}
pub fn controlled(
    path: &Path,
    preview: bool,
    cancel: &crate::speed::Cancel,
) -> Result<(DynamicImage, String), String> {
    full_or_preview(path, preview, crate::baseline(), cancel)
}
// Inspector fallback may decode a complete JPEG after a region decode fails.
// Share the browse budget without changing normal Develop/full-image loads.
pub(crate) fn controlled_detail(
    path: &Path,
    cancel: &crate::speed::Cancel,
) -> Result<(DynamicImage, String), String> {
    if matches!(extension(path).as_str(), "jpg" | "jpeg" | "jpe") {
        decode_file(path, false, crate::baseline(), cancel, None, None, None, true)
    } else {
        controlled(path, false, cancel)
    }
}
#[path = "cr3_preview.rs"]
mod cr3_preview;
fn canon_preview(path: &Path, cancel: &crate::speed::Cancel) -> Option<(DynamicImage, String)> {
    if crate::speed::cancelled(cancel) || extension(path) != "cr3" {
        return None;
    }
    cr3_preview::load(path).map(|img| (img, "Canon CR3 · HDR preview (SDR)".into()))
}
fn full_or_preview(
    path: &Path,
    preview: bool,
    baseline: bool,
    cancel: &crate::speed::Cancel,
) -> Result<(DynamicImage, String), String> {
    if !preview
        && extension(path) == "dng"
        && let Some(linear) = crate::lossy_dng::load(path, cancel)
    {
        return linear_display(linear, cancel);
    }
    decode_file(path, preview, baseline, cancel, None, None, None, false).or_else(|e| {
        if preview && let Some(image) = canon_preview(path, cancel) {
            return Ok(image);
        }
        if !preview || extension(path) != "dng" || crate::speed::cancelled(cancel) {
            return Err(e);
        }
        if let Some(img) = dng_preview(path, 2560, &mut None) {
            return Ok((img, "DNG embedded JPEG".into()));
        }
        linear_display(crate::lossy_dng::load(path, cancel).ok_or(e)?, cancel)
    })
}
fn linear_display(
    mut linear: crate::develop::Linear,
    cancel: &crate::speed::Cancel,
) -> Result<(DynamicImage, String), String> {
    let map = crate::develop::transfer();
    for block in linear.as_mut().chunks_mut(65536) {
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        for v in block {
            *v = map[*v as usize];
        }
    }
    Ok((
        DynamicImage::ImageRgb16(linear),
        "DNG · full-resolution lossy LinearRaw".into(),
    ))
}
fn load_with_policy(
    path: &Path,
    preview: bool,
    baseline: bool,
) -> Result<(DynamicImage, String), String> {
    full_or_preview(path, preview, baseline, &Default::default())
}
/// Avoid expensive full-quality demosaicing for unedited Bayer DNGs
/// without an embedded preview. Only small tiles can use half resolution.
pub(crate) fn browser_fallback(
    path: &Path,
    edge: u32,
    cancel: &crate::speed::Cancel,
) -> Result<(DynamicImage, String), String> {
    if extension(path) == "dng" && !crate::baseline() && !crate::speed::cancelled(cancel) {
        if let Some(linear) = crate::lossy_dng::load(path, cancel) {
            return linear_display(linear, cancel);
        }
        if let Ok(result) = decode_file(
            path,
            false,
            false,
            cancel,
            Some((edge, &mut None)),
            None,
            None,
            false,
        ) {
            return Ok(result);
        }
    }
    controlled(path, false, cancel)
}

pub fn browse(
    path: &Path,
    edge: u32,
    cancel: &crate::speed::Cancel,
    size: &mut Option<(u32, u32)>,
) -> Result<(DynamicImage, String), String> {
    decode_file(
        path,
        true,
        crate::baseline(),
        cancel,
        Some((edge, size)),
        None,
        None,
        false,
    )
    .or_else(|e| {
        if let Some(image) = canon_preview(path, cancel) {
            return Ok(image);
        }
        if extension(path) == "dng"
            && !crate::speed::cancelled(cancel)
            && let Some(img) = dng_preview(path, edge, size)
        {
            return Ok((img, "DNG embedded JPEG".into()));
        }
        Err(e)
    })
}
// Some lossy DNGs are rejected at LibRaw open. Only accept explicitly
// reduced JPEG strips. A JPEG-compressed sensor tile is not a preview.
pub(super) fn dng_preview(
    path: &Path,
    edge: u32,
    size: &mut Option<(u32, u32)>,
) -> Option<DynamicImage> {
    use std::io::{Seek, SeekFrom};
    use tiff::{
        decoder::{Decoder, IfdDecoder},
        tags::{IfdPointer, Tag},
    };
    fn strip(mut dir: IfdDecoder<'_>) -> Option<(u64, u64, u64)> {
        if dir.get_tag_u32(Tag::NewSubfileType).ok()? != 1
            || dir.get_tag_u32(Tag::Compression).ok()? != 7
        {
            return None;
        }
        let w = dir.get_tag_u32(Tag::ImageWidth).ok()?;
        let h = dir.get_tag_u32(Tag::ImageLength).ok()?;
        let offset = dir.get_tag_u64(Tag::StripOffsets).ok()?;
        let len = dir.get_tag_u64(Tag::StripByteCounts).ok()?;
        (w > 0 && h > 0 && w.max(h) <= 10000 && (4..=32 << 20).contains(&len)).then_some((
            u64::from(w) * u64::from(h),
            offset,
            len,
        ))
    }
    let mut file = std::fs::File::open(path).ok()?;
    let total = file.metadata().ok()?.len();
    if total > 256 << 20 {
        return None;
    }
    let mut limits = tiff::decoder::Limits::default();
    limits.ifd_value_size = 1 << 20;
    let mut decoder = Decoder::new(std::io::BufReader::new(&mut file))
        .ok()?
        .with_limits(limits);
    let orientation =
        Orientation::from_exif(decoder.get_tag_u32(Tag::Orientation).unwrap_or(1) as u8)
            .unwrap_or(Orientation::NoTransforms);
    let mut previews: Vec<_> = strip(decoder.image_ifd()).into_iter().collect();
    for offset in decoder
        .get_tag_u64_vec(Tag::SubIfd)
        .unwrap_or_default()
        .into_iter()
        .take(16)
    {
        if let Ok(dir) = decoder.read_directory(IfdPointer(offset))
            && let Some(item) = strip(decoder.read_directory_tags(&dir))
        {
            previews.push(item);
        }
    }
    drop(decoder);
    previews.sort_unstable();
    for (_, offset, len) in previews.into_iter().rev() {
        if offset > total || len > total - offset {
            continue;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut bytes = vec![0; len as usize];
        file.read_exact(&mut bytes).ok()?;
        if bytes.starts_with(&[0xff, 0xd8])
            && let Ok((img, _)) = standard(&bytes, orientation, Some((edge, size)))
        {
            return Some(img);
        }
    }
    None
}
#[cfg(test)]
pub fn linear(
    path: &Path,
    cancel: &crate::speed::Cancel,
) -> Result<image::ImageBuffer<image::Rgb<u16>, Vec<u16>>, String> {
    linear_for(path, cancel, false)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RawSettings {
    recover: bool,
    camera_colour: bool,
}
impl From<crate::develop::Recipe> for RawSettings {
    fn from(r: crate::develop::Recipe) -> Self {
        Self::from(&r)
    }
}
impl From<&crate::develop::Recipe> for RawSettings {
    fn from(r: &crate::develop::Recipe) -> Self {
        Self {
            recover: r.recover,
            camera_colour: r.camera_colour,
        }
    }
}
pub(crate) fn linear_recipe(
    path: &Path,
    cancel: &crate::speed::Cancel,
    r: crate::develop::Recipe,
) -> Result<crate::develop::Linear, String> {
    linear_settings(path, cancel, r.into())
}
#[cfg(test)]
pub fn linear_for(
    path: &Path,
    cancel: &crate::speed::Cancel,
    recover: bool,
) -> Result<image::ImageBuffer<image::Rgb<u16>, Vec<u16>>, String> {
    linear_settings(
        path,
        cancel,
        RawSettings {
            recover,
            ..Default::default()
        },
    )
}
pub(crate) fn linear_settings(
    path: &Path,
    cancel: &crate::speed::Cancel,
    settings: RawSettings,
) -> Result<crate::develop::Linear, String> {
    editor_source(path, cancel, settings, None)
}
#[path = "as_shot.rs"]
pub(crate) mod as_shot;
pub(crate) fn editor_source(
    path: &Path,
    cancel: &crate::speed::Cancel,
    settings: RawSettings,
    white: Option<&mut Option<as_shot::Reading>>,
) -> Result<crate::develop::Linear, String> {
    if !raw(path) {
        let (img, _) = controlled(path, false, cancel)?;
        if img.width() as u64 * img.height() as u64 > 100_000_000 {
            return Err("Image exceeds 100 MP editing limit".into());
        }
        let mut rgb = if img.color().has_alpha() {
            let rgba = img.into_rgba16();
            image::ImageBuffer::from_fn(rgba.width(), rgba.height(), |x, y| {
                let px = rgba[(x, y)];
                let a = u32::from(px[3]);
                image::Rgb(std::array::from_fn(|k| {
                    ((u32::from(px[k]) * a + 32767) / 65535 + 65535 - a) as u16
                }))
            })
        } else {
            img.into_rgb16()
        };
        static LUT: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
        let lut = LUT.get_or_init(|| {
            (0..65536)
                .map(|i| {
                    let v = i as f32 / 65535.;
                    let x = if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    };
                    (65535. * x).round() as u16
                })
                .collect()
        });
        for chunk in rgb.as_mut().chunks_mut(65536) {
            if crate::speed::cancelled(cancel) {
                return Err("Superseded".into());
            }
            for v in chunk {
                *v = lut[*v as usize];
            }
        }
        return Ok(rgb);
    }
    // Some LibRaw builds accept lossy RGB DNGs and process them as sensor data.
    // Use the exact same linearization on every platform before trying LibRaw.
    if extension(path) == "dng"
        && let Some(rgb) = crate::lossy_dng::load(path, cancel)
    {
        return Ok(rgb);
    }
    let (img, _) = decode_file(path, false, false, cancel, None, Some(settings), white, false)?;
    match img {
        DynamicImage::ImageRgb16(i) => Ok(i),
        _ => Err("No 16-bit sensor output".into()),
    }
}
fn nikon_he(input: Vec<u8>, cancel: &crate::speed::Cancel) -> Result<Vec<u8>, String> {
    let info = ticoraw::inspect_nef(&input).map_err(|e| format!("Cannot inspect NEF: {e}"))?;
    if info.codec != ticoraw::RawCodec::TicoRaw {
        return Err("Unsupported Nikon compression or camera".into());
    }
    if !(1..=100_000_000).contains(&info.width.saturating_mul(info.height)) {
        return Err("Unsupported sensor dimensions".into());
    }
    let raw = ticoraw::decode_nef(&input).map_err(|e| format!("Nikon High Efficiency: {e}"))?;
    drop(input);
    if crate::speed::cancelled(cancel) {
        return Err("Superseded".into());
    }
    ticoraw::dng::encode_uncompressed_dng(&raw)
        .map_err(|e| format!("Cannot unpack Nikon sensor data: {e}"))
}

#[path = "foveon.rs"]
mod foveon;
#[path = "jxl_dng.rs"]
mod jxl_dng;

#[path = "broadcom.rs"]
mod broadcom;

// Alternate camera JPEGs often cover the grid or inspector at a fraction
// of the primary JPEG's size. Keep the primary dimensions for captions.
fn small_raw_preview(
    file: &mut (impl Read + std::io::Seek),
    len: u64,
    [offset, bytes, w, h, full_w, full_h]: [u32; 6],
    orientation: Orientation,
    edge: u32,
    cancel: &crate::speed::Cancel,
) -> Option<(DynamicImage, (u32, u32))> {
    if u64::from(offset) + u64::from(bytes) > len
        || !(4..=4 << 20).contains(&bytes)
        || crate::speed::cancelled(cancel)
    {
        return None;
    }
    file.seek(std::io::SeekFrom::Start(offset.into())).ok()?;
    let mut jpeg = vec![0; bytes as usize];
    file.read_exact(&mut jpeg).ok()?;
    if !jpeg.starts_with(&[0xff, 0xd8])
        || !jpeg.ends_with(&[0xff, 0xd9])
        || crate::speed::cancelled(cancel)
    {
        return None;
    }
    let mut size = None;
    let (img, warning) = standard(&jpeg, orientation, Some((edge, &mut size))).ok()?;
    let rotated = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let oriented = |x, y| if rotated { (y, x) } else { (x, y) };
    if warning.is_some() || size.unwrap_or((img.width(), img.height())) != oriented(w, h) {
        return None;
    }
    Some((img, oriented(full_w, full_h)))
}

fn decode_file(
    path: &Path,
    preview: bool,
    baseline: bool,
    cancel: &crate::speed::Cancel,
    mut limit: Option<(u32, &mut Option<(u32, u32)>)>,
    sensor: Option<RawSettings>,
    white: Option<&mut Option<as_shot::Reading>>,
    detail_fallback: bool,
) -> Result<(DynamicImage, String), String> {
    if crate::speed::cancelled(cancel) {
        return Err("Superseded".into());
    }
    let mut _input_permit = None;
    let mut bytes = Vec::new();
    const MAX: usize = 256 << 20;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len == 0 || len > MAX as u64 {
        return Err("Empty file or over 256 MiB".into());
    }
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("x3f"))
    {
        return foveon::decode(path, file, len, preview, cancel, limit, sensor);
    }
    let mut file = file;
    let mut pi = None;
    if len > 0x61b800
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("raw"))
    {
        pi = broadcom::Sensor::detect(&mut file, len).map_err(|e| e.to_string())?;
        if preview && let Some(s) = &pi {
            let size = len - s.trailer();
            if size > 32 << 20 {
                return Err("Oversized embedded JPEG".into());
            }
            file.take(size)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            let (img, _) = standard(&bytes, Orientation::NoTransforms, limit)?;
            return Ok((img, exif_summary(&bytes)));
        }
    }
    // Seek directly to previews. For small full decodes retain fast in-memory
    // random access. Stream larger originals to cap the input allocation.
    let stream = cfg!(any(windows, target_os = "linux"))
        && raw(path)
        && !baseline
        && pi.is_none()
        && (preview || len > 16 << 20);
    if !stream {
        // Account for browse and inspector JPEG input while it is alive, including the
        // decoder call. Use this open handle's size and reject a growing file.
        let jpeg_browse =
            (limit.is_some() || detail_fallback)
                && matches!(extension(path).as_str(), "jpg" | "jpeg" | "jpe");
        _input_permit = if jpeg_browse {
            Some(input_budget::acquire_for_decode(
                input_budget::browse_reservation(len as usize),
                cancel,
            )?)
        } else {
            None
        };
        if !baseline || jpeg_browse {
            bytes.reserve_exact(len as usize + 1);
        }
        let read_limit = if jpeg_browse { len + 1 } else { MAX as u64 + 1 };
        if jpeg_browse {
            input_budget::read_input((&mut file).take(read_limit), &mut bytes, cancel)?;
            if crate::speed::cancelled(cancel) {
                return Err("Superseded".into());
            }
        } else {
            (&mut file)
                .take(read_limit)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
        }
        if jpeg_browse && bytes.len() as u64 > len {
            return Err("File changed while reading".into());
        }
        if bytes.is_empty() || bytes.len() > MAX {
            return Err("Empty file or over 256 MiB".into());
        }
        if let Some(s) = pi {
            bytes = s.normalize(bytes, cancel)?;
        }
        if matches!(extension(path).as_str(), "heic" | "heif" | "hif" | "avif") {
            let avif =
                extension(path) == "avif" || matches!(bytes.get(8..12), Some(b"avif" | b"avis"));
            let img = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                container_at(&bytes, avif, limit.is_none(), limit)
            }))
            .map_err(|_| "Damaged HEIF or AVIF image")??;
            return Ok((img, exif_summary(&bytes)));
        }
        if !raw(path) {
            if jpeg_browse && crate::speed::cancelled(cancel) {
                return Err("Superseded".into());
            }
            let (img, warning) = standard(&bytes, Orientation::NoTransforms, limit)?;
            let mut summary = exif_summary(&bytes);
            if let Some(w) = warning {
                summary = format!("{w}   ·   {summary}");
            }
            return Ok((img, summary));
        }
    }
    let linear = sensor.is_some();
    let RawSettings {
        recover,
        camera_colour,
    } = sensor.unwrap_or_default();
    // One decoder per request, no context or pointer crosses threads.
    unsafe {
        let new_context = || -> Result<Context, String> {
            let c = libraw_init(0);
            if c.is_null() {
                return Err("LibRaw init failed".into());
            }
            libraw_set_progress_handler(
                c,
                progress,
                std::sync::Arc::as_ptr(cancel).cast_mut().cast(),
            );
            Ok(Context(c))
        };
        let mut ctx = new_context()?;
        let mut c = ctx.0;
        if stream {
            ctx.open_path(path)?;
        } else {
            check(libraw_open_buffer(c, bytes.as_ptr(), bytes.len()))?;
        }
        let (w, h) = (libraw_get_raw_width(c), libraw_get_raw_height(c));
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 100_000_000 {
            return Err("Unsupported sensor dimensions".into());
        }
        let mut model = [0u8; 64];
        let mut values = [0f32; 4];
        let flip = grainstride_metadata(c, model.as_mut_ptr(), values.as_mut_ptr());
        let [iso, aperture, seconds, mm] = values;
        let mut parts = vec![
            String::from_utf8_lossy(model.split(|b| *b == 0).next().unwrap())
                .trim_end_matches(char::from(0))
                .trim()
                .to_owned(),
        ];
        if preview {
            // Reuse the open RAW handle. Never open the original again for a caption.
            let mut lens = [0u8; 448];
            let mut crop = 0.;
            let mut nikon = 0;
            grainstride_lens(c, lens.as_mut_ptr(), &mut crop, &mut nikon);
            for slot in [&lens[..128], &lens[128..256]] {
                let name =
                    String::from_utf8_lossy(slot.split(|b| *b == 0).next().unwrap_or_default());
                if !name.trim().is_empty() {
                    parts.push(name.trim().to_owned());
                    break;
                }
            }
        }
        if iso > 0. {
            parts.push(format!("ISO {iso:.0}"))
        }
        if aperture > 0. {
            parts.push(format!("f/{aperture:.1}"))
        }
        if seconds > 0. {
            parts.push(if seconds < 0.5 {
                format!("1/{:.0} s", 1. / seconds)
            } else {
                format!("{seconds} s")
            })
        }
        if mm > 0. {
            parts.push(format!("{mm:.0} mm"))
        }
        let orientation = if preview {
            match flip {
                1 => Orientation::FlipHorizontal,
                2 => Orientation::FlipVertical,
                3 => Orientation::Rotate180,
                4 => Orientation::Rotate90FlipH,
                5 => Orientation::Rotate270,
                6 => Orientation::Rotate90,
                7 => Orientation::Rotate270FlipH,
                _ => Orientation::NoTransforms,
            }
        } else {
            Orientation::NoTransforms
        };
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        if stream
            && preview
            && !linear
            && let Some((edge, size)) = limit.as_mut()
            && matches!(
                extension(path).as_str(),
                "nef" | "nrw" | "arw" | "cr2" | "orf" | "raf"
            )
        {
            let mut item = [0; 6];
            if grainstride_small_preview(c, *edge, item.as_mut_ptr()) != 0
                && let Some((image, dimensions)) =
                    small_raw_preview(&mut file, len, item, orientation, *edge, cancel)
            {
                **size = Some(dimensions);
                return Ok((image, parts.join("   ·   ")));
            }
            if crate::speed::cancelled(cancel) {
                return Err("Superseded".into());
            }
        }
        let mut baseline_ev = if linear && camera_colour {
            grainstride_dng_baseline(c)
        } else {
            0.
        };
        let mut err = 0;
        let p = if preview {
            check(libraw_unpack_thumb(c))?;
            libraw_dcraw_make_mem_thumb(c, &mut err)
        } else {
            if linear {
                grainstride_linear(c, recover.into(), camera_colour.into());
            }
            if !linear && let Some((edge, _)) = &limit {
                grainstride_dng_preview(c, *edge);
            }
            let status = libraw_unpack(c);
            if status == LIBRAW_FILE_UNSUPPORTED
                && matches!(extension(path).as_str(), "nef" | "dng")
            {
                // Keep the original camera metadata. Replace only the unsupported
                // sensor stream with an in-memory DNG. Never run on thumbnail reads.
                drop(ctx);
                if crate::speed::cancelled(cancel) {
                    return Err("Superseded".into());
                }
                if stream {
                    bytes.reserve_exact(len as usize + 1);
                    std::fs::File::open(path)
                        .map_err(|e| e.to_string())?
                        .take(MAX as u64 + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|e| e.to_string())?;
                    if bytes.len() != len as usize {
                        return Err("RAW changed while opening".into());
                    }
                }
                bytes = std::panic::catch_unwind(|| {
                    if extension(path) == "nef" {
                        nikon_he(bytes, cancel)
                    } else {
                        jxl_dng::expand(bytes, cancel)
                    }
                })
                .map_err(|_| "Damaged compressed RAW")??;
                ctx = new_context()?;
                c = ctx.0;
                check(libraw_open_buffer(c, bytes.as_ptr(), bytes.len()))?;
                if linear {
                    if camera_colour {
                        baseline_ev = grainstride_dng_baseline(c);
                    }
                    grainstride_linear(c, recover.into(), camera_colour.into());
                }
                check(libraw_unpack(c))?;
            } else {
                check(status)?;
            }
            if let Some(slot) = white {
                let mut values = [0f32; 15 + 64 * 4];
                grainstride_as_shot(c, values.as_mut_ptr());
                *slot = as_shot::estimate(&values);
            }
            // Both the original and a reopened lossless wrapper arrive here.
            // Match the camera balance used by Develop on the display path.
            if !linear {
                grainstride_display(c);
            }
            check(libraw_dcraw_process(c))?;
            libraw_dcraw_make_mem_image(c, &mut err)
        };
        if p.is_null() {
            return Err(format!("LibRaw output error {err}"));
        }
        let _guard = Output(p);
        check(err)?;
        let headroom = if recover { grainstride_headroom(c) } else { 1. };
        // LibRaw allocates the result separately. Free the decoder and file
        // before expanding a JPEG or making the owned RGB copy.
        if !baseline {
            drop(ctx);
            drop(bytes);
        }
        let b = &*p;
        let n = b.len as usize;
        if n == 0 || n > (if linear { 600 } else { 384 }) << 20 {
            return Err("Output too large".into());
        }
        let data = slice::from_raw_parts(ptr::addr_of!((*p).data).cast::<u8>(), n);
        let image = match b.kind {
            1 => standard(data, orientation, limit).map(|(img, w)| {
                if let Some(w) = w {
                    parts.push(w)
                }
                img
            }),
            2 if b.channels == 1
                && linear
                && b.bits == 16
                && n == b.w as usize * b.h as usize * 2 =>
            {
                let samples: Vec<_> = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|v| [u16::from_ne_bytes(*v); 3])
                    .collect();
                image::ImageBuffer::from_raw(b.w.into(), b.h.into(), samples)
                    .map(DynamicImage::ImageRgb16)
                    .ok_or("Malformed monochrome RAW".into())
            }
            2 if b.channels == 1 && !linear && b.bits == 8 && n == b.w as usize * b.h as usize => {
                let mut mono = DynamicImage::ImageLuma8(
                    image::GrayImage::from_raw(b.w.into(), b.h.into(), data.to_vec())
                        .ok_or("Malformed monochrome RAW")?,
                );
                mono.apply_orientation(orientation);
                Ok(mono)
            }
            2 if linear
                && b.bits == 16
                && b.channels == 3
                && n == b.w as usize * b.h as usize * 6 =>
            {
                let mut samples = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_ne_bytes)
                    .collect::<Vec<_>>();
                if recover {
                    restore_midtones(&mut samples, headroom, cancel)?;
                }
                if camera_colour {
                    crate::develop::camera_colour::apply(&mut samples, baseline_ev, cancel)?;
                }
                image::ImageBuffer::from_raw(b.w.into(), b.h.into(), samples)
                    .map(DynamicImage::ImageRgb16)
                    .ok_or("Malformed sensor output".into())
            }
            2 if b.bits == 8 && b.channels == 3 && n == b.w as usize * b.h as usize * 3 => {
                RgbImage::from_raw(b.w.into(), b.h.into(), data.to_vec())
                    .map(|rgb| {
                        let mut img = DynamicImage::ImageRgb8(rgb);
                        img.apply_orientation(orientation);
                        img
                    })
                    .ok_or("Malformed bitmap".into())
            }
            _ => Err("Unsupported preview encoding".to_string()),
        }?;
        Ok((image, parts.join("   ·   ")))
    }
}
// Restore the original linear gain up to the shoulder. Beyond that point
// use a rational roll-off with a continuous slope, mapping peak to white.
// One gain for the triplet avoids clipping channels independently.
fn restore_midtones(
    samples: &mut [u16],
    headroom: f32,
    cancel: &crate::speed::Cancel,
) -> Result<(), String> {
    if !headroom.is_finite() || !(1.0001..=16.).contains(&headroom) {
        return Ok(());
    }
    let knee = 0.65;
    let gains: Vec<_> = (0..=65535)
        .map(|v| {
            let x = v as f32 / 65535.;
            let excess = x * headroom - knee;
            if excess <= 0. {
                headroom
            } else {
                let slope = 1. / (1. - knee) - 1. / (headroom - knee);
                (knee + excess / (1. + slope * excess)) / x
            }
        })
        .collect();
    for block in samples.chunks_mut(3 * 65536) {
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        for rgb in block.as_chunks_mut::<3>().0 {
            let gain = gains[rgb[0].max(rgb[1]).max(rgb[2]) as usize];
            for v in rgb {
                *v = (*v as f32 * gain + 0.5) as u16;
            }
        }
    }
    Ok(())
}

#[test]
fn sensor_shoulder_preserves_dark_gain_and_highlight_hue() {
    let mut ramp: Vec<u16> = (0..=u16::MAX).flat_map(|x| [x, x / 2, 0]).collect();
    restore_midtones(&mut ramp, 2., &Default::default()).unwrap();
    let pixels = ramp.as_chunks::<3>().0;
    assert_eq!(pixels[12500], [25000, 12500, 0]);
    assert_eq!(pixels[65535][0], 65535);
    assert!(pixels.windows(2).all(|p| p[0][0] <= p[1][0]));
    assert!(pixels[40000][0] < pixels[50000][0]);
    assert!(pixels[40000][0].abs_diff(pixels[40000][1] * 2) <= 1);
}

#[test]
#[ignore = "Uses five RAW samples"]
fn sensor_recovery_families() {
    let mut improved = 0;
    for path in files(Path::new("samples"))
        .unwrap()
        .into_iter()
        .filter(|p| raw(p))
    {
        let measure = |recover| {
            let img = linear_for(&path, &Default::default(), recover).unwrap();
            let clipped = img.pixels().filter(|p| p.0.contains(&65535)).count();
            let mean = img.as_raw().iter().map(|&v| v as u64).sum::<u64>() as f64
                / img.as_raw().len() as f64;
            (clipped, mean, img.dimensions())
        };
        let a = measure(false);
        let b = measure(true);
        println!("{} original {a:?} recovered {b:?}", path.display());
        assert_eq!(a.2, b.2);
        assert!((0.7..1.3).contains(&(b.1 / a.1)));
        improved += usize::from(b.0 < a.0);
    }
    assert!(improved > 0);
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
#[ignore = "requires setup.ps1 -Samples"]
fn unchanged_pixels() {
    let paths = files(Path::new("samples")).unwrap();
    assert_eq!(paths.len(), 5);
    for path in paths {
        for preview in [true, false] {
            let original = load_with_policy(&path, preview, true).unwrap();
            let optimized = load_with_policy(&path, preview, false).unwrap();
            assert!(
                original == optimized,
                "Pixel mismatch for {path:?} preview={preview}"
            );
            if !preview {
                drop(original);
                let native = optimized.0.into_rgb8();
                let neutral = linear(&path, &Default::default()).unwrap();
                assert_eq!(native.dimensions(), neutral.dimensions());
                let transfer = crate::develop::transfer();
                let mut total = 0u64;
                let mut samples = 0u64;
                for (&display, &light) in native.as_raw().iter().zip(neutral.as_raw()).step_by(101)
                {
                    let expected = ((transfer[light as usize] as u32 + 128) / 257) as u8;
                    total += u64::from(display.abs_diff(expected));
                    samples += 1;
                }
                let mean = total as f64 / samples as f64;
                println!(
                    "{} native detail mean channel error {mean:.3}",
                    extension(&path)
                );
                assert!(
                    mean <= 2.,
                    "Native detail differs from neutral RGB for {path:?}: {mean}"
                );
            }
        }
    }
}

// A single still-image path for browsing, development and export on every OS.
fn container_image(bytes: &[u8], avif: bool, full: bool) -> Result<DynamicImage, String> {
    container_at(bytes, avif, full, None)
}

// Average 2x2 blocks directly in the decoded plane. Chroma can have an
// odd final row or column even for an even-sized 4:2:0 primary image.
fn shrink_plane(plane: &mut Vec<i32>, w: usize, h: usize) {
    let mut dst = 0;
    for y in (0..h).step_by(2) {
        let row = y * w;
        let next = (y + 1).min(h - 1) * w;
        for x in (0..w).step_by(2) {
            let right = (x + 1).min(w - 1);
            plane[dst] =
                (plane[row + x] + plane[row + right] + plane[next + x] + plane[next + right] + 2)
                    / 4;
            dst += 1;
        }
    }
    plane.truncate(dst);
}

#[test]
fn heic_plane_box_filter_keeps_odd_edges() {
    let mut data = (1..=9).collect();
    shrink_plane(&mut data, 3, 3);
    assert_eq!(data, [3, 5, 8, 9]);
}

fn container_at(
    bytes: &[u8],
    avif: bool,
    full: bool,
    limit: Option<(u32, &mut Option<(u32, u32)>)>,
) -> Result<DynamicImage, String> {
    use avif_decode::Image;
    let check = |w: usize, h: usize| {
        if w == 0 || h == 0 || w > 20000 || h > 20000 || w * h > 96_000_000 {
            Err("HEIF image exceeds the size limit".to_owned())
        } else {
            Ok((w as u32, h as u32))
        }
    };
    if !avif {
        let mut frame = heic_decoder::decode(bytes).map_err(|e| format!("HEIF: {e}"))?;
        let original = check(frame.width, frame.height)?;
        // The container has already applied crop and rotation. For opaque
        // grid tiles avoid color-converting a full-resolution phone photo.
        if let Some((edge, size)) = limit
            && (1..=224).contains(&edge)
            && frame.alpha.is_none()
            && frame.chroma_format_idc == 1
        {
            while frame.width.max(frame.height) >= edge as usize * 4
                && frame.width == frame.cb_width * 2
                && frame.height == frame.cb_height * 2
            {
                shrink_plane(&mut frame.y, frame.width, frame.height);
                shrink_plane(&mut frame.cb, frame.cb_width, frame.cb_height);
                shrink_plane(&mut frame.cr, frame.cb_width, frame.cb_height);
                frame.width /= 2;
                frame.height /= 2;
                frame.cb_width = frame.cb_width.div_ceil(2);
                frame.cb_height = frame.cb_height.div_ceil(2);
                *size = Some(original);
            }
        }
        let (w, h) = check(frame.width, frame.height)?;
        macro_rules! unpack {
            ($convert:ident,$variant:ident) => {{
                let pixels = frame.$convert().map_err(|e| e.to_string())?.data;
                image::ImageBuffer::from_raw(w, h, pixels)
                    .map(DynamicImage::$variant)
                    .ok_or_else(|| "Invalid HEIF pixels".into())
            }};
        }
        return match (frame.alpha.is_some(), full && frame.bit_depth_luma > 8) {
            (false, false) => unpack!(to_rgb8, ImageRgb8),
            (false, true) => unpack!(to_rgb16, ImageRgb16),
            (true, false) => unpack!(to_rgba8, ImageRgba8),
            (true, true) => unpack!(to_rgba16, ImageRgba16),
        };
    }
    let frame = avif_decode::Decoder::from_avif(bytes)
        .and_then(|d| d.to_image())
        .map_err(|e| format!("AVIF: {e}"))?;
    macro_rules! convert {
        ($i:ident,$variant:ident,$pixel:ident,$p:ident,$values:expr) => {{
            let (w, h) = check($i.width(), $i.height())?;
            // Consume packed pixels in order so Vec can reuse the decoder's
            // allocation. Keep 16-bit samples and alpha for the editor.
            let (pixels, _, _) = $i.into_contiguous_buf();
            let samples = pixels
                .into_iter()
                .map(|$p| $values)
                .collect::<Vec<_>>()
                .into_flattened();
            DynamicImage::$variant(
                image::ImageBuffer::from_raw(w, h, samples).ok_or("Invalid AVIF pixels")?,
            )
        }};
    }
    Ok(match frame {
        Image::Rgb8(i) => convert!(i, ImageRgb8, Rgb, p, [p.r, p.g, p.b]),
        Image::Rgb16(i) => convert!(i, ImageRgb16, Rgb, p, [p.r, p.g, p.b]),
        Image::Rgba8(i) => convert!(i, ImageRgba8, Rgba, p, [p.r, p.g, p.b, p.a]),
        Image::Rgba16(i) => convert!(i, ImageRgba16, Rgba, p, [p.r, p.g, p.b, p.a]),
        Image::Gray8(i) => convert!(i, ImageLuma8, Luma, p, [p.value()]),
        Image::Gray16(i) => convert!(i, ImageLuma16, Luma, p, [p.value()]),
    })
}

#[test]
fn secondary_preview_bounds_orientation_and_cancellation() {
    use image::codecs::jpeg::JpegEncoder;
    let mut bytes = vec![0; 20];
    JpegEncoder::new(&mut bytes)
        .encode_image(&RgbImage::new(24, 16))
        .unwrap();
    let len = bytes.len() as u64;
    let item = [20, len as u32 - 20, 24, 16, 6000, 4000];
    let cancel = crate::speed::Cancel::default();
    let read = |item| {
        small_raw_preview(
            &mut std::io::Cursor::new(&bytes),
            len,
            item,
            Orientation::Rotate270,
            24,
            &cancel,
        )
    };
    let (img, size) = read(item).unwrap();
    assert_eq!((img.width(), img.height()), (16, 24));
    assert_eq!(size, (4000, 6000));
    let mut invalid = item;
    invalid[2] += 1;
    assert!(read(invalid).is_none());
    invalid[0] = u32::MAX;
    assert!(read(invalid).is_none());
    let mut truncated = item;
    truncated[1] -= 1;
    assert!(read(truncated).is_none());
    crate::speed::stop(&cancel);
    assert!(read(item).is_none());
}

#[test]
#[ignore = "Requires FASTBRIDGE_RAW_SAMPLES containing Nikon NEFs"]
fn secondary_preview_fixtures() {
    let dir = std::env::var_os("FASTBRIDGE_RAW_SAMPLES").unwrap();
    let mut count = 0;
    for file in files(Path::new(&dir))
        .unwrap()
        .into_iter()
        .filter(|p| extension(p) == "nef")
        .take(12)
    {
        let context = header(&file).unwrap();
        for edge in [224, 1024] {
            let mut item = [0; 6];
            // SAFETY: a live LibRaw context and space for six u32 fields.
            if unsafe { grainstride_small_preview(context.0, edge, item.as_mut_ptr()) } == 0 {
                continue;
            }
            let mut size = None;
            let (img, _) = browse(&file, edge, &Default::default(), &mut size).unwrap();
            let (reference, _) = controlled(&file, true, &Default::default()).unwrap();
            let source = (reference.width(), reference.height());
            assert_eq!(size, Some(source));
            let small = img.thumbnail(48, 48).to_rgb8();
            let expected = reference.thumbnail(48, 48).to_rgb8();
            let err = small
                .pixels()
                .map(|p| p.0)
                .zip(expected.pixels().map(|p| p.0))
                .flat_map(|(a, b)| std::array::from_fn::<_, 3, _>(|i| a[i].abs_diff(b[i]) as u64))
                .sum::<u64>() as f64
                / small.len() as f64;
            println!(
                "edge {edge}, alternate {}x{}, source {source:?}, mean error {err:.2}",
                item[2], item[3]
            );
            assert!(err < 20.);
            count += 1;
        }
    }
    assert!(count > 0, "No matching secondary JPEGs");
}

#[test]
fn damaged_he_is_rejected() {
    assert!(nikon_he(b"II*\0broken".to_vec(), &Default::default()).is_err());
}

#[test]
fn local_raw_editor_samples() {
    let Some(dir) = std::env::var_os("FASTBRIDGE_RAW_SAMPLES") else {
        return;
    };
    let mut count = 0;
    let mut errors = Vec::new();
    for path in files(Path::new(&dir))
        .unwrap()
        .into_iter()
        .filter(|p| raw(p))
    {
        let mut white = None;
        let start = std::time::Instant::now();
        match editor_source(
            &path,
            &Default::default(),
            RawSettings {
                recover: true,
                camera_colour: true,
            },
            Some(&mut white),
        ) {
            Ok(img) => {
                let samples = img.as_raw();
                assert!(
                    samples.iter().step_by(101).any(|s| *s != samples[0]),
                    "Uniform image {path:?}"
                );
                println!(
                    "{:?} {:?} {:?} {:?}",
                    path.file_name().unwrap(),
                    img.dimensions(),
                    white.map(|v| v.kelvin),
                    start.elapsed()
                );
                count += 1;
            }
            Err(e) => errors.push((path, e)),
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
    assert!(count > 0);
}

#[cfg(all(test, windows))]
pub(crate) fn profile_thumbnail(path: &Path) -> Vec<u8> {
    // Match the native Browse input. Keep the output alive through the copy.
    unsafe {
        let handle = libraw_init(0);
        assert!(!handle.is_null());
        let ctx = Context(handle);
        ctx.open_path(path).unwrap();
        check(libraw_unpack_thumb(ctx.0)).unwrap();
        let mut err = 0;
        let p = libraw_dcraw_make_mem_thumb(ctx.0, &mut err);
        assert!(!p.is_null());
        let _guard = Output(p);
        check(err).unwrap();
        assert_eq!((*p).kind, 1);
        let n = (*p).len as usize;
        assert!(n > 0 && n < 32 << 20);
        slice::from_raw_parts(ptr::addr_of!((*p).data).cast::<u8>(), n).to_vec()
    }
}
