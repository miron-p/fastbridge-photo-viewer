//! Layouts store only geometry and linking choices, never filenames or edits.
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
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Layout {
    windows: [Option<Bounds>; 4],
    follow: bool,
    linked: bool,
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

fn visible(origin: [f32; 2], displays: &[Screen]) -> bool {
    let [x, y] = origin;
    displays.is_empty()
        || displays.iter().any(|&[l, t, r, b]| {
            x + 90. >= l as f32 && x + 30. < r as f32 && y + 12. >= t as f32 && y + 30. < b as f32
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
    pub(super) fn layout_menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.separator();
        let displays = screens();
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
        if ui.button("Save window layout").clicked() {
            let layout = Layout {
                windows: ids().map(|id| bounds(&ctx, id)),
                follow: self.studio.follow,
                linked: self.studio.linked_zoom,
            };
            self.desk.message = desk::db()
                .and_then(|db| desk::put(&db, "studio-layout-v1", &layout))
                .err()
                .unwrap_or_else(|| "Window layout saved".into());
            ui.close_menu();
        }
        if ui.button("Restore window layout").clicked() {
            match desk::db().and_then(|db| desk::get::<Layout>(&db, "studio-layout-v1")) {
                Ok(layout) if layout.windows.iter().any(Option::is_some) => {
                    if layout.windows[1].is_some() && self.studio.child.is_none() {
                        self.studio.detach_requested = true;
                    }
                    self.studio.mirror |= layout.windows[2].is_some();
                    self.extra.browse_detached |= layout.windows[3].is_some();
                    self.studio.pending_layout = Some((layout, 6));
                    ctx.request_repaint();
                }
                Ok(_) => self.desk.message = "Save a window layout first".into(),
                Err(e) => self.desk.message = e,
            }
            ui.close_menu();
        }
    }
    pub(super) fn apply_layout(&mut self, ctx: &egui::Context) {
        let Some((mut layout, remaining)) = self.studio.pending_layout.take() else {
            return;
        };
        let displays = screens();
        self.studio.follow = layout.follow;
        self.studio.linked_zoom = layout.linked;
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
            } else if let Some([l, t, ..]) = displays.first() {
                move_to(ctx, id, [*l as f32 + 32., *t as f32 + 32.]);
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
}
