//! Offline XYZ or MBTiles. No requests unless explicitly enabled for this session.
use crate::egui::{self, Color32, Pos2, Vec2};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
    thread,
};
mod world;
const BASE: &str = "Natural Earth · overview only · load XYZ or MBTiles for street detail";
type Tile = (u8, u32, u32);
const MAX: f64 = 85.05112878;
fn project(lat: f64, lon: f64) -> [f64; 2] {
    [
        (lon + 180.) / 360.,
        (1. - lat.clamp(-MAX, MAX).to_radians().tan().asinh() / std::f64::consts::PI) * 0.5,
    ]
}
fn unproject([x, y]: [f64; 2]) -> (f64, f64) {
    (
        ((1. - 2. * y.clamp(0., 1.)) * std::f64::consts::PI)
            .sinh()
            .atan()
            .to_degrees(),
        x.rem_euclid(1.) * 360. - 180.,
    )
}
fn remote_ok(s: &str) -> bool {
    let Some(domain) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    else {
        return false;
    };
    !domain.starts_with('/')
        && !domain.is_empty()
        && !domain.contains(['@', '?', '#', '{', '}', '\\'])
        && domain.is_ascii()
        && !domain.bytes().any(|b| b <= 32 || b == 127)
}
#[derive(Clone)]
enum Source {
    World,
    Folder(PathBuf),
    Db(PathBuf),
    Server(String),
}
fn tile(source: &Source, (z, x, y): Tile) -> Option<egui::ColorImage> {
    let bytes = match source {
        Source::World => return Some(world::render((z, x, y))),
        Source::Folder(p) => {
            let dir = p.join(z.to_string()).join(x.to_string());
            let f = ["png", "jpg", "webp"]
                .into_iter()
                .map(|ext| dir.join(format!("{y}.{ext}")))
                .find(|p| p.is_file())?;
            use std::io::Read;
            let mut buf = Vec::new();
            std::fs::File::open(f)
                .ok()?
                .take(4194305)
                .read_to_end(&mut buf)
                .ok()?;
            buf
        }
        Source::Db(p) => {
            let db = rusqlite::Connection::open_with_flags(
                p,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .ok()?;
            db.query_row("SELECT tile_data FROM tiles WHERE zoom_level=? AND tile_column=? AND tile_row=? AND length(tile_data)<=4194304",rusqlite::params![z,x,(1u32<<z)-1-y],|r|r.get::<_,Vec<u8>>(0)).ok()?
        }
        Source::Server(base) => {
            if !remote_ok(base) {
                return None;
            }
            #[cfg(windows)]
            let mut cmd = {
                use std::os::windows::process::CommandExt;
                let mut c = std::process::Command::new(
                    PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/curl.exe"),
                );
                c.creation_flags(0x08000000);
                c
            };
            #[cfg(not(windows))]
            let mut cmd = std::process::Command::new("/usr/bin/curl");
            let r = cmd
                .args([
                    "-q",
                    "--fail",
                    "--silent",
                    "--max-time",
                    "6",
                    "--max-filesize",
                    "4194304",
                    "--proto",
                    "=http,https",
                    "--url",
                ])
                .arg(format!("{}/{z}/{x}/{y}.png", base.trim_end_matches('/')))
                .output()
                .ok()?;
            if !r.status.success() {
                return None;
            }
            r.stdout
        }
    };
    if bytes.len() > 4194304 {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(12 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?.into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    ))
}
type Reply = (Tile, Option<egui::ColorImage>);
struct Worker {
    tx: mpsc::SyncSender<Tile>,
    rx: mpsc::Receiver<Reply>,
    pending: HashSet<Tile>,
    cache: VecDeque<(Tile, Option<egui::TextureHandle>)>,
}
impl Worker {
    fn new(source: Source, ctx: egui::Context) -> Self {
        let (tx, requests) = mpsc::sync_channel(10);
        let (done, rx) = mpsc::sync_channel(4);
        thread::spawn(move || {
            while let Ok(key) = requests.recv() {
                if done.send((key, tile(&source, key))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            pending: HashSet::new(),
            cache: VecDeque::new(),
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((key, img)) = self.rx.try_recv() {
            self.pending.remove(&key);
            if self.cache.len() >= 32 {
                self.cache.pop_front();
            }
            self.cache.push_back((
                key,
                img.map(|pixels| {
                    ctx.load_texture(format!("xyz{key:?}"), pixels, egui::TextureOptions::LINEAR)
                }),
            ));
        }
    }
    fn get(&mut self, key: Tile) -> Option<egui::TextureId> {
        if let Some(i) = self.cache.iter().position(|(id, _)| *id == key) {
            let hit = self.cache.remove(i)?;
            let id = hit.1.as_ref().map(|t| t.id());
            self.cache.push_back(hit);
            return id;
        }
        if !self.pending.contains(&key) && self.tx.try_send(key).is_ok() {
            self.pending.insert(key);
        }
        None
    }
}
pub(crate) struct View {
    center: [f64; 2],
    extent: [f64; 2],
    zoom: u8,
    worker: Option<Worker>,
    description: String,
    server: String,
    drop: Option<usize>,
    online: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            center: [0.5, 0.5],
            extent: [0.; 2],
            zoom: 2,
            worker: None,
            description: BASE.into(),
            server: String::new(),
            drop: None,
            online: false,
        }
    }
}
impl View {
    pub fn contains(&self, (lat, lon): (f64, f64)) -> bool {
        let [x, y] = project(lat, lon);
        let dx = ((x - self.center[0] + 0.5).rem_euclid(1.) - 0.5).abs();
        dx <= self.extent[0] && (y - self.center[1]).abs() <= self.extent[1]
    }
    pub fn center(&mut self, lat: f64, lon: f64) {
        self.center = project(lat, lon);
        self.zoom = self.zoom.max(if self.description == BASE { 5 } else { 10 });
    }
    pub fn take_drop(&mut self) -> Option<usize> {
        self.drop.take()
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, markers: &[(f64, f64)]) -> Option<(f64, f64)> {
        ui.horizontal_wrapped(|ui| {
            if ui.button("XYZ folder…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.description = p.display().to_string();
                self.worker = Some(Worker::new(Source::Folder(p), ui.ctx().clone()));
                self.online = false;
            }
            if ui.button("Raster MBTiles…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("MBTiles", &["mbtiles"])
                    .pick_file()
            {
                self.description = p.display().to_string();
                self.worker = Some(Worker::new(Source::Db(p), ui.ctx().clone()));
                self.online = false;
            }
            if ui.button("World").clicked() {
                self.zoom = 1;
                self.center = [0.5, 0.5];
            }
            ui.add(egui::Slider::new(&mut self.zoom, 0..=20).text("Zoom"));
        });
        ui.collapsing("Self-hosted XYZ server",|ui|{
        ui.small("Optional. Requests reveal the area in view to this server. Use your own tile server. No photos or filenames are sent.");
        ui.horizontal_wrapped(|ui|{
            ui.add(egui::TextEdit::singleline(&mut self.server).hint_text("https://host/tiles"));
            if ui.add_enabled(remote_ok(&self.server),egui::Button::new("Connect for this session")).clicked(){
                self.worker=Some(Worker::new(Source::Server(self.server.clone()),ui.ctx().clone()));self.online=true;self.description=self.server.clone();
            }
        });
    });
        if self.description != BASE
            && ui
                .button(if self.online {
                    "Disconnect tile server"
                } else {
                    "Restore built-in map"
                })
                .clicked()
        {
            self.worker = None;
            self.online = false;
            self.description = BASE.into();
        }
        if self.worker.is_none() {
            self.worker = Some(Worker::new(Source::World, ui.ctx().clone()));
        }
        ui.add(egui::Label::new(&self.description).truncate());
        if let Some(w) = &mut self.worker {
            w.poll(ui.ctx())
        }
        let (rect, res) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().clamp(120., 1200.), 280.),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        let mid = rect.center();
        if res.hovered() {
            let delta = ui.input(|i| i.raw_scroll_delta.y);
            if delta.abs() > 0. {
                self.zoom = (self.zoom as i32 + delta.signum() as i32).clamp(0, 20) as u8;
            }
        }
        let n = 1i32 << self.zoom;
        let world = n as f64 * 256.;
        self.extent = [
            rect.width() as f64 / (2. * world),
            rect.height() as f64 / (2. * world),
        ];
        if res.dragged() {
            let delta = res.drag_delta();
            self.center[0] = (self.center[0] - delta.x as f64 / world).rem_euclid(1.);
            self.center[1] = (self.center[1] - delta.y as f64 / world).clamp(0., 1.);
        }
        let [cx, cy] = self.center.map(|c| c * world);
        let mut missing = false;
        painter.rect_filled(rect, 0., Color32::from_rgb(25, 41, 49));
        for iy in ((cy - 140.) / 256.).floor() as i32..=((cy + 140.) / 256.).floor() as i32 {
            if !(0..n).contains(&iy) {
                continue;
            }
            for ix in ((cx - rect.width() as f64 / 2.) / 256.).floor() as i32
                ..=((cx + rect.width() as f64 / 2.) / 256.).floor() as i32
            {
                let r = egui::Rect::from_min_size(
                    mid + Vec2::new(
                        (ix as f64 * 256. - cx) as f32,
                        (iy as f64 * 256. - cy) as f32,
                    ),
                    Vec2::splat(256.),
                );
                let key = (self.zoom, ix.rem_euclid(n) as u32, iy as u32);
                if let Some(tex) = self.worker.as_mut().and_then(|w| w.get(key)) {
                    painter.image(
                        tex,
                        r,
                        egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    missing = true;
                    painter.rect_stroke(
                        r,
                        0.,
                        egui::Stroke::new(1_f32, Color32::DARK_GRAY),
                        egui::StrokeKind::Inside,
                    );
                    let (lat, lon) = unproject([ix as f64 / n as f64, iy as f64 / n as f64]);
                    painter.text(
                        r.min + Vec2::splat(5.),
                        egui::Align2::LEFT_TOP,
                        format!("{lat:.4}° {lon:.4}°"),
                        egui::FontId::monospace(11.),
                        Color32::LIGHT_GRAY,
                    );
                }
            }
        }
        if self.description == BASE {
            world::labels(&painter, rect, self.center, self.zoom);
        }
        for &(lat, lon) in markers {
            let [x, y] = project(lat, lon);
            let point = mid
                + Vec2::new(
                    ((x - self.center[0] + 0.5).rem_euclid(1.) - 0.5) as f32 * world as f32,
                    (y * world - cy) as f32,
                );
            if rect.contains(point) {
                painter.circle_filled(point, 6., Color32::BLACK);
                painter.circle_filled(point, 4., Color32::from_rgb(255, 176, 69));
            }
        }
        painter.circle_stroke(mid, 5., egui::Stroke::new(1_f32, Color32::WHITE));
        ui.horizontal_wrapped(|ui| {
            if self.description == BASE {
                ui.hyperlink_to("Natural Earth", "https://www.naturalearthdata.com/");
            } else {
                ui.hyperlink_to(
                    "© OpenStreetMap contributors",
                    "https://www.openstreetmap.org/copyright",
                );
            }
            if missing && self.worker.is_some() {
                ui.small("Missing tiles or loading · check source and zoom");
            }
        });
        let cursor = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p));
        let coord = cursor.map(|p| {
            unproject([
                (cx + (p.x - mid.x) as f64) / world,
                (cy + (p.y - mid.y) as f64) / world,
            ])
        });
        if let Some((lat, lon)) = coord {
            ui.small(format!(
                "{lat:.6}, {lon:.6} · Click to place or drag to pan"
            ));
        }
        if let Some(index) = res.dnd_release_payload::<usize>() {
            self.drop = Some(*index);
            return coord;
        }
        if res.clicked() { coord } else { None }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_area_wraps_longitude_without_wrapping_latitude() {
        let view = View {
            center: project(0., 179.5),
            extent: [0.01, 0.01],
            ..Default::default()
        };
        assert!(view.contains((0., -179.5)));
        assert!(!view.contains((0., 168.)));
        assert!(!view.contains((10., 179.5)));
    }
    #[test]
    fn xyz_and_inverted_tms_rows() {
        let dir = std::env::temp_dir().join(format!("gs-tiles-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let xyz = dir.join("3/2");
        std::fs::create_dir_all(&xyz).unwrap();
        let path = xyz.join("5.png");
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb([54, 32, 211]));
        img.save(&path).unwrap();
        let db_path = dir.join("map.mbtiles");
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute_batch("CREATE TABLE tiles(zoom_level INTEGER,tile_column INTEGER,tile_row INTEGER,tile_data BLOB)").unwrap();
        db.execute(
            "INSERT INTO tiles VALUES(3,2,2,?)",
            [std::fs::read(path).unwrap()],
        )
        .unwrap();
        drop(db);
        for s in [Source::Folder(dir.clone()), Source::Db(db_path)] {
            assert!(tile(&s, (3, 2, 2)).is_none());
            let hit = tile(&s, (3, 2, 5)).unwrap();
            assert_eq!(hit.size, [8, 8]);
            assert_eq!(hit.pixels[0], Color32::from_rgb(54, 32, 211));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn projection_roundtrip() {
        for (a, b) in [(-81., -179.), (0., 0.), (50.85, 4.35), (84., 178.)] {
            let (x, y) = unproject(project(a, b));
            assert!((x - a).abs() < 1e-8 && (y - b).abs() < 1e-8);
        }
    }
    #[test]
    fn explicit_xyz_only() {
        assert!(remote_ok("https://localhost:9000/tiles"));
        for url in [
            "file:///tmp",
            "https://",
            "http://user@host",
            "-K",
            "https://server?q=1",
        ] {
            assert!(!remote_ok(url));
        }
    }
}
