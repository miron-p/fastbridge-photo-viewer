//! Window layouts store geometry, view names and linking choices, never photos or edits.
use super::*;
use egui::{ViewportCommand as Cmd, ViewportId};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
struct Bounds {
    // Desktop coordinates may be negative. Store physical origin separately
    // from logical dimensions so display scaling does not move the window.
    origin: [f32; 2],
    size: [f32; 2],
    #[serde(default)]
    maximized: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Layout {
    windows: [Option<Bounds>; 4],
    follow: bool,
    linked: bool,
    #[serde(default)]
    views: Option<[String; 5]>,
}
// Repaint frequency varies with decoding and monitor refresh. Give the
// window manager real time to map a new or previously hidden companion.
pub(super) struct Recall {
    layout: Layout,
    until: Option<std::time::Instant>,
    requested: [bool; 4],
}
impl Recall {
    fn new(layout: Layout) -> Self {
        Self {
            layout,
            until: None,
            requested: [false; 4],
        }
    }
}

const LIBRARY: &str = "studio-layouts-v2";

#[derive(Default, Clone, Serialize, Deserialize)]
struct Library(Vec<(String, Layout)>);
impl Library {
    fn load() -> Result<Self, String> {
        Self::read(&desk::db()?)
    }

    fn read(db: &rusqlite::Connection) -> Result<Self, String> {
        // An explicitly empty library means the user removed the last entry.
        if let Some(saved) = desk::get::<Option<Self>>(db, LIBRARY)? {
            return Ok(saved);
        }
        let previous = desk::get::<Layout>(db, "studio-layout-v1")?;
        Ok(if previous.windows.iter().any(Option::is_some) {
            Self(vec![("Saved layout".into(), previous)])
        } else {
            Self::default()
        })
    }

    fn accepts(&self, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty()
            && name.chars().count() <= 48
            && !name.chars().any(char::is_control)
            && !self
                .0
                .iter()
                .any(|(s, _)| s.to_lowercase() == name.to_lowercase())
    }
}
#[derive(Default, Clone)]
struct LayoutMenu {
    library: Option<Library>,
    name: String,
    error: String,
}

// Keep saved entries unchanged if a write fails.
impl LayoutMenu {
    fn save(&mut self, next: Library) -> bool {
        match desk::db().and_then(|db| desk::put(&db, LIBRARY, &next)) {
            Ok(()) => {
                self.error.clear();
                self.library = Some(next);
                self.name.clear();
                true
            }
            Err(error) => {
                self.error = error;
                false
            }
        }
    }
}
fn ids() -> [ViewportId; 4] {
    [
        ViewportId::ROOT,
        viewport(),
        ViewportId::from_hash_of("studio-live"),
        ViewportId::from_hash_of("fastbridge-browse-2"),
    ]
}
const NAMES: [&str; 4] = ["Main", "Develop", "Live preview", "Browse 2"];
fn bounds(ctx: &egui::Context, id: ViewportId) -> Option<Bounds> {
    let zoom = ctx.zoom_factor();
    ctx.input(|i| {
        let v = i.raw.viewports.get(&id)?;
        if v.minimized == Some(true) || v.fullscreen == Some(true) {
            return None;
        }
        let origin = v.outer_rect?.min.to_vec2() * v.native_pixels_per_point.unwrap_or(1.) * zoom;
        Some(Bounds {
            origin: origin.into(),
            size: v.inner_rect?.size().into(),
            maximized: v.maximized.unwrap_or(false),
        })
    })
}
type Screen = [i32; 4];

#[cfg(any(target_os = "linux", test))]
fn monitor_areas(mut found: Vec<(bool, Screen)>) -> Vec<Screen> {
    found.retain(|(_, [l, t, r, b])| l < r && t < b);
    found.sort_by_key(|&(primary, area)| (!primary, area));
    let mut list = Vec::new();
    for (_, area) in found {
        if !list.contains(&area) {
            list.push(area);
        }
    }
    list
}

#[test]
fn mirrored_outputs_and_disabled_screens_do_not_create_move_targets() {
    let primary = [1920, 0, 3840, 1080];
    let left = [0, 0, 1920, 1080];
    let list = monitor_areas(vec![
        (false, left),
        (false, primary),
        (true, primary),
        (false, [0; 4]),
    ]);
    assert_eq!(list, [primary, left]);
    assert_eq!(fallback(0, &list), Some([1952., 32.]));
}
#[cfg(windows)]
fn screens() -> Vec<Screen> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        size: u32,
        bounds: Screen,
        work: Screen,
        flags: u32,
        device: [u16; 32],
    }
    type Callback = unsafe extern "system" fn(Handle, Handle, *const Screen, isize) -> i32;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetMonitorInfoW(m: Handle, info: *mut Info) -> i32;
        fn EnumDisplayMonitors(
            dc: Handle,
            clip: *const Screen,
            callback: Callback,
            data: isize,
        ) -> i32;
    }
    unsafe extern "system" fn visit(
        monitor: Handle,
        _: Handle,
        rect: *const Screen,
        data: isize,
    ) -> i32 {
        if !rect.is_null() {
            // SAFETY: EnumDisplayMonitors calls synchronously with a RECT valid
            // for the callback. The sole writer is this callback.
            unsafe {
                let mut info = Info {
                    size: std::mem::size_of::<Info>() as u32,
                    ..Default::default()
                };
                // MONITORINFOEXW supplies the usable desktop excluding taskbars.
                let area = if GetMonitorInfoW(monitor, &mut info) != 0 {
                    info.work
                } else {
                    *rect
                };
                (&mut *(data as *mut Vec<(bool, Screen)>)).push(((&*rect)[..2] != [0, 0], area));
            }
        }
        1
    }
    let mut list = Vec::<(bool, Screen)>::with_capacity(4);
    // SAFETY: null DC/clip requests all monitors and list outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            visit,
            &mut list as *mut _ as isize,
        );
    }
    list.sort_by_key(|&(secondary, r)| (secondary, r[0], r[1]));
    list.into_iter().map(|(_, area)| area).collect()
}
#[cfg(not(any(windows, target_os = "linux")))]
fn screens() -> Vec<Screen> {
    Vec::new()
}

