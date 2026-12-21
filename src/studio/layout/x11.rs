//! RandR on demand. Never query the X server on the paint thread.
use super::{Screen, monitor_areas};
use crate::egui;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use x11rb::{connection::Connection, protocol::randr::ConnectionExt as _};

pub(super) fn available() -> bool {
    std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none()
}

fn query() -> Option<Vec<Screen>> {
    let (conn, index) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(index)?.root;
    let reply = conn.randr_get_monitors(root, true).ok()?.reply().ok()?;
    Some(monitor_areas(
        reply
            .monitors
            .iter()
            .map(|m| {
                let x = i32::from(m.x);
                let y = i32::from(m.y);
                (
                    m.primary,
                    [x, y, x + i32::from(m.width), y + i32::from(m.height)],
                )
            })
            .collect(),
    ))
}

type List = Arc<Vec<Screen>>;
#[derive(Clone)]
struct Probe {
    started: Instant,
    result: Arc<OnceLock<List>>,
    previous: List,
}

fn probe(ctx: &egui::Context) -> Option<Probe> {
    ctx.data(|d| d.get_temp(egui::Id::new("studio-x11-displays")))
}

pub(super) fn waiting(ctx: &egui::Context) -> bool {
    probe(ctx).is_some_and(|p| {
        p.result.get().is_none() && p.started.elapsed() < Duration::from_millis(500)
    })
}

pub(super) fn display_list(ctx: &egui::Context) -> List {
    if !available() {
        return List::default();
    }
    let previous = if let Some(p) = probe(ctx) {
        let Some(list) = p.result.get() else {
            // At most one outstanding connection, even if a remote X server stalls.
            return if p.started.elapsed() < Duration::from_millis(500) {
                p.previous
            } else {
                List::default()
            };
        };
        if p.started.elapsed() < Duration::from_secs(2) {
            return list.clone();
        }
        list.clone()
    } else {
        List::default()
    };
    let p = Probe {
        started: Instant::now(),
        result: Arc::default(),
        previous: previous.clone(),
    };
    let result = p.result.clone();
    let repaint = ctx.clone();
    if std::thread::Builder::new()
        .name("display-layout".into())
        .spawn(move || {
            let _ = result.set(Arc::new(query().unwrap_or_default()));
            repaint.request_repaint();
        })
        .is_ok()
    {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("studio-x11-displays"), p));
    }
    previous
}

#[test]
fn private_x11_display_discovery() {
    if std::env::var_os("GRAINSTRIDE_X11_TEST").is_none() {
        return;
    }
    assert!(available());
    let ctx = egui::Context::default();
    assert!(probe(&ctx).is_none());
    assert!(display_list(&ctx).is_empty());
    let pending = probe(&ctx).expect("start RandR query");
    let deadline = Instant::now() + Duration::from_secs(5);
    while pending.result.get().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let displays = pending.result.get().expect("RandR worker timed out");
    assert_eq!(displays.as_slice(), &[[0, 0, 1366, 768]]);
    assert!(Arc::ptr_eq(&display_list(&ctx), displays));
    assert!(!waiting(&ctx));
}
