//! Ordered delivery projects. Membership never follows active browser focus.
use crate::{Browser, develop, egui, gallery, name, speed};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

mod project;
mod proof;
mod publish;
mod slides;
#[cfg(test)]
mod tests;
pub(crate) mod views;
mod web;
mod welcome;
use project::*;
use publish::{Job, Status};
#[derive(Default)]
pub(crate) struct Workspace {
    view: views::View,
    playing: Option<std::time::Instant>,
    slide: Option<Box<slides::Slide>>,
    project: Project,
    file: Option<(PathBuf, u64)>,
    dirty: bool,
    closing: bool,
    page: Option<usize>,
    reveal: Option<usize>,
    confirm: Option<Confirm>,
    note: String,
    status: HashMap<u64, Status>,
    job: Option<Job>,
    web_job: Option<web::Build>,
    web_destination: Option<PathBuf>,
    web_mode: bool,
    destination: Option<PathBuf>,
    copies: Option<(u64, Vec<String>)>,
}
enum Confirm {
    Replace(Vec<PathBuf>),
    Open,
    New,
}
enum Action {
    Export,
    Gallery,
}
struct MovePhoto(u64, usize);
fn move_button(ui: &mut egui::Ui, enabled: bool, earlier: bool) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(egui::vec2(28., 21.)),
    );
    let center = response.rect.center();
    let direction = if earlier { -1. } else { 1. };
    let tip = center + egui::vec2(0., 5. * direction);
    let color = ui.style().interact(&response).fg_stroke.color;
    let stroke = egui::Stroke::new(
        1.6_f32,
        if enabled {
            color
        } else {
            color.gamma_multiply(0.35)
        },
    );
    for offset in [-5., 5.] {
        ui.painter()
            .line_segment([tip, center + egui::vec2(offset, 0.)], stroke);
    }
    ui.painter()
        .line_segment([tip, center - egui::vec2(0., 5. * direction)], stroke);
    response
        .on_hover_text(if earlier {
            "Move one position earlier"
        } else {
            "Move one position later"
        })
        .clicked()
}
impl Workspace {
    pub(crate) fn leave_view(&mut self) {
        self.playing = None;
        self.slide = None;
    }
    fn new_project(&mut self) {
        let view = self.view;
        *self = Self::default();
        self.activate(view);
    }
    pub(crate) fn background(&mut self, ctx: &egui::Context) {
        self.poll_web(ctx);
        if self.job.is_some() {
            self.poll(ctx);
        }
    }

    pub(crate) fn request_close(&mut self, ctx: &egui::Context) -> bool {
        if self.job.is_some() || self.web_job.is_some() || self.dirty {
            self.closing = true;
            ctx.request_repaint();
        }
        self.closing
    }