// Only queried by explicit Window commands or with a secondary window active.
// Avoid enumerating monitors on the frame path, including during layout retries.
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
use x11::display_list;
#[cfg(not(target_os = "linux"))]
fn display_list(ctx: &egui::Context) -> std::sync::Arc<Vec<Screen>> {
    type Cache = (std::time::Instant, std::sync::Arc<Vec<Screen>>);
    let id = egui::Id::new("studio-displays");
    if let Some((at, list)) = ctx.data(|d| d.get_temp::<Cache>(id))
        && at.elapsed() < std::time::Duration::from_secs(2)
    {
        return list;
    }
    let list = std::sync::Arc::new(screens());
    ctx.data_mut(|d| d.insert_temp(id, (std::time::Instant::now(), list.clone())));
    list
}

fn fallback(index: usize, displays: &[Screen]) -> Option<[f32; 2]> {
    let &[x, y, ..] = displays.first()?;
    let offset = 32. + index as f32 * 24.;
    Some([x as f32 + offset, y as f32 + offset])
}

fn visible(origin: [f32; 2], displays: &[Screen]) -> bool {
    let [x, y] = origin;
    displays.is_empty()
        || displays.iter().any(|&[l, t, r, b]| {
            x + 90. >= l as f32 && x + 30. < r as f32 && y + 12. >= t as f32 && y + 30. < b as f32
        })
}
// A user can deliberately leave a window overhanging a desktop edge.
// Only recover it when no screen has a reachable section of its title bar.
#[cfg(any(windows, target_os = "linux", test))]
fn reachable(window: Bounds, scale: f32, displays: &[Screen]) -> bool {
    let [x, y] = window.origin;
    let right = x + window.size[0] * scale;
    displays.is_empty()
        || displays.iter().any(|&[l, t, r, b]| {
            right.min(r as f32) - x.max(l as f32) >= 80.
                && y + 12. >= t as f32
                && y + 30. < b as f32
        })
}
// Position first, then measure the actual target DPI and title bar. Sending the
// size and maximisation in the same pass can use the previous monitor's scale.
#[derive(Clone, Copy)]
pub(super) struct PendingFit {
    target: Screen,
    requested: Bounds,
    due: std::time::Instant,
}
// A minimised window may report sentinel coordinates. A full-screen window
// reports the size of the whole display. Wait for normal bounds before fitting.
#[derive(Clone, Copy)]
pub(super) struct Restore {
    origin: [f32; 2],
    until: std::time::Instant,
}

