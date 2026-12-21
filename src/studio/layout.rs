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
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Layout {
    windows: [Option<Bounds>; 4],
    follow: bool,
    linked: bool,
    #[serde(default)]
    views: Option<[String; 5]>,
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
    ctx.input(|i| {
        let v = i.raw.viewports.get(&id)?;
        if v.minimized == Some(true) || v.fullscreen == Some(true) {
            return None;
        }
        let origin = v.outer_rect?.min.to_vec2() * v.native_pixels_per_point.unwrap_or(1.);
        Some(Bounds {
            origin: origin.into(),
            size: v.inner_rect?.size().into(),
        })
    })
}
type Screen = [i32; 4];
#[cfg(windows)]
fn screens() -> Vec<Screen> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    type Callback = unsafe extern "system" fn(Handle, Handle, *const Screen, isize) -> i32;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayMonitors(
            dc: Handle,
            clip: *const Screen,
            callback: Callback,
            data: isize,
        ) -> i32;
    }
    unsafe extern "system" fn visit(_: Handle, _: Handle, rect: *const Screen, data: isize) -> i32 {
        if !rect.is_null() {
            // SAFETY: EnumDisplayMonitors calls synchronously with a RECT valid
            // for the callback. The sole writer is this callback.
            unsafe {
                (&mut *(data as *mut Vec<Screen>)).push(*rect);
            }
        }
        1
    }
    let mut list = Vec::<Screen>::with_capacity(4);
    // SAFETY: null DC/clip requests all monitors and list outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            visit,
            &mut list as *mut _ as isize,
        );
    }
    list.sort_by_key(|r| (r[0] != 0 || r[1] != 0, r[0], r[1]));
    list
}
#[cfg(not(windows))]
fn screens() -> Vec<Screen> {
    Vec::new()
}

// Only queried by explicit Window commands or with a secondary window active.
// Avoid enumerating monitors on the frame path, including during layout retries.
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
#[cfg(any(windows, test))]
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
fn move_to(ctx: &egui::Context, id: ViewportId, [x, y]: [f32; 2]) {
    let scale = ctx.input(|i| {
        i.raw
            .viewports
            .get(&id)
            .and_then(|v| v.native_pixels_per_point)
            .unwrap_or(1.)
    });
    ctx.send_viewport_cmd_to(id, Cmd::Maximized(false));
    ctx.send_viewport_cmd_to(id, Cmd::OuterPosition(egui::pos2(x / scale, y / scale)));
}
impl Browser {
    #[cfg(windows)]
    fn recover_windows(&mut self, ctx: &egui::Context) {
        if self.studio.child.is_none() && !self.studio.mirror && !self.extra.browse_detached {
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
        ctx.data_mut(|d| d.insert_temp(id, std::time::Instant::now()));
        ctx.request_repaint_after(interval);
        let displays = display_list(ctx);
        // Avoid dragging a window back while the user is moving it. Monitor
        // removal can also happen while minimized, so retry on later polls.
        if displays.is_empty() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        for (index, id) in ids().into_iter().enumerate() {
            if let Some(window) = bounds(ctx, id)
                && !reachable(
                    window,
                    ctx.input(|i| {
                        i.raw
                            .viewports
                            .get(&id)
                            .and_then(|v| v.native_pixels_per_point)
                            .unwrap_or(1.)
                    }),
                    &displays,
                )
                && let Some(origin) = fallback(index, &displays)
            {
                move_to(ctx, id, origin);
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
                                        self.studio.pending_layout = Some((layout.clone(), 6));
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
            if displays.len() > 1 && bounds(&ctx, id).is_some() {
                ui.menu_button(format!("Move {} to", NAMES[index]), |ui| {
                    for (n, &[l, t, r, b]) in displays.iter().enumerate() {
                        if ui
                            .button(format!("Display {}   {} × {}", n + 1, r - l, b - t))
                            .clicked()
                        {
                            move_to(&ctx, id, [l as f32 + 24., t as f32 + 32.]);
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        if ui.button("Bring windows here").clicked() {
            let origin = bounds(&ctx, ViewportId::ROOT).unwrap_or_default().origin;
            for (i, id) in ids().into_iter().enumerate().skip(1) {
                if bounds(&ctx, id).is_some() {
                    move_to(&ctx, id, origin.map(|x| x + 24. * i as f32));
                }
            }
            ui.close_menu();
        }
    }
    pub(super) fn apply_layout(&mut self, ctx: &egui::Context) {
        let Some((mut layout, remaining)) = self.studio.pending_layout.take() else {
            #[cfg(windows)]
            self.recover_windows(ctx);
            return;
        };
        let displays = display_list(ctx);
        if remaining == 6 {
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
            if bounds(ctx, id).is_none() {
                continue;
            }
            let [w, h] = saved.size;
            if saved.origin.iter().all(|v| v.is_finite())
                && w.is_finite()
                && h.is_finite()
                && visible(saved.origin, &displays)
            {
                move_to(ctx, id, saved.origin);
                ctx.send_viewport_cmd_to(
                    id,
                    Cmd::InnerSize(egui::vec2(w.clamp(380., 16384.), h.clamp(320., 16384.))),
                );
            } else if let Some(origin) = fallback(index, &displays) {
                move_to(ctx, id, origin);
            }
            layout.windows[index] = None;
        }
        if remaining > 0 && layout.windows.iter().any(Option::is_some) {
            self.studio.pending_layout = Some((layout, remaining - 1));
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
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
