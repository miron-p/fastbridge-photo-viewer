//! Catalog GPS editing. Files change only through reviewed XMP writes.
mod data;
mod drafts;
mod track;
use crate::{catalog, desk, egui, map, metadata};
use std::path::{Path, PathBuf};
pub(crate) use track::epoch;
type Result<T> = std::result::Result<T, String>;
type Point = (f64, f64);
fn err(e: impl ToString) -> String {
    e.to_string()
}
fn valid(&(lat, lon): &Point) -> bool {
    (-90.0..=90.).contains(&lat) && (-180.0..=180.).contains(&lon)
}
fn parse(a: &str, b: &str) -> Option<Point> {
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?)).filter(valid)
}
fn distance(a: Point, b: Point) -> f64 {
    let h = ((b.0 - a.0).to_radians() / 2.).sin().powi(2)
        + a.0.to_radians().cos()
            * b.0.to_radians().cos()
            * ((b.1 - a.1).to_radians() / 2.).sin().powi(2);
    12742. * h.clamp(0., 1.).sqrt().asin()
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Spot {
    name: String,
    pos: Point,
    km: f64,
    private: bool,
}
fn private(pos: Point, spots: &[Spot]) -> bool {
    spots
        .iter()
        .any(|s| s.private && distance(s.pos, pos) <= s.km)
}
struct Row {
    identity: metadata::PhotoId,
    path: PathBuf,
    old: Option<Point>,
    initial: Option<Option<Point>>,
    point: Option<Point>,
    stamp: Option<String>,
    checked: bool,
}
struct Loaded {
    rows: Vec<Row>,
    spots: Vec<Spot>,
    issues: usize,
}
enum Finished {
    Load(Loaded),
    Track(track::Track),
    Preview(metadata::GpsPlan),
    Note(String),
}
#[derive(Default)]
pub struct Dialog {
    pub visible: bool,
    pub read_xmp: bool,
    rows: Vec<Row>,
    spots: Vec<Spot>,
    map: map::View,
    latitude: String,
    longitude: String,
    km: f64,
    name: String,
    private: bool,
    strip_private: bool,
    drop_checked: bool,
    drafts: drafts::History,
    track: track::Track,
    offset: i32,
    delta: i32,
    gap: i64,
    selection: Option<Vec<PathBuf>>,
    status: String,
    job: Option<std::thread::JoinHandle<Result<Finished>>>,
    preview: Option<metadata::GpsPlan>,
    writing: bool,
}
impl Dialog {
    pub fn take_selection(&mut self) -> Option<Vec<PathBuf>> {
        self.selection.take()
    }
    pub fn open(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let read_xmp = self.read_xmp;
        *self = Self {
            visible: true,
            read_xmp,
            km: 1.,
            gap: 300,
            ..Default::default()
        };
        self.run(move || data::load(paths, read_xmp).map(Finished::Load));
        ctx.request_repaint();
    }
    fn run(&mut self, f: impl FnOnce() -> Result<Finished> + Send + 'static) {
        self.job = Some(std::thread::spawn(f));
        self.status.clear();
    }
    fn set(&mut self, (lat, lon): Point) {
        self.latitude = format!("{lat:.7}");
        self.longitude = format!("{lon:.7}");
    }
    fn select(&mut self, test: impl Fn(&Row) -> bool) {
        self.strip_private = false;
        for row in &mut self.rows {
            row.checked = test(row)
        }
    }
    fn assign(&mut self, pos: Option<Point>) {
        self.propose(|_, row| row.checked.then_some(pos));
    }
    fn poll(&mut self) {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return;
        }
        self.writing = false;
        match self
            .job
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Location worker stopped".into()))
        {
            Err(e) => self.status = e,
            Ok(Finished::Load(l)) => {
                self.rows = l.rows;
                self.spots = l.spots;
                if l.issues > 0 {
                    self.status = format!("{} sidecars could not be read", l.issues)
                }
                if let Some(pos) = self
                    .rows
                    .iter()
                    .filter_map(|r| r.point)
                    .find(|p| !private(*p, &self.spots))
                {
                    self.map.center(pos.0, pos.1);
                    self.set(pos);
                }
            }
            Ok(Finished::Track(t)) => self.track = t,
            Ok(Finished::Preview(p)) => self.preview = Some(p),
            Ok(Finished::Note(s)) => self.status = s,
        }
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.poll();
        if self.writing && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let modal=egui::Modal::new("places".into()).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-56.).clamp(280.,1050.));
            let height=(ctx.screen_rect().height()-56.).clamp(280.,790.);
            ui.set_max_height(height);
            ui.heading("Places");
            if self.job.is_some(){ui.spinner();ctx.request_repaint_after(std::time::Duration::from_millis(100));return}
                if self.drafts.pending.is_some() {
                    self.review_drafts(ui,height);
                }else if let Some(review)=&self.preview{
                    egui::ScrollArea::vertical().id_salt("place_changes").max_height(height-150.).show(ui,|ui|review.ui(ui));
                    ui.small("Check location removals and new coordinates. Embedded, shared and backup locations remain intact.");
                    if ui.button("Write reviewed GPS sidecars").clicked(){
                        let plan=self.preview.take().unwrap();
                        self.writing=true;
                        self.run(move||plan.write().map(Finished::Note));
                    }else if ui.button("Back").clicked(){self.preview=None}
                }else{
                    let space=(height-155.).max(125.);
                    egui::ScrollArea::vertical().id_salt("places_map").max_height(space).min_scrolled_height(space.min(525.)).show(ui,|ui|self.body(ui));
                    ui.separator();
                    self.actions(ui);
                }
            if !self.status.is_empty(){ui.add(egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);}
            if self.job.is_none() && ui.button("Close and discard unsaved GPS changes").clicked(){self.visible=false}
        });
        if self.job.is_none() && modal.should_close() {
            self.visible = false
        }
        if !self.visible {
            self.rows.clear();
            self.drafts = Default::default();
            self.track = Default::default();
            self.map = Default::default();
        }
    }
    fn body(&mut self, ui: &mut egui::Ui) {
        let markers: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.checked)
            .filter_map(|r| r.point)
            .filter(|p| !private(*p, &self.spots))
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.drop_checked,
                "Drag a checked photo to move all checked photos",
            );
            if ui
                .add_enabled(self.drafts.can_undo(), egui::Button::new("Undo GPS change"))
                .clicked()
            {
                self.undo_draft();
            }
        });
        ui.small("Click to set the pin or drag a photo name onto the map. Private markers are hidden. Exports always omit GPS.");
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(245.);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("All").clicked() {
                        self.select(|_| true)
                    }
                    if ui.button("None").clicked() {
                        self.select(|_| false)
                    }
                    if ui.button("Tagged").clicked() {
                        self.select(|r| r.point.is_some())
                    }
                    if ui.button("Missing GPS").clicked() {
                        self.select(|r| r.point.is_none())
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("place_list")
                    .max_height(310.)
                    .show_rows(ui, 25., self.rows.len(), |ui, range| {
                        for i in range {
                            let r = &mut self.rows[i];
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut r.checked, "").changed() {
                                    self.strip_private = false;
                                }
                                if let Some(p) = r.point {
                                    if private(p, &self.spots) {
                                        ui.small("Private");
                                    } else if ui
                                        .small_button("Pin")
                                        .on_hover_text(format!("{:.6}, {:.6}", p.0, p.1))
                                        .clicked()
                                    {
                                        self.map.center(p.0, p.1);
                                        self.latitude = p.0.to_string();
                                        self.longitude = p.1.to_string();
                                    }
                                }
                                ui.dnd_drag_source(ui.id().with(i), i, |ui| {
                                    ui.add(egui::Label::new(crate::name(&r.path)).truncate())
                                        .on_hover_text(r.path.display().to_string())
                                });
                            });
                        }
                    });
            });
            ui.add_space(10.);
            ui.vertical(|ui| {
                if let Some(pos) = self.map.ui(ui, &markers).filter(valid) {
                    if let Some(i) = self.map.take_drop() {
                        self.drop_at(i, pos)
                    }
                    self.set(pos);
                }
            });
        });
        if ui
            .button("Select inside map bounds")
            .on_hover_text(
                "Check all non-private locations in this view, including unchecked photos.",
            )
            .clicked()
        {
            self.strip_private = false;
            for row in &mut self.rows {
                row.checked = row
                    .point
                    .is_some_and(|p| !private(p, &self.spots) && self.map.contains(p));
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Latitude");
            ui.add(egui::TextEdit::singleline(&mut self.latitude).desired_width(108.));
            ui.label("Longitude");
            ui.add(egui::TextEdit::singleline(&mut self.longitude).desired_width(108.));
            let pin = parse(&self.latitude, &self.longitude);
            if ui
                .add_enabled(pin.is_some(), egui::Button::new("Assign to checked"))
                .clicked()
            {
                self.assign(pin)
            }
            if ui.button("Clear checked").clicked() {
                self.assign(None)
            }
        });
        self.tools(ui);
    }
    fn actions(&mut self, ui: &mut egui::Ui) {
        if self.drafts.pending.is_some() {
            ui.ctx().request_repaint();
            return;
        }
        let dirty = self.rows.iter().filter(|r| r.old != r.point).count();
        let n = self.rows.iter().filter(|r| r.checked).count();
        let hidden = self
            .rows
            .iter()
            .filter(|r| r.checked && r.point.is_some_and(|p| private(p, &self.spots)))
            .count();
        if hidden > 0 && self.read_xmp {
            ui.checkbox(&mut self.strip_private,format!("Remove GPS and place fields from {hidden} private XMP sidecars in review")).on_hover_text("Keeps precise pins in the catalog. Original files, shared XMP, free text and backups can still reveal locations.");
        } else {
            self.strip_private = false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{n} checked"));
            if ui
                .add_enabled(
                    dirty > 0,
                    egui::Button::new(format!("Save {dirty} GPS edits locally")),
                )
                .clicked()
            {
                self.status = match data::save(&mut self.rows) {
                    Ok(k) => {
                        self.drafts = Default::default();
                        format!("{k} catalog locations saved")
                    }
                    Err(e) => e,
                };
            }
            if ui
                .add_enabled(
                    n > 0 && dirty == 0 && self.read_xmp,
                    egui::Button::new("Review GPS sidecars…"),
                )
                .clicked()
            {
                let coords = self
                    .rows
                    .iter()
                    .filter(|r| r.checked)
                    .filter_map(|r| {
                        let value = if r.point.is_some_and(|p| private(p, &self.spots)) {
                            if !self.strip_private {
                                return None;
                            }
                            metadata::GpsEdit::Private
                        } else {
                            r.point
                                .map(data::xmp)
                                .map_or(metadata::GpsEdit::Clear, metadata::GpsEdit::Set)
                        };
                        Some((r.path.clone(), r.identity, value))
                    })
                    .collect();
                self.strip_private = false;
                self.run(move || metadata::gps_plan(coords).map(Finished::Preview));
            }
            if ui
                .add_enabled(
                    n > 0 && dirty == 0 && self.job.is_none(),
                    egui::Button::new("Select checked in browser"),
                )
                .clicked()
            {
                self.selection = Some(
                    self.rows
                        .iter()
                        .filter(|r| r.checked)
                        .map(|r| r.path.clone())
                        .collect(),
                );
                self.visible = false;
            }
        });
        ui.small("Precise private pins stay local. Existing metadata stays on the originals. Clearing a catalog pin does not anonymize the source photo.");
    }
}
mod tools;