fn request_restore(
    ctx: &egui::Context,
    id: ViewportId,
    origin: [f32; 2],
    automatic: Option<&[Screen]>,
) -> Option<Restore> {
    let zoom = ctx.zoom_factor();
    let (minimized, fullscreen) = ctx.input(|i| {
        let v = i.raw.viewports.get(&id)?;
        let minimized = v.minimized == Some(true);
        let fullscreen = v.fullscreen == Some(true);
        if !minimized && !fullscreen {
            return None;
        }
        if let Some(displays) = automatic {
            if minimized || displays.is_empty() {
                return None;
            }
            // Full-screen windows have no title bar and can cover taskbars.
            let scale = v.native_pixels_per_point.unwrap_or(1.) * zoom;
            let rect = v.outer_rect.or(v.inner_rect)?;
            if !rect.is_positive()
                || displays.iter().any(|&[l, t, r, b]| {
                    rect.left() * scale < r as f32
                        && rect.right() * scale > l as f32
                        && rect.top() * scale < b as f32
                        && rect.bottom() * scale > t as f32
                })
            {
                return None;
            }
        }
        Some((minimized, fullscreen))
    })?;
    if minimized {
        ctx.send_viewport_cmd_to(id, Cmd::Minimized(false));
    }
    if fullscreen {
        ctx.send_viewport_cmd_to(id, Cmd::Fullscreen(false));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
    Some(Restore {
        origin,
        until: std::time::Instant::now() + std::time::Duration::from_secs(2),
    })
}

fn fit(mut requested: Bounds, target: Screen, scale: f32, chrome: [f32; 2]) -> Bounds {
    for axis in 0..2 {
        let start = target[axis] as f32;
        let end = target[axis + 2] as f32;
        let available = (end - start - chrome[axis] * scale).max(1.);
        requested.size[axis] = requested.size[axis].min((available / scale).floor().max(1.));
        let extent = ((requested.size[axis] + chrome[axis]) * scale).ceil();
        requested.origin[axis] = requested.origin[axis].clamp(start, (end - extent).max(start));
    }
    requested
}
// A new editor can be taller than a scaled laptop desktop. Let the OS
// account for taskbars and borders. Never fight a later manual resize.
pub(super) fn fit_on_open(ctx: &egui::Context) {
    if ctx.cumulative_pass_nr() != 0 {
        return;
    }
    let oversized = ctx.input(|i| {
        let v = i.viewport();
        if v.minimized == Some(true) || v.maximized == Some(true) || v.fullscreen == Some(true) {
            return false;
        }
        let Some(screen) = v.monitor_size else {
            return false;
        };
        let Some(rect) = v.outer_rect.or(v.inner_rect) else {
            return false;
        };
        screen.min_elem() > 0. && (rect.width() > screen.x || rect.height() > screen.y)
    });
    if oversized {
        ctx.send_viewport_cmd(Cmd::Maximized(true));
    }
}

fn move_to(ctx: &egui::Context, id: ViewportId, [x, y]: [f32; 2]) {
    let scale = ctx.input(|i| {
        i.raw
            .viewports
            .get(&id)
            .and_then(|v| v.native_pixels_per_point)
            .unwrap_or(1.)
    });
    let scale = scale * ctx.zoom_factor();
    ctx.send_viewport_cmd_to(id, Cmd::Maximized(false));
    ctx.send_viewport_cmd_to(id, Cmd::OuterPosition(egui::pos2(x / scale, y / scale)));
}
impl Browser {
    fn place_window(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        requested: Bounds,
        displays: &[Screen],
    ) {
        let id = ids()[index];
        let [x, y] = requested.origin;
        self.studio.restoring[index] = None;
        self.studio.fits[index] = None;
        let target = displays
            .iter()
            .find(|&&[l, t, r, b]| {
                x + 12. >= l as f32
                    && x + 12. < r as f32
                    && y + 12. >= t as f32
                    && y + 12. < b as f32
            })
            .or_else(|| {
                displays
                    .iter()
                    .find(|area| visible(requested.origin, std::slice::from_ref(*area)))
            })
            .or_else(|| displays.first());
        move_to(ctx, id, requested.origin);
        if let Some(&target) = target {
            let wait = std::time::Duration::from_millis(120);
            self.studio.fits[index] = Some(PendingFit {
                requested,
                target,
                due: std::time::Instant::now() + wait,
            });
            ctx.request_repaint_after(wait);
        } else {
            ctx.send_viewport_cmd_to(id, Cmd::InnerSize(requested.size.into()));
            if requested.maximized {
                ctx.send_viewport_cmd_to(id, Cmd::Maximized(true));
            }
        }
    }

    fn finish_restores(&mut self, ctx: &egui::Context) {
        for (index, id) in ids().into_iter().enumerate() {
            let Some(job) = self.studio.restoring[index].take() else {
                continue;
            };
            if !ctx.input(|i| i.raw.viewports.contains_key(&id)) {
                continue;
            }
            if let Some(window) = bounds(ctx, id)
                && window.size.iter().all(|n| *n > 0.)
                && !ctx.input(|i| i.pointer.any_down())
            {
                self.place_window(
                    ctx,
                    index,
                    Bounds {
                        origin: job.origin,
                        ..window
                    },
                    &display_list(ctx),
                );
            } else if std::time::Instant::now() < job.until {
                self.studio.restoring[index] = Some(job);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    fn finish_moves(&mut self, ctx: &egui::Context) {
        for (index, pending) in self.studio.fits.iter_mut().enumerate() {
            let Some(job) = pending.take() else { continue };
            if let Some(wait) = job.due.checked_duration_since(std::time::Instant::now()) {
                ctx.request_repaint_after(wait);
                *pending = Some(job);
                continue;
            }
            let id = ids()[index];
            // A short click or temporarily unavailable frame bounds during a
            // DPI change must not discard the resize after the initial move.
            let zoom = ctx.zoom_factor();
            let Some((scale, chrome)) = ctx.input(|i| {
                let v = i.raw.viewports.get(&id)?;
                if v.minimized == Some(true) || v.fullscreen == Some(true) || i.pointer.any_down() {
                    return None;
                }
                let chrome = (v.outer_rect?.size() - v.inner_rect?.size()).max(egui::Vec2::ZERO);
                Some((
                    v.native_pixels_per_point.unwrap_or(1.) * zoom,
                    chrome.into(),
                ))
            }) else {
                if job.due.elapsed() < std::time::Duration::from_secs(1)
                    && ctx.input(|i| {
                        i.raw.viewports.get(&id).is_some_and(|v| {
                            v.minimized != Some(true) && v.fullscreen != Some(true)
                        })
                    })
                {
                    *pending = Some(job);
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                continue;
            };
            let fitted = fit(job.requested, job.target, scale, chrome);
            move_to(ctx, id, fitted.origin);
            ctx.send_viewport_cmd_to(id, Cmd::InnerSize(fitted.size.into()));
            if fitted.maximized {
                ctx.send_viewport_cmd_to(id, Cmd::Maximized(true));
            }
        }
    }
    #[cfg(any(windows, target_os = "linux"))]
    fn recover_windows(&mut self, ctx: &egui::Context) {
        if self.studio.child.is_none() && !self.studio.mirror && !self.extra.browse_detached {
            return;
        }
        #[cfg(target_os = "linux")]
        if !x11::available() {
            return;
        }
        let id = egui::Id::new("studio-screen-check");
        let interval = std::time::Duration::from_millis(2500);
        if let Some(last) = ctx.data(|d| d.get_temp::<std::time::Instant>(id))
            && let Some(delay) = interval.checked_sub(last.elapsed())
        {
            ctx.request_repaint_after(delay);
            return;
        }
        let displays = display_list(ctx);
        #[cfg(target_os = "linux")]
        if x11::waiting(ctx) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        ctx.data_mut(|d| d.insert_temp(id, std::time::Instant::now()));
        ctx.request_repaint_after(interval);
        // Avoid dragging a window back while the user is moving it. Monitor
        // removal can also happen while minimized, so retry on later polls.
        if displays.is_empty() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        for (index, id) in ids().into_iter().enumerate() {
            if self.studio.fits[index].is_some() || self.studio.restoring[index].is_some() {
                continue;
            }
            let Some(origin) = fallback(index, &displays) else {
                continue;
            };
            if index != 0
                && let Some(job) = request_restore(ctx, id, origin, Some(&displays))
            {
                self.studio.restoring[index] = Some(job);
                continue;
            }
            if let Some(window) = bounds(ctx, id)
                && !reachable(
                    window,
                    ctx.input(|i| {
                        i.raw
                            .viewports
                            .get(&id)
                            .and_then(|v| v.native_pixels_per_point)
                            .unwrap_or(1.)
                    }) * ctx.zoom_factor(),
                    &displays,
                )
            {
                self.place_window(ctx, index, Bounds { origin, ..window }, &displays);
                self.desk.message = format!("Moved {} onto a connected display", NAMES[index]);
            }
        }
    }

    fn capture_layout(&self, ctx: &egui::Context) -> Layout {
        Layout {
            windows: ids().map(|id| bounds(ctx, id)),
            follow: self.studio.follow,
            linked: self.studio.linked_zoom,
            views: Some(self.studio.views.layout_names()),
        }
    }

    fn layout_library(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let id = egui::Id::new("studio-window-layouts");
        let mut menu = ctx
            .data_mut(|d| d.remove_temp::<LayoutMenu>(id))
            .unwrap_or_default();
        if menu.library.is_none() && menu.error.is_empty() {
            match Library::load() {
                Ok(library) => menu.library = Some(library),
                Err(error) => menu.error = error,
            }
        }
        if !menu.error.is_empty() {
            ui.label(&menu.error);
            if ui.button("Retry").clicked() {
                menu.error.clear();
                menu.library = None;
            }
        }
        if let Some(library) = &menu.library {
            ui.label("Save window positions, views and links");
            let mut save = false;
            ui.horizontal(|ui| {
                let name = ui.add(
                    egui::TextEdit::singleline(&mut menu.name)
                        .hint_text("Layout name")
                        .char_limit(48)
                        .desired_width(162.),
                );
                let valid = library.accepts(&menu.name);
                save = ui.add_enabled(valid, egui::Button::new("Save")).clicked()
                    || (valid
                        && name.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            });
            if !menu.name.is_empty() && !library.accepts(&menu.name) {
                ui.small("Choose a unique, non-empty name.");
            }
            let mut change = None;
            if !library.0.is_empty() {
                ui.separator();
                ui.small("Restore a layout");
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        for (i, (name, layout)) in library.0.iter().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    let windows = layout
                                        .windows
                                        .iter()
                                        .zip(NAMES)
                                        .filter_map(|(b, n)| b.is_some().then_some(n))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    if ui
                                        .add_sized(
                                            [168., 22.],
                                            egui::Button::new(name.as_str()).truncate(),
                                        )
                                        .on_hover_text(format!("{name} · {windows}"))
                                        .clicked()
                                    {
                                        if layout.windows[1].is_some()
                                            && self.studio.child.is_none()
                                        {
                                            self.studio.detach_requested = true;
                                        }
                                        // Keep live editors, even when restoring a single-screen layout.
                                        self.studio.mirror |= layout.windows[2].is_some();
                                        self.extra.browse_detached |= layout.windows[3].is_some();
                                        self.studio.pending_layout =
                                            Some(Recall::new(layout.clone()));
                                        ctx.request_repaint();
                                        ui.close_menu();
                                    }
                                    ui.menu_button("...", |ui| {
                                        if ui.button("Replace with current layout").clicked() {
                                            let mut next = library.clone();
                                            next.0[i].1 = self.capture_layout(&ctx);
                                            change = Some(next);
                                        }
                                        ui.menu_button("Delete", |ui| {
                                            if ui.button("Confirm delete").clicked() {
                                                let mut next = library.clone();
                                                next.0.remove(i);
                                                change = Some(next);
                                            }
                                        });
                                    });
                                })
                            });
                        }
                    });
            }
            if save {
                let mut next = library.clone();
                next.0
                    .push((menu.name.trim().to_owned(), self.capture_layout(&ctx)));
                change = Some(next);
            }
            if let Some(next) = change
                && menu.save(next)
            {
                self.desk.message = "Saved window layouts".into();
                ui.close_menu();
            }
        }
        ctx.data_mut(|d| d.insert_temp(id, menu));
    }

    pub(super) fn layout_menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.separator();
        ui.menu_button("Window layouts", |ui| self.layout_library(ui));
        let displays = display_list(&ctx);
        for (index, id) in ids().into_iter().enumerate() {
            if displays.len() > 1
                && let Some(window) = bounds(&ctx, id)
            {
                ui.menu_button(format!("Move {} to", NAMES[index]), |ui| {
                    for (n, &[l, t, r, b]) in displays.iter().enumerate() {
                        if ui
                            .button(format!("Display {}   {} × {}", n + 1, r - l, b - t))
                            .clicked()
                        {
                            self.place_window(
                                &ctx,
                                index,
                                Bounds {
                                    origin: [l as f32 + 24., t as f32 + 32.],
                                    ..window
                                },
                                &displays,
                            );
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        if ui
            .button("Bring windows here")
            .on_hover_text("Restore minimized or full-screen companion windows and move them beside the main window")
            .clicked()
        {
            self.bring_here(&ctx, &displays);
            ui.close_menu();
        }
    }
    fn bring_here(&mut self, ctx: &egui::Context, displays: &[Screen]) {
        let origin = bounds(ctx, ViewportId::ROOT).unwrap_or_default().origin;
        for (i, id) in ids().into_iter().enumerate().skip(1) {
            let origin = origin.map(|x| x + 24. * i as f32);
            if let Some(job) = request_restore(ctx, id, origin, None) {
                self.studio.fits[i] = None;
                self.studio.restoring[i] = Some(job);
            } else if let Some(window) = bounds(ctx, id) {
                self.place_window(ctx, i, Bounds { origin, ..window }, displays);
            }
        }
    }

    pub(crate) fn restore_smoke(&mut self, ctx: &egui::Context) {
        let id = viewport();
        let phase = egui::Id::new("recover-develop");
        let fullscreen = ctx.input(|i| i.raw.viewports.get(&id).and_then(|v| v.fullscreen));
        let step = ctx.data(|d| d.get_temp::<u8>(phase)).unwrap_or_default();
        match step {
            0 if bounds(ctx, id).is_some() => {
                ctx.send_viewport_cmd_to(id, Cmd::Fullscreen(true));
                println!("RECOVERY,requested");
            }
            1 if fullscreen == Some(true) => {
                self.bring_here(ctx, &display_list(ctx));
                assert!(self.studio.restoring[1].is_some());
                println!("RECOVERY,fullscreen");
            }
            5 if ctx.input(|i| i.raw.viewports.get(&id).and_then(|v| v.minimized))
                == Some(true) =>
            {
                self.bring_here(ctx, &display_list(ctx));
                assert!(self.studio.restoring[1].is_some());
                println!("RECOVERY,minimized");
            }
            2 | 6 if self.studio.restoring[1].is_none() && self.studio.fits[1].is_some() => {
                assert_eq!(fullscreen, Some(false));
                println!("RECOVERY,restored");
            }
            4 => {
                ctx.send_viewport_cmd_to(id, Cmd::Minimized(true));
            }
            3 | 7 if self.studio.fits[1].is_none() => {
                let window = bounds(ctx, id).unwrap();
                assert!(visible(window.origin, &display_list(ctx)));
                println!("RECOVERY,visible");
            }
            8 => ctx.send_viewport_cmd_to(id, Cmd::Fullscreen(true)),
            11 => ctx.send_viewport_cmd_to(id, Cmd::Minimized(true)),
            9 | 12
                if (step == 9 && fullscreen == Some(true))
                    || (step == 12
                        && ctx.input(|i| i.raw.viewports.get(&id).and_then(|v| v.minimized))
                            == Some(true)) =>
            {
                let mut layout = self.capture_layout(ctx);
                layout.windows = [None; 4];
                layout.windows[1] = Some(Bounds {
                    origin: fallback(1, &display_list(ctx)).unwrap_or([56., 56.]),
                    size: if step == 9 {
                        [800., 440.]
                    } else {
                        [880., 550.]
                    },
                    maximized: false,
                });
                self.studio.pending_layout = Some(Recall::new(layout));
            }
            10 | 13 if self.studio.pending_layout.is_none() && self.studio.fits[1].is_none() => {
                let Some(window) = bounds(ctx, id) else {
                    return;
                };
                let expected = if step == 10 {
                    [800., 440.]
                } else {
                    [880., 550.]
                };
                if !window
                    .size
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() <= 2.)
                {
                    return;
                }
                assert!(visible(window.origin, &display_list(ctx)));
                println!("RECOVERY,layout,{}", step);
            }
            _ => return,
        }
        ctx.data_mut(|d| d.insert_temp(phase, step + 1));
    }

    pub(super) fn apply_layout(&mut self, ctx: &egui::Context) {
        if self.studio.restoring.iter().any(Option::is_some) {
            self.finish_restores(ctx);
        }
        if self.studio.fits.iter().any(Option::is_some) {
            self.finish_moves(ctx);
        }
        let Some(mut recall) = self.studio.pending_layout.take() else {
            #[cfg(any(windows, target_os = "linux"))]
            self.recover_windows(ctx);
            return;
        };
        let displays = display_list(ctx);
        #[cfg(target_os = "linux")]
        if x11::waiting(ctx) {
            self.studio.pending_layout = Some(recall);
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let layout = &mut recall.layout;
        if recall.until.is_none() {
            recall.until = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
            if layout.windows[1].is_some() {
                self.studio.follow = layout.follow;
                self.studio.linked_zoom = layout.linked;
            }
            if let Some(views) = layout.views.take() {
                self.studio.views.restore_names(&views);
                ctx.request_repaint();
            }
        }
        for (index, id) in ids().into_iter().enumerate() {
            let Some(saved) = layout.windows[index] else {
                continue;
            };
            let Some(window) = bounds(ctx, id).filter(|b| b.size.iter().all(|n| *n > 0.)) else {
                // A named layout is an explicit request. Only restore companions
                // represented in it. Wait for normal bounds before fitting.
                if index != 0
                    && !recall.requested[index]
                    && request_restore(ctx, id, saved.origin, None).is_some()
                {
                    recall.requested[index] = true;
                    self.studio.fits[index] = None;
                    self.studio.restoring[index] = None;
                }
                continue;
            };
            let [w, h] = saved.size;
            if saved.origin.iter().all(|v| v.is_finite())
                && w.is_finite()
                && h.is_finite()
                && visible(saved.origin, &displays)
            {
                self.place_window(
                    ctx,
                    index,
                    Bounds {
                        size: [w.clamp(380., 16384.), h.clamp(320., 16384.)],
                        ..saved
                    },
                    &displays,
                );
            } else if let Some(origin) = fallback(index, &displays) {
                self.place_window(
                    ctx,
                    index,
                    Bounds {
                        origin,
                        maximized: saved.maximized,
                        ..window
                    },
                    &displays,
                );
            }
            layout.windows[index] = None;
        }
        if layout.windows.iter().any(Option::is_some) {
            if recall
                .until
                .is_some_and(|end| std::time::Instant::now() < end)
            {
                self.studio.pending_layout = Some(recall);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                let missing = layout
                    .windows
                    .iter()
                    .zip(NAMES)
                    .filter_map(|(b, n)| b.map(|_| n))
                    .collect::<Vec<_>>();
                self.desk.message = format!("Could not restore {}", missing.join(", "));
            }
        }
    }
}
#[test]
fn negative_monitor_coordinates_and_unplugged_displays() {
    let screens = [[0, 0, 1920, 1080], [-1920, -200, 0, 880]];
    assert!(visible([-1800., -50.], &screens));
    assert!(!visible([-1800., -50.], &screens[..1]));
    assert!(visible([-7., -7.], &screens));
    assert!(!visible([1919., 100.], &screens));
    let window = Bounds {
        origin: [-1210., 0.],
        size: [800., 600.],
        maximized: false,
    };
    assert!(reachable(window, 1., &screens));
    assert!(!reachable(window, 1., &screens[..1]));
    assert!(reachable(window, 2., &screens[..1]));
    assert!(reachable(window, 1., &[]));
    assert!(visible(fallback(3, &screens[..1]).unwrap(), &screens[..1]));
    assert!(fallback(1, &[]).is_none());
}

#[test]
fn named_layouts_migrate_and_remember_views_without_resurrecting_deleted_entries() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute("CREATE TABLE browser04 (k TEXT PRIMARY KEY, v TEXT)", [])
        .unwrap();
    let old = serde_json::json!({
        "windows": [{"origin": [-1600, 0], "size": [1000, 700]}, null, null, null],
        "follow": true, "linked": false
    });
    desk::put(&db, "studio-layout-v1", &old).unwrap();
    let mut library = Library::read(&db).unwrap();
    let first = &library.0[0].1;
    assert_eq!(first.windows[0].unwrap().origin, [-1600., 0.]);
    assert!(!first.windows[0].unwrap().maximized);
    assert!(first.follow && !first.linked && first.views.is_none());
    assert!(!library.accepts("  saved LAYOUT "));
    assert!(!library.accepts("   "));
    assert!(library.accepts("Two displays"));
    let views = ["Grid", "Light", "Print", "Batch", "Masks"].map(str::to_owned);
    library.0.push((
        "Two displays".into(),
        Layout {
            views: Some(views.clone()),
            ..first.clone()
        },
    ));
    desk::put(&db, LIBRARY, &library).unwrap();
    let saved = Library::read(&db).unwrap();
    assert_eq!(saved.0[1].1.views.as_ref(), Some(&views));
    desk::put(&db, LIBRARY, &Library::default()).unwrap();
    assert!(Library::read(&db).unwrap().0.is_empty());
}

#[test]
fn fits_large_editor_after_laptop_undocks_at_new_scale() {
    let saved = Bounds {
        origin: [1960., 48.],
        size: [1800., 1080.],
        maximized: true,
    };
    let fitted = fit(saved, [0, 0, 1920, 1020], 1.5, [16., 40.]);
    assert_eq!(fitted.size, [1264., 640.]);
    assert_eq!(fitted.origin, [0., 0.]);
    assert!(fitted.maximized);
}

#[test]
fn negative_monitor_with_left_taskbar_retains_size_and_fits_position() {
    let saved = Bounds {
        origin: [-1912., 387.],
        size: [960., 600.],
        maximized: false,
    };
    let fitted = fit(saved, [-1860, -200, 0, 880], 1.25, [16., 40.]);
    assert_eq!(fitted.size, saved.size);
    assert_eq!(fitted.origin, [-1860., 80.]);
    assert_eq!(
        fit(fitted, [-1860, -200, 0, 880], 1.25, [16., 40.]).origin,
        fitted.origin
    );
}

#[test]
fn recover_only_stranded_fullscreen_windows_unless_explicitly_requested() {
    // At 150% the secondary screen spans logical x = -1280..0. Its
    // full-screen preview overlaps the taskbar outside the work area.
    let both = [[0, 0, 1920, 1040], [-1920, 60, 0, 1080]];
    let run = |minimized, fullscreen, displays: Option<&[Screen]>| {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        let id = ViewportId::ROOT;
        let v = input.viewports.get_mut(&id).unwrap();
        v.native_pixels_per_point = Some(1.5);
        v.minimized = Some(minimized);
        v.fullscreen = Some(fullscreen);
        v.outer_rect = Some(egui::Rect::from_min_size(
            egui::pos2(-1280., 0.),
            egui::vec2(1280., 720.),
        ));
        let mut pending = None;
        let out = ctx.run(input, |ctx| {
            pending = request_restore(ctx, id, [56., 56.], displays);
        });
        let commands = &out.viewport_output[&id].commands;
        assert!(
            !commands
                .iter()
                .any(|c| matches!(c, Cmd::Close | Cmd::OuterPosition(_) | Cmd::InnerSize(_)))
        );
        (
            pending.map(|job| job.origin),
            commands.iter().any(|c| matches!(c, Cmd::Minimized(false))),
            commands.iter().any(|c| matches!(c, Cmd::Fullscreen(false))),
        )
    };
    let nothing = (None, false, false);
    assert_eq!(run(false, true, Some(&both)), nothing);
    assert_eq!(run(false, true, Some(&[])), nothing);
    assert_eq!(run(true, true, Some(&both[..1])), nothing);
    assert_eq!(run(false, false, None), nothing);
    let restored = Some([56., 56.]);
    assert_eq!(run(false, true, Some(&both[..1])), (restored, false, true));
    assert_eq!(run(true, false, None), (restored, true, false));
    assert_eq!(run(true, true, None), (restored, true, true));
    assert_eq!(run(false, true, None), (restored, false, true));
}

#[test]
fn scaled_laptop_fits_the_minimum_and_maximizes_only_at_launch() {
    let saved = Bounds {
        size: [1440., 870.],
        ..Default::default()
    };
    for scale in [1., 1.25, 1.5] {
        let fit = fit(saved, [0, 0, 1366, 708], scale, [16., 40.]);
        assert!(fit.size.into_iter().zip(MIN_WORKSPACE).all(|(a, b)| a >= b));
    }
    for (size, expected) in [
        ([1440., 870.], true),
        ([1152., 780.], true),
        (MIN_WORKSPACE, false),
    ] {
        let ctx = egui::Context::default();
        for first in [true, false] {
            let mut input = egui::RawInput::default();
            let v = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
            v.monitor_size = Some(egui::vec2(1366., 768.) / 1.5);
            v.outer_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::from(size) + egui::vec2(16., 40.),
            ));
            let out = ctx.run(input, fit_on_open);
            assert_eq!(
                out.viewport_output[&ViewportId::ROOT]
                    .commands
                    .iter()
                    .any(|c| matches!(c, Cmd::Maximized(true))),
                expected && first
            );
        }
    }
}