    pub(crate) fn guard_close(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| i.viewport().close_requested()) && self.request_close(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if !self.closing {
            return false;
        }
        egui::Modal::new(egui::Id::new("delivery-close")).show(ctx,|ui|{
            ui.set_max_width(380.);
            if let Some(job)=&self.web_job {
                ui.heading("Delivery in progress");
                if ui.button("Cancel remaining work").clicked(){speed::stop(&job.cancel)}
            } else if let Some(job)=&self.job {
                ui.heading("Delivery in progress");
                ui.label("Completed files stay in the destination. Wait for the queue to finish or cancel the remaining items.");
                if ui.button("Cancel remaining jobs").clicked(){speed::stop(&job.cancel)}
            } else if self.dirty {
                ui.heading("Save the delivery project?");
                ui.label("Save the order, captions and publication history to continue this delivery later.");
                if !self.note.is_empty(){ui.weak(&self.note);}
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Save and close").clicked(){self.save(false)}
                    if ui.button("Discard project changes").clicked(){self.dirty=false;}
                });
            }
            if !self.dirty && self.job.is_none() && self.web_job.is_none(){
                self.closing=false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if ui.button("Keep open").clicked() || ui.input(|i|i.key_pressed(egui::Key::Escape)) {
                self.closing=false;
            }
        });
        true
    }
    fn open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("FastBridge delivery", &["fbdelivery"])
            .pick_file()
        {
            match Project::load(&path) {
                Ok((project, hash)) => {
                    self.new_project();
                    self.project = project;
                    self.file = Some((path, hash));
                }
                Err(e) => self.note = e,
            }
        }
    }
    fn save(&mut self, as_new: bool) {
        let (path, previous) = if !as_new && let Some((p, h)) = &self.file {
            (p.clone(), Some(*h))
        } else {
            let Some(mut p) = rfd::FileDialog::new()
                .add_filter("FastBridge delivery", &["fbdelivery"])
                .set_file_name("Proof.fbdelivery")
                .save_file()
            else {
                return;
            };
            p.set_extension("fbdelivery");
            (p, None)
        };
        if self
            .web_destination
            .as_ref()
            .is_some_and(|web| path.starts_with(web))
            || self.project.web.contains_public_path(&path)
        {
            self.note = "Save the private project outside your web proof folder.".into();
            return;
        }
        match self.project.save(&path, previous) {
            Ok(h) => {
                self.file = Some((path, h));
                self.dirty = false;
                self.note = "Project saved locally".into();
            }
            Err(e) => self.note = e,
        }
    }
    fn include(&mut self, paths: Vec<PathBuf>, replace: bool) {
        self.project.include(paths, replace);
        self.dirty = true;
        self.status.clear();
        self.note="Project order is independent of Browse. Changes to the selection will not change this list.".into();
    }
    fn toolbar(&mut self, ui: &mut egui::Ui, selection: &welcome::Selection<'_>) -> Option<Action> {
        let mut action = None;
        let n = selection.len();
        ui.horizontal_wrapped(|ui| {
            ui.heading(
                self.file
                    .as_ref()
                    .map(|(p, _)| name(p))
                    .unwrap_or_else(|| "New delivery".into()),
            );
            if self.dirty {
                ui.weak("Unsaved");
            }
            if ui.button("New").clicked() {
                if self.dirty {
                    self.confirm = Some(Confirm::New)
                } else {
                    self.new_project()
                }
            }
            if ui.button("Open…").clicked() {
                if self.dirty {
                    self.confirm = Some(Confirm::Open)
                } else {
                    self.open()
                }
            }
            if ui.button("Save").clicked() {
                self.save(false)
            }
            if ui.button("Save as…").clicked() {
                self.save(true)
            }
        });
        if let Some(pending) = self.confirm.take() {
            let mut keep = true;
            ui.horizontal_wrapped(|ui| {
                ui.label(match &pending {
                    Confirm::Replace(_) => {
                        "Replace the list? Missing entries leave the list only. Files stay on disk."
                    }
                    _ => "Discard unsaved changes?",
                });
                if ui.button("Continue").clicked() {
                    match &pending {
                        Confirm::Replace(paths) => self.include(paths.clone(), true),
                        Confirm::Open => self.open(),
                        Confirm::New => self.new_project(),
                    }
                    keep = false;
                }
                if ui.button("Cancel").clicked() {
                    keep = false
                }
            });
            if keep {
                self.confirm = Some(pending)
            }
            return None;
        }
        let count = self.project.items.len();
        if count == 0 {
            return None;
        }
        let working = self.project.items.iter().all(|i| i.version.is_none());
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{count} photos"));
            ui.add_enabled_ui(n > 0, |ui| {
                if ui.button(format!("Append {n}")).clicked() {
                    self.include(selection.ordered(), false)
                }
                if ui.button(format!("Replace with {n}…")).clicked() {
                    self.confirm = Some(Confirm::Replace(selection.ordered()))
                }
            });
            ui.separator();
            ui.add_enabled_ui(count > 0 && working, |ui| {
                if self.view.base == 0 && ui.button("Export options…").clicked() {
                    action = Some(Action::Export)
                }
                if self.web_mode && ui.button("Standalone gallery…").clicked() {
                    action = Some(Action::Gallery)
                }
            });
        });
        if !working {
            ui.weak(
                "Named copies work in Local JPEGs and Web proof. Standalone export and gallery use working edits.",
            );
        }
        action
    }
    fn publishing(&mut self, ui: &mut egui::Ui) {
        if self.view.base == 0 {
            ui.checkbox(
                &mut self.view.prefs.reuse,
                "Override export format and long edge",
            );
            if self.view.prefs.reuse {
                views::controls(ui, 0, &mut self.view.prefs)
            }
            return;
        }
        if matches!(self.view.base, 1 | 4) {
            views::controls(ui, self.view.base, &mut self.view.prefs);
            ui.horizontal_wrapped(|ui| {
                let ready = self.project.items.iter().all(|i| i.version.is_none());
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(if self.view.base == 4 {
                            "Save print PDF…"
                        } else {
                            "Save contact sheet…"
                        }),
                    )
                    .clicked()
                {
                    if let Err(e) = self.start_sheet(ui.ctx().clone()) {
                        self.note = e;
                    }
                }
                ui.weak("144 ppi · sRGB · Print from a PDF viewer");
            });
            return;
        }
        if self.view.base == 5 {
            views::controls(ui, 5, &mut self.view.prefs);
            return;
        }
        if self.web_mode {
            views::controls(ui, self.view.base, &mut self.view.prefs);
            self.web_controls(ui);
            return;
        }
        ui.horizontal_wrapped(|ui|{
            let setting=if self.view.prefs.reuse{&mut self.view.prefs.edge}else{&mut self.project.edge};
            let edge=*setting;
            egui::ComboBox::from_id_salt("deliver-edge").selected_text(format!("{edge} px")).show_ui(ui,|ui|{
                for n in [1600,2400,3840]{ui.selectable_value(setting,n,format!("{n} px"));}
            });
            if *setting!=edge {self.dirty|=!self.view.prefs.reuse;self.status.clear()}
            if ui.button("Destination…").clicked() && let Some(dir)=rfd::FileDialog::new().pick_folder(){
                self.destination=Some(dir);self.status.clear();self.note.clear();
            }
            if self.destination.is_some(){
                if ui.button("Check changes").clicked(){self.run(ui.ctx().clone(),false);}
                let changed=self.status.values().filter(|s|s.queued()).count();
                if ui.add_enabled(changed>0 && self.status.len()==self.project.items.len(),egui::Button::new(format!("Publish {changed} JPEGs")))
                    .on_hover_text("Writes new files and replaces previously published JPEGs with matching fingerprints. Never removes other files.").clicked(){
                    self.run(ui.ctx().clone(),true);
                }
            }
        });
        if let Some(p) = &self.destination {
            ui.weak(p.to_string_lossy());
        }
    }
    fn rows(&mut self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let count = self.project.items.len();
        if count == 0 || self.page.is_none() || self.view.base != 5 {
            self.slide = None;
            self.playing = None;
        }
        if count == 0 {
            return;
        }
        if self.page.is_some() {
            if self.view.base == 5 {
                self.slideshow(ui);
                return;
            }
            self.proof(ui, tiles);
            return;
        }
        let mut remove = None;
        let mut reorder = None;
        let mut request = None;
        let height = if self.view.prefs.compact { 54. } else { 76. };
        let mut scroll = egui::ScrollArea::vertical().id_salt("deliver-list");
        if let Some(target) = self.reveal.take() {
            scroll = scroll
                .vertical_scroll_offset(target as f32 * (height + ui.spacing().item_spacing.y));
        }
        scroll.show_rows(ui, height, count, |ui, range| {
            for index in range {
                let item = &mut self.project.items[index];
                let row = ui
                    .push_id(item.id, |ui| {
                        ui.horizontal(|ui| {
                            ui.dnd_drag_source(
                                ui.id().with("order"),
                                MovePhoto(item.id, index),
                                |ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(24., 38.),
                                        egui::Sense::hover(),
                                    );
                                    let stroke =
                                        egui::Stroke::new(1.7_f32, ui.visuals().text_color());
                                    for y in [-5., 0., 5.] {
                                        ui.painter().hline(
                                            r.center().x - 6. ..=r.center().x + 6.,
                                            r.center().y + y,
                                            stroke,
                                        );
                                    }
                                },
                            )
                            .response
                            .on_hover_text("Drag to reorder this photo in the delivery project");
                            ui.vertical(|ui| {
                                if move_button(ui, index > 0, true) {
                                    reorder = Some((index, index - 1));
                                }
                                if move_button(ui, index + 1 < count, false) {
                                    reorder = Some((index, index + 1));
                                }
                            });
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(88., height - 6.),
                                egui::Sense::hover(),
                            );
                            if item.version.is_none() {
                                match tiles.get(&item.path) {
                                    Some(Ok(tile)) => {
                                        let size = tile.size_vec2();
                                        let scale = (r.width() / size.x).min(r.height() / size.y);
                                        ui.painter().image(
                                            tile.id(),
                                            egui::Rect::from_center_size(r.center(), size * scale),
                                            egui::Rect::from_min_max(
                                                egui::Pos2::ZERO,
                                                egui::pos2(1., 1.),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                    }
                                    None if request.is_none() => request = Some(item.path.clone()),
                                    _ => {}
                                }
                            } else {
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "Virtual copy",
                                    egui::FontId::proportional(12.),
                                    ui.visuals().text_color(),
                                );
                            }
                            ui.vertical(|ui| {
                                ui.set_width((ui.available_width() - 4.).max(40.));
                                let pick = self.project.web.picked(item.id);
                                let label = format!(
                                    "#{:05}   {}    {}",
                                    item.id,
                                    name(&item.path),
                                    if self.web_mode {
                                        if pick.is_some() { "♥ Chosen" } else { "" }
                                    } else {
                                        self.status.get(&item.id).map(Status::label).unwrap_or("")
                                    }
                                );
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&label).strong())
                                        .truncate(),
                                )
                                .on_hover_text(format!(
                                    "{label}\n{}\n{}",
                                    item.path.display(),
                                    pick.unwrap_or("")
                                ));
                                ui.horizontal(|ui| {
                                    if ui
                                        .button("Remove")
                                        .on_hover_text("Remove from list only")
                                        .clicked()
                                    {
                                        remove = Some(index)
                                    }
                                    ui.menu_button(
                                        item.version
                                            .as_deref()
                                            .unwrap_or("Working edit")
                                            .to_owned(),
                                        |ui| {
                                            if self.copies.as_ref().map(|c| c.0) != Some(item.id) {
                                                match develop::versions::delivery_versions(
                                                    &item.path,
                                                ) {
                                                    Ok(v) => {
                                                        self.copies =
                                                            Some((item.id, v.into_keys().collect()))
                                                    }
                                                    Err(e) => {
                                                        ui.label(e);
                                                        return;
                                                    }
                                                }
                                            }
                                            if let Some((_, versions)) = &self.copies {
                                                if versions.is_empty() {
                                                    ui.weak("No named copies");
                                                }
                                                for choice in std::iter::once(None)
                                                    .chain(versions.iter().cloned().map(Some))
                                                {
                                                    if ui
                                                        .selectable_label(
                                                            choice == item.version,
                                                            choice
                                                                .as_deref()
                                                                .unwrap_or("Working edit"),
                                                        )
                                                        .clicked()
                                                    {
                                                        item.version = choice;
                                                        self.dirty = true;
                                                        self.status.remove(&item.id);
                                                        ui.close_menu();
                                                    }
                                                }
                                            }
                                        },
                                    );
                                });
                                if !self.view.prefs.compact {
                                    self.dirty |= ui
                                        .add(
                                            egui::TextEdit::singleline(&mut item.caption)
                                                .hint_text("Private project caption")
                                                .desired_width(f32::INFINITY)
                                                .char_limit(500),
                                        )
                                        .changed();
                                }
                            });
                        });
                    })
                    .response;
                if let Some(source) = row.dnd_hover_payload::<MovePhoto>()
                    && source.0 != item.id
                {
                    ui.painter().hline(
                        row.rect.x_range(),
                        if source.1 < index {
                            row.rect.bottom()
                        } else {
                            row.rect.top()
                        },
                        egui::Stroke::new(2_f32, ui.visuals().selection.bg_fill),
                    );
                }
                if let Some(source) = row.dnd_release_payload::<MovePhoto>()
                    && source.0 != item.id
                    && let Some(from) = self.project.items.iter().position(|i| i.id == source.0)
                {
                    reorder = Some((from, index));
                }
            }
        });
        if let Some(path) = request {
            tiles.request(ui.ctx(), path, None);
        }
        if let Some(i) = remove {
            let item = self.project.items.remove(i);
            self.status.remove(&item.id);
            self.dirty = true;
        }
        if let Some((i, j)) = reorder {
            let moving = self.project.items.remove(i);
            self.project.items.insert(j, moving);
            self.dirty = true;
        }
    }
}
impl Browser {
    pub(crate) fn deliver_ui(&mut self, ui: &mut egui::Ui) {
        let d = &mut self.delivery;
        d.poll(ui.ctx());
        self.nav.tiles.poll(ui.ctx());
        let mut action = None;
        let selection = welcome::Selection {
            paths: &self.paths,
            selected: &self.desk.multi,
            active: self.selected,
        };
        if let Some(job) = &d.web_job {
            job.progress(ui, d.project.items.len());
        } else if let Some(job) = &d.job {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Checking and publishing {} / {}",
                    job.done,
                    d.project.items.len()
                ));
                if ui.button("Cancel").clicked() {
                    speed::stop(&job.cancel)
                }
            });
        } else {
            action = d.toolbar(ui, &selection);
            if !d.project.items.is_empty() && d.confirm.is_none() {
                d.publishing(ui)
            }
        }
        if !d.note.is_empty() {
            ui.label(&d.note);
        }
        ui.separator();
        if !d.project.items.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(d.page.is_none(), "Arrange").clicked() {
                    d.page = None;
                }
                if ui
                    .selectable_label(
                        d.page.is_some(),
                        if d.view.base == 5 {
                            "Slideshow"
                        } else {
                            "Proof pages"
                        },
                    )
                    .clicked()
                {
                    d.page.get_or_insert(0);
                }
                if d.web_mode {
                    ui.weak(format!("{} client favourites", d.project.web.picks.len()));
                } else if !d.status.is_empty() {
                    for kind in [
                        Status::Current,
                        Status::New,
                        Status::Changed,
                        Status::Missing,
                    ] {
                        let count = d.status.values().filter(|s| **s == kind).count();
                        if count > 0 {
                            ui.weak(format!("{count} {}", kind.label()));
                        }
                    }
                }
            });
        }
        ui.add_enabled_ui(
            d.job.is_none() && d.web_job.is_none() && d.confirm.is_none(),
            |ui| {
                if d.project.items.is_empty() && d.confirm.is_none() {
                    action = d.welcome(ui, &selection, &mut self.nav.tiles);
                } else {
                    d.rows(ui, &mut self.nav.tiles)
                }
            },
        );
        if let Some(action) = action {
            let files = d
                .project
                .items
                .iter()
                .map(|i| i.path.clone())
                .collect::<Vec<_>>();
            match action {
                Action::Gallery => {
                    if self.gallery.is_none() {
                        self.gallery = Some(Box::new(gallery::Dialog::new(files)))
                    }
                }
                Action::Export => {
                    if self.desk.export_dialog.retained() {
                        self.desk.export_dialog.foreground();
                        return;
                    }
                    let mut paths = files.into_iter();
                    let Some(first) = paths.next() else { return };
                    match develop::saved_recipe(&first) {
                        Ok(recipe) => {
                            self.desk.export_job = Some((first, paths.collect(), recipe));
                            let prefs = match d.view.output(&self.desk.output_defaults) {
                                Ok(prefs) => prefs,
                                Err(e) => {
                                    d.note = e;
                                    self.desk.export_job = None;
                                    return;
                                }
                            };
                            self.desk
                                .export_dialog
                                .open_selection(&prefs, d.project.items.len() > 1);
                        }
                        Err(e) => d.note = e,
                    }
                }
            }
        }
    }
}
