//! Read the X11 root window's ICC profile on a background connection.
//! Respect a native Wayland compositor by leaving colour management manual.
use super::{DisplayOp, from_bytes};
use crate::egui;
use std::{
    hash::{Hash, Hasher},
    sync::mpsc,
};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt as _},
    },
};

struct Readout {
    position: Option<[i32; 2]>,
    id: Option<u64>,
    op: Option<DisplayOp>,
}
#[derive(Default)]
pub(super) struct Probe {
    waiting: Option<mpsc::Receiver<Readout>>,
    id: Option<u64>,
}
impl Probe {
    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        position: Option<[i32; 2]>,
        mut due: bool,
    ) -> Option<Option<DisplayOp>> {
        if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return None;
        }
        if let Some(rx) = &self.waiting {
            match rx.try_recv() {
                Ok(r) => {
                    self.waiting = None;
                    if r.position != position {
                        due = true;
                    } else if self.id != r.id {
                        self.id = r.id;
                        return Some(r.op);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => self.waiting = None,
            }
        }
        if due {
            let (tx, rx) = mpsc::channel();
            let previous = self.id;
            let ctx = ctx.clone();
            let job = std::thread::Builder::new()
                .name("display-icc".into())
                .spawn(move || {
                    let bytes = profile(position);
                    let id = bytes.as_ref().map(|b| {
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        b.hash(&mut h);
                        h.finish()
                    });
                    let op = if id == previous {
                        None
                    } else {
                        bytes.and_then(|b| from_bytes(&b).ok())
                    };
                    let _ = tx.send(Readout { position, id, op });
                    ctx.request_repaint();
                });
            if job.is_ok() {
                self.waiting = Some(rx);
            }
        }
        None
    }
}
fn profile(position: Option<[i32; 2]>) -> Option<Vec<u8>> {
    let (conn, index) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(index)?.root;
    let monitors = conn
        .randr_get_monitors(root, true)
        .ok()
        .and_then(|r| r.reply().ok());
    let index = position
        .zip(monitors)
        .map(|(point, reply)| monitor_at(point, &reply.monitors))
        .unwrap_or(0);
    read_icc(&conn, root, index)
}
fn monitor_at([x, y]: [i32; 2], monitors: &[x11rb::protocol::randr::MonitorInfo]) -> usize {
    monitors
        .iter()
        .position(|m| {
            let dx = i64::from(x) - i64::from(m.x);
            let dy = i64::from(y) - i64::from(m.y);
            (0..i64::from(m.width)).contains(&dx) && (0..i64::from(m.height)).contains(&dy)
        })
        .unwrap_or(0)
}
fn read_icc(conn: &impl Connection, root: u32, monitor: usize) -> Option<Vec<u8>> {
    let read = |name: &str| {
        let atom = conn
            .intern_atom(true, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        if atom == 0 {
            return None;
        }
        let prop = conn
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 1 << 20)
            .ok()?
            .reply()
            .ok()?;
        (prop.format == 8 && prop.bytes_after == 0 && prop.value.len() >= 128).then_some(prop.value)
    };
    if monitor != 0
        && let Some(bytes) = read(&format!("_ICC_PROFILE_{monitor}"))
    {
        return Some(bytes);
    }
    read("_ICC_PROFILE")
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::{
        randr::MonitorInfo,
        xproto::{CreateWindowAux, PropMode, WindowClass},
    };
    use x11rb::wrapper::ConnectionExt as _;
    fn screens() -> [MonitorInfo; 2] {
        [0, -800].map(|x| MonitorInfo {
            x,
            y: 0,
            width: 800,
            height: 900,
            name: 0,
            primary: x == 0,
            automatic: false,
            width_in_millimeters: 200,
            height_in_millimeters: 225,
            outputs: vec![],
        })
    }
    #[test]
    fn negative_origin_and_boundary() {
        let pair = screens();
        assert_eq!(monitor_at([-800, 0], &pair), 1);
        assert_eq!(monitor_at([-1, 899], &pair), 1);
        assert_eq!(monitor_at([0, 899], &pair), 0);
        assert_eq!(monitor_at([-1, 900], &pair), 0);
        assert_eq!(monitor_at([i32::MAX, 0], &pair), 0);
    }
    #[test]
    fn private_x11_profiles() {
        if std::env::var_os("GRAINSTRIDE_X11_TEST").is_none() {
            return;
        }
        let (conn, index) = x11rb::connect(None).unwrap();
        let screen = &conn.setup().roots[index];
        let window = conn.generate_id().unwrap();
        conn.create_window(
            0,
            window,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::default(),
        )
        .unwrap()
        .check()
        .unwrap();
        let put = |name: &str, bytes: &[u8]| {
            let atom = conn
                .intern_atom(false, name.as_bytes())
                .unwrap()
                .reply()
                .unwrap()
                .atom;
            conn.change_property8(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, bytes)
                .unwrap()
                .check()
                .unwrap();
        };
        let a = crate::colour::Space::Srgb.bytes().unwrap();
        let b = crate::colour::Space::P3.bytes().unwrap();
        let at = |x| read_icc(&conn, window, monitor_at([x, 250], &screens()));
        assert!(at(-1).is_none());
        put("_ICC_PROFILE", &a);
        assert_eq!(at(-1).unwrap(), a);
        put("_ICC_PROFILE_1", &b);
        assert_eq!(at(1).unwrap(), a);
        assert_eq!(at(-1).unwrap(), b);
        assert!(from_bytes(&at(-1).unwrap()).is_ok());
        put("_ICC_PROFILE_1", &[0; 16]);
        assert_eq!(at(-1).unwrap(), a);
        conn.destroy_window(window).unwrap().check().unwrap();
        println!("Private X11 profile switch verified");
    }
}
