//! Device notifications are a hint only. Enumerate names on a worker and never
//! open device content until the photographer selects a source.
use super::*;
use std::time::Instant;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;

// The callback owns no app pointers, never enters egui and cannot block while
// the UI thread unregisters a notification during shutdown.
static CHANGES: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn changed(
    _: HCMNOTIFICATION,
    _: *const std::ffi::c_void,
    _: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    CHANGES.fetch_add(1, Ordering::Relaxed);
    0
}

struct Watch(Vec<usize>);
impl Watch {
    fn new() -> Self {
        let mut handles = vec![];
        for id in [
            0x6ac27878_a6fa_4155_ba85_f98f491d4f33, // GUID_DEVINTERFACE_WPD
            0x53f5630d_b6bf_11d0_94f2_00a0c91efb8b, // GUID_DEVINTERFACE_VOLUME
        ] {
            let filter = CM_NOTIFY_FILTER {
                cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
                FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
                u: CM_NOTIFY_FILTER_0 {
                    DeviceInterface: CM_NOTIFY_FILTER_0_0 {
                        ClassGuid: windows_sys::core::GUID::from_u128(id),
                    },
                },
                ..Default::default()
            };
            let mut handle = std::ptr::null_mut();
            // SAFETY: CM reads the complete filter synchronously. The callback
            // and its atomic counter have process lifetime.
            if unsafe {
                CM_Register_Notification(&filter, std::ptr::null(), Some(changed), &mut handle)
            } == 0
            {
                handles.push(handle as usize);
            }
        }
        Self(handles)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        for handle in self.0.drain(..) {
            // SAFETY: unique successful registration, released exactly once.
            unsafe {
                CM_Unregister_Notification(handle as HCMNOTIFICATION);
            }
        }
    }
}

fn marker() -> Option<PathBuf> {
    Some(crate::catalog::location()?.with_file_name("autoplay-offered"))
}
pub(super) fn registered_install() -> bool {
    std::env::current_exe().is_ok_and(|p| p.with_file_name("autoplay.flag").is_file())
}
fn offer_setup() -> bool {
    registered_install() && marker().is_some_and(|p| !p.exists())
}
pub(super) fn open_settings() {
    let _ = std::process::Command::new("explorer.exe")
        .arg("ms-settings:autoplay")
        .spawn();
}

type Sources = HashMap<String, String>;
fn sources() -> Result<Sources> {
    // A disconnected or busy camera must not suppress a mounted SD card.
    let mut list = wpd::names().unwrap_or_default();
    for drive in discover() {
        let path = drive.display().to_string();
        list.insert(path.clone(), format!("Card {path}"));
    }
    Ok(list)
}
#[derive(Default)]
pub(super) struct Arrival {
    watch: Option<Watch>,
    observed: usize,
    previous: Option<Sources>,
    pending: Option<String>,
    deadline: Option<Instant>,
    offer: Option<bool>,
    reading: Option<thread::JoinHandle<Result<Sources>>>,
}
impl Arrival {
    fn update(&mut self, list: Sources) {
        if self
            .pending
            .as_ref()
            .is_some_and(|id| !list.contains_key(id))
        {
            self.pending = None;
        }
        if let Some(old) = &self.previous {
            if let Some(id) = list.keys().find(|id| !old.contains_key(*id)) {
                self.pending = Some(id.clone());
            }
        }
        self.previous = Some(list);
    }
    fn tick(&mut self, ctx: &egui::Context) {
        if self.watch.is_none() {
            self.observed = CHANGES.load(Ordering::Relaxed);
            self.watch = Some(Watch::new());
            self.deadline = Some(Instant::now());
        }
        if self.watch.as_ref().is_some_and(|w| w.0.is_empty()) {
            return;
        }
        // Just an atomic comparison at idle. No periodic WPD or volume scan.
        ctx.request_repaint_after(Duration::from_secs(2));
        let version = CHANGES.load(Ordering::Relaxed);
        if version != self.observed {
            self.observed = version;
            self.deadline = Some(Instant::now() + Duration::from_millis(850));
        }
        if self.reading.as_ref().is_some_and(|j| j.is_finished()) {
            if let Ok(Ok(list)) = self.reading.take().unwrap().join() {
                self.update(list);
            }
        }
        if self.reading.is_none() && self.deadline.is_some_and(|d| Instant::now() >= d) {
            self.deadline = None;
            self.reading = Some(thread::spawn(sources));
        }
        if self.reading.is_some() || self.deadline.is_some() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
    }
}
impl Dialog {
    pub(crate) fn arrivals(&mut self, ctx: &egui::Context, allow_prompt: bool) {
        if !self.defaults.prompt {
            self.arrival = Default::default();
            return;
        }
        self.arrival.tick(ctx);
        if self.visible {
            if self.arrival.pending.take().is_some() && !self.running() && !self.review {
                self.native.refresh();
                self.discovery = Some(thread::spawn(discover));
            }
            return;
        }
        if !allow_prompt || ctx.wants_keyboard_input() || ctx.input(|i| !i.focused) {
            return;
        }
        let Some(id) = &self.arrival.pending else {
            return;
        };
        let Some(name) = self.arrival.previous.as_ref().and_then(|list| list.get(id)) else {
            return;
        };
        let offer = *self.arrival.offer.get_or_insert_with(offer_setup);
        if self.defaults.open_on_arrival && !offer && !self.running() {
            self.arrival.pending = None;
            self.open(false);
            if !self.defaults.discover {
                self.native.refresh();
                self.discovery = Some(thread::spawn(discover));
            }
            return;
        }
        let mut setup = false;
        let mut import = false;
        let mut dismiss = false;
        egui::Area::new("camera_connected".into())
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-14., 90.))
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(265.);
                    ui.heading(format!("{name} connected"));
                    if offer {
                        ui.label("Use FastBridge when the app is closed?");
                        setup = ui.button("Choose in Windows AutoPlay...").clicked();
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        import = ui.button("Import photos…").clicked();
                        dismiss = ui.button("Not now").clicked();
                    });
                });
            });
        if offer && (setup || import || dismiss) {
            self.arrival.offer = Some(false);
            if let Some(path) = marker() {
                let _ = std::fs::write(path, b"seen");
            }
        }
        if setup {
            open_settings();
        }
        if import || dismiss {
            self.arrival.pending = None;
        }
        if import {
            self.open(false);
            if !self.defaults.discover {
                self.native.refresh();
                self.discovery = Some(thread::spawn(discover));
            }
        }
    }
}
#[cfg(test)]
#[test]
fn only_new_connections_prompt() {
    let mut state = Arrival::default();
    let one = Sources::from([("a".into(), "camera".into())]);
    state.update(one.clone());
    assert!(state.pending.is_none());
    state.update(Sources::default());
    state.update(one.clone());
    assert_eq!(state.pending.take().as_deref(), Some("a"));
    state.update(one);
    assert!(state.pending.is_none());
}
