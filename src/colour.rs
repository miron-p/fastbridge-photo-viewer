//! ICC transforms run at decode or export. One short buffer per transform,
//! never a full second decoded image. The current working space stays sRGB.
use crate::develop::Linear;
mod display;
pub(crate) mod proof;
pub(crate) use display::{Preview, Stamp};
use image::DynamicImage;
use moxcms::{ColorProfile, DataColorSpace, Layout};
use serde::{Deserialize, Serialize};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    format!("ICC profile: {e}")
}
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Space {
    #[default]
    Srgb,
    P3,
    Adobe,
}
impl Space {
    fn profile(self) -> ColorProfile {
        match self {
            Self::Srgb => ColorProfile::new_srgb(),
            Self::P3 => ColorProfile::new_display_p3(),
            Self::Adobe => ColorProfile::new_adobe_rgb(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB",
            Self::P3 => "Display P3",
            Self::Adobe => "Adobe RGB",
        }
    }
    pub fn bytes(self) -> Result<Vec<u8>> {
        // The encoder timestamps the header. Reuse an identical profile for a batch.
        static PROFILES: [std::sync::OnceLock<Result<Vec<u8>>>; 3] =
            [const { std::sync::OnceLock::new() }; 3];
        PROFILES[self as usize]
            .get_or_init(|| self.profile().encode().map_err(err))
            .clone()
    }
    pub fn convert(self, img: &mut Linear) -> Result<()> {
        if self != Self::Srgb {
            convert16(
                img.as_mut(),
                Layout::Rgb,
                &Space::Srgb.profile(),
                &self.profile(),
            )?;
        }
        Ok(())
    }
}
fn convert16(
    data: &mut [u16],
    layout: Layout,
    src: &ColorProfile,
    dst: &ColorProfile,
) -> Result<()> {
    let op = src
        .create_transform_16bit(layout, dst, layout, Default::default())
        .map_err(err)?;
    let mut line = vec![0; data.len().min(12288)];
    for chunk in data.chunks_mut(12288) {
        let out = &mut line[..chunk.len()];
        op.transform(chunk, out).map_err(err)?;
        chunk.copy_from_slice(out);
    }
    Ok(())
}
pub fn apply(img: &mut DynamicImage, bytes: Option<&[u8]>) -> Result<()> {
    let Some(bytes) = bytes else { return Ok(()) };
    if bytes.len() > 4 << 20 {
        return Err("ICC profile exceeds 4 MiB".into());
    }
    let src = ColorProfile::new_from_slice(bytes).map_err(err)?;
    if src.color_space != DataColorSpace::Rgb {
        return Err("Unsupported non-RGB ICC profile".into());
    }
    let dst = Space::Srgb.profile();
    let (data, layout): (&mut [u8], _) = match img {
        DynamicImage::ImageRgb8(i) => (i.as_mut(), Layout::Rgb),
        DynamicImage::ImageRgba8(i) => (i.as_mut(), Layout::Rgba),
        DynamicImage::ImageRgb16(i) => return convert16(i.as_mut(), Layout::Rgb, &src, &dst),
        DynamicImage::ImageRgba16(i) => return convert16(i.as_mut(), Layout::Rgba, &src, &dst),
        _ => return Err("Unsupported ICC image layout".into()),
    };
    let op = src
        .create_transform_8bit(layout, &dst, layout, Default::default())
        .map_err(err)?;
    let mut line = vec![0; data.len().min(12288)];
    for chunk in data.chunks_mut(12288) {
        let out = &mut line[..chunk.len()];
        op.transform(chunk, out).map_err(err)?;
        chunk.copy_from_slice(out);
    }
    Ok(())
}
// The UI thread owns the display conversion. Never bake monitor values into proxies or exports.
thread_local! {static MONITOR:std::cell::RefCell<Option<std::sync::Arc<moxcms::Transform8BitExecutor>>>=const{std::cell::RefCell::new(None)};}
pub fn monitor(path: Option<&std::path::Path>) -> Result<()> {
    let op = path.map(read_profile).transpose()?;
    display::install(op);
    MANUAL.set(path.is_some());
    TRACK.with_borrow_mut(|s| {
        *s = Tracking::default();
    });
    Ok(())
}
type DisplayOp = std::sync::Arc<moxcms::Transform8BitExecutor>;

/// Scope editor conversions to the current viewport without bumping the root
/// display revision, which would otherwise invalidate the whole browser grid.
#[derive(Default)]
pub(crate) struct ViewportProfile {
    tracker: Tracking,
    manual: bool,
}
pub(crate) struct RestoreDisplay(Option<DisplayOp>);
impl Drop for RestoreDisplay {
    fn drop(&mut self) {
        MONITOR.set(self.0.take());
    }
}
impl ViewportProfile {
    pub(crate) fn enter(&mut self, ctx: &crate::egui::Context) -> (RestoreDisplay, bool) {
        let manual = MANUAL.get();
        let switched = manual != self.manual;
        self.manual = manual;
        let changed = !manual && self.tracker.update(ctx, None);
        let previous = if manual {
            MONITOR.with_borrow(Clone::clone)
        } else {
            MONITOR.replace(self.tracker.op.clone())
        };
        (RestoreDisplay(previous), switched || changed)
    }
}
fn read_profile(p: &std::path::Path) -> Result<DisplayOp> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(p)
        .map_err(err)?
        .take((4 << 20) + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    from_bytes(&bytes)
}
fn from_bytes(bytes: &[u8]) -> Result<DisplayOp> {
    if bytes.len() > 4 << 20 {
        return Err("Display ICC exceeds 4 MiB".into());
    }
    let profile = ColorProfile::new_from_slice(bytes).map_err(err)?;
    if profile.color_space != DataColorSpace::Rgb {
        return Err("Select an RGB monitor profile".into());
    }
    ColorProfile::new_srgb()
        .create_transform_8bit(Layout::Rgba, &profile, Layout::Rgba, Default::default())
        .map_err(err)
}
#[cfg(target_os = "linux")]
mod x11;
#[derive(Default)]
struct Tracking {
    checked: Option<std::time::Instant>,
    position: Option<[i32; 2]>,
    op: Option<DisplayOp>,
    #[cfg(windows)]
    selected: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    #[cfg(target_os = "linux")]
    linux: x11::Probe,
}
thread_local! {
    static TRACK: std::cell::RefCell<Tracking> = Default::default();
    static MANUAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
}

#[cfg(windows)]
fn display_profile(point: [i32; 2], window: Option<isize>) -> Option<std::path::PathBuf> {
    use std::{ffi::c_void, os::windows::ffi::OsStringExt};
    type Handle = *mut c_void;
    #[repr(C)]
    struct Info {
        size: u32,
        bounds: [i32; 4],
        work: [i32; 4],
        flags: u32,
        device: [u16; 32],
    }
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MonitorFromPoint(point: Point, flags: u32) -> Handle;
        fn MonitorFromWindow(window: Handle, flags: u32) -> Handle;
        fn GetMonitorInfoW(m: Handle, info: *mut Info) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateDCW(
            driver: *const u16,
            device: *const u16,
            out: *const u16,
            mode: *const c_void,
        ) -> Handle;
        fn GetICMProfileW(dc: Handle, size: *mut u32, name: *mut u16) -> i32;
        fn DeleteDC(dc: Handle) -> i32;
    }
    // SAFETY: MONITORINFOEXW and POINT have C layout. All string buffers
    // are live throughout the calls. Release the DC before returning.
    unsafe {
        let m = if let Some(hwnd) = window {
            MonitorFromWindow(hwnd as Handle, 2)
        } else {
            MonitorFromPoint(
                Point {
                    x: point[0],
                    y: point[1],
                },
                2,
            )
        };
        let mut info = Info {
            size: std::mem::size_of::<Info>() as u32,
            bounds: [0; 4],
            work: [0; 4],
            flags: 0,
            device: [0; 32],
        };
        if m.is_null() || GetMonitorInfoW(m, &mut info) == 0 || !info.device.contains(&0) {
            return None;
        }
        let dc = CreateDCW(
            info.device.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        if dc.is_null() {
            return None;
        }
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        let ok = GetICMProfileW(dc, &mut len, name.as_mut_ptr());
        DeleteDC(dc);
        if ok == 0 || name[0] == 0 {
            return None;
        }
        Some(std::ffi::OsString::from_wide(&name[..name.iter().position(|v| *v == 0)?]).into())
    }
}
fn physical(p: crate::egui::Pos2, scale: f32) -> [i32; 2] {
    [(p.x * scale).round() as i32, (p.y * scale).round() as i32]
}
impl Tracking {
    fn update(&mut self, ctx: &crate::egui::Context, _window: Option<isize>) -> bool {
        let scale = ctx.pixels_per_point();
        let position = ctx.input(|i| i.viewport().outer_rect.map(|r| physical(r.center(), scale)));
        let moved = self.position != position;
        let wait = std::time::Duration::from_millis(if moved { 125 } else { 2500 });
        let due = self.checked.is_none_or(|t| t.elapsed() >= wait);
        if due {
            self.checked = Some(std::time::Instant::now());
            self.position = position;
        } else if moved {
            ctx.request_repaint_after(wait);
        }
        #[cfg(windows)]
        if due && (position.is_some() || _window.is_some()) {
            let next = display_profile(position.unwrap_or_default(), _window).map(|p| {
                let stamp = p.metadata().and_then(|m| m.modified()).ok();
                (p, stamp)
            });
            if next != self.selected {
                self.op = next.as_ref().and_then(|(p, _)| read_profile(p).ok());
                self.selected = next;
                return true;
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(op) = self.linux.update(ctx, position, due) {
            self.op = op;
            return true;
        }
        false
    }
}
pub fn follow_monitor(ctx: &crate::egui::Context, _frame: &eframe::Frame) -> bool {
    if MANUAL.get() {
        return display::main_changed();
    }
    #[cfg(windows)]
    let window = {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        _frame.window_handle().ok().and_then(|w| match w.as_raw() {
            RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
            _ => None,
        })
    };
    #[cfg(not(windows))]
    let window = None;
    TRACK.with_borrow_mut(|s| {
        if s.update(ctx, window) {
            display::install(s.op.clone());
        }
        display::main_changed()
    })
}
// The GPU exposure pass takes sRGB input. Applying it to pixels already
// transformed for a monitor would disagree with detached panes.
pub fn gpu_exposure_compatible(ev: f32) -> bool {
    ev == 0. || MONITOR.with_borrow(Option::is_none)
}
pub fn mapped(img: &image::RgbaImage) -> Option<image::RgbaImage> {
    MONITOR.with_borrow(|op| {
        let op = op.as_ref()?;
        let mut target = image::RgbaImage::new(img.width(), img.height());
        op.transform(img.as_raw(), target.as_mut()).ok()?;
        Some(target)
    })
}
pub fn texture(img: &crate::egui::ColorImage) -> Option<crate::egui::ColorImage> {
    MONITOR.with_borrow(|op| {
        let op = op.as_ref()?;
        let mut out = img.clone();
        let mut input = [0u8; 4096];
        let mut bytes = [0u8; 4096];
        for chunk in out.pixels.chunks_mut(1024) {
            let n = chunk.len() * 4;
            for (p, c) in chunk.iter().zip(input.as_chunks_mut::<4>().0.iter_mut()) {
                c.copy_from_slice(&p.to_array());
            }
            op.transform(&input[..n], &mut bytes[..n]).ok()?;
            for (p, c) in chunk.iter_mut().zip(bytes.as_chunks::<4>().0.iter()) {
                *p = crate::C::from_rgb(c[0], c[1], c[2]);
            }
        }
        Some(out)
    })
}
pub fn for_display(img: crate::egui::ColorImage) -> crate::egui::ColorImage {
    texture(&img).unwrap_or(img)
}
/// Own one preview per secondary viewport. Never replace the main transform
/// while another window's UI is being painted.
#[derive(Default)]
pub(crate) struct ViewportTexture {
    tracker: Tracking,
    manual: Option<DisplayOp>,
    cached: Option<(u64, usize, f32, crate::egui::TextureHandle)>,
}
impl ViewportTexture {
    pub fn get(
        &mut self,
        ctx: &crate::egui::Context,
        img: &image::RgbaImage,
        generation: u64,
        ev: f32,
    ) -> crate::egui::TextureHandle {
        let changed = if MANUAL.get() {
            let manual = MONITOR.with_borrow(Clone::clone);
            let changed = match (&manual, &self.manual) {
                (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            self.manual = manual;
            changed
        } else {
            let reset = self.manual.take().is_some();
            if reset {
                self.tracker = Tracking::default();
            }
            self.tracker.update(ctx, None) || reset
        };
        let ptr = img.as_raw().as_ptr() as usize;
        if !changed
            && let Some((g, id, e, t)) = &self.cached
            && (*g, *id, *e) == (generation, ptr, ev)
        {
            return t.clone();
        }
        let adjusted = (ev != 0.).then(|| crate::gpu::cpu(img, ev));
        let original = adjusted.as_ref().unwrap_or(img);
        let mapped = self
            .manual
            .as_ref()
            .or(self.tracker.op.as_ref())
            .and_then(|op| {
                let mut out = image::RgbaImage::new(original.width(), original.height());
                op.transform(original.as_raw(), out.as_mut()).ok()?;
                Some(out)
            });
        let t = ctx.load_texture(
            "auxiliary image",
            crate::library::tile(mapped.as_ref().unwrap_or(original)),
            Default::default(),
        );
        self.cached = Some((generation, ptr, ev, t.clone()));
        t
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_coordinates_preserve_signed_physical_pixels() {
        let at = crate::egui::pos2(-1400., 380.);
        assert_eq!(physical(at / 1.5, 1.5), [-1400, 380]);
        assert_eq!(physical(at / 2., 2.), [-1400, 380]);
    }
    #[test]
    fn display_does_not_change_source() {
        let path = std::env::temp_dir().join(format!(
            "FastBridge-{}-{}.icc",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        use std::io::Write;
        std::fs::File::create_new(&path)
            .unwrap()
            .write_all(&Space::P3.bytes().unwrap())
            .unwrap();
        monitor(Some(&path)).unwrap();
        let img = image::RgbaImage::from_pixel(61, 52, image::Rgba([255, 0, 0, 255]));
        let out = mapped(&img).unwrap();
        assert_ne!(out, img);
        let tile = crate::library::tile(&img);
        let other = texture(&tile).unwrap();
        assert_eq!(other.pixels.last().unwrap().to_array(), out[(60, 51)].0);
        monitor(None).unwrap();
        assert!(mapped(&img).is_none());
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn tagged_patch_roundtrip() {
        for space in [Space::Srgb, Space::P3, Space::Adobe] {
            let mut img = Linear::from_pixel(100, 50, image::Rgb([42000, 20100, 10500]));
            let original = img[(0, 0)];
            space.convert(&mut img).unwrap();
            if space != Space::Srgb {
                assert_ne!(original, img[(0, 0)]);
            }
            let mut tagged = DynamicImage::ImageRgb16(img);
            apply(&mut tagged, Some(&space.bytes().unwrap())).unwrap();
            let p = tagged.as_rgb16().unwrap()[(99, 49)];
            for (a, b) in p.0.into_iter().zip(original.0) {
                assert!(a.abs_diff(b) < 160, "{space:?} {a} {b}");
            }
        }
    }
}
