//! Ordered delivery projects. Membership never follows active browser focus.
use crate::{Browser, develop, egui, gallery, name, speed};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

mod book;
mod favourites;
mod filmstrip;
mod panels;
mod project;
mod proof;
mod publish;
mod slides;
#[cfg(test)]
mod tests;
pub(crate) mod views;
mod web;
mod welcome;
mod workflow;
use project::*;
pub(crate) use project::{CopyCheck, resolve_copy};
use publish::{Job, Status};
pub(crate) use workflow::SiteDraft;
pub(crate) fn copy_hash(recipe: &develop::Recipe) -> Result<u64> {
    Ok(hash(&serde_json::to_vec(recipe).map_err(err)?))
}
#[derive(Default)]
pub(crate) struct Workspace {
    view: views::View,
    drawer: Option<bool>,
    playing: Option<std::time::Instant>,
    slide: Option<Box<slides::Slide>>,
    preview_cache: Option<crate::disk::Cache>,
    proxies: Option<Box<proof::Proxies>>,
    strip: filmstrip::Strip,
    project: Project,
    file: Option<(PathBuf, u64)>,
    dirty: bool,
    closing: bool,
    page: Option<usize>,
    reveal: Option<usize>,
    confirm: Option<Confirm>,
    note: String,
    status: HashMap<u64, Status>,
    reviewed_jpeg_folder: Option<publish::FolderId>,
    job: Option<Job>,
    web_job: Option<web::Build>,
    reply_review: Option<Box<web::ReplyReview>>,
    reply_paste: Option<std::time::Instant>,
    web_destination: Option<PathBuf>,
    workflow_folder_id: Option<(u64, u64)>,
    web_mode: bool,
    destination: Option<PathBuf>,
    copies: Option<(u64, Vec<(String, u64, String)>)>,
}
enum Confirm {
    Replace(Vec<PathBuf>),
    ReplaceWorkingSet(Vec<crate::working_set::Pick>),
    Open,
    New,
}
enum Action {
    Workflow,
    Favourites,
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
fn photo_count(count: usize) -> String {
    if count == 1 {
        "1 photo".into()
    } else {
        format!("{count} photos")
    }
}
impl Workspace {
    pub(crate) fn leave_view(&mut self) {
        self.cancel_web_review();
        self.reply_review = None;
        self.reply_paste = None;
        self.copies = None;
        self.proxies = None;
        self.strip = Default::default();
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
        self.cancel_web_review();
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
        if path.parent().is_some_and(|dir| self.public_folder(dir)) {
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
        self.note.clear();
    }
    fn include_working_set(&mut self, picks: Vec<crate::working_set::Pick>, replace: bool) {
        match self.project.include_picks(&picks, replace) {
            Ok(()) => {
                self.dirty = true;
                self.status.clear();
                self.note = "Working Set added to the delivery project.".into();
            }
            Err(why) => self.note = format!("Working Set not added: {why}"),
        }
    }
    fn toolbar(&mut self, ui: &mut egui::Ui, selection: &welcome::Selection<'_>) {
        let n = selection.len();
        ui.horizontal_wrapped(|ui| {
            let title = self
                .file
                .as_ref()
                .map(|(p, _)| name(p))
                .unwrap_or_else(|| "New delivery".into());
            ui.add(egui::Label::new(egui::RichText::new(&title).strong()).truncate())
                .on_hover_text(title);
        });
        ui.horizontal_wrapped(|ui| {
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
                    Confirm::Replace(_) | Confirm::ReplaceWorkingSet(_) => {
                        "Replace the list? Missing entries leave the list only. Files stay on disk."
                    }
                    _ => "Discard unsaved changes?",
                });
                if ui.button("Continue").clicked() {
                    match &pending {
                        Confirm::Replace(paths) => self.include(paths.clone(), true),
                        Confirm::ReplaceWorkingSet(paths) => {
                            self.include_working_set(paths.clone(), true)
                        }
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
            return;
        }
        let count = self.project.items.len();
        ui.horizontal_wrapped(|ui| {
            if count > 0 {
                ui.strong(photo_count(count));
            }
            ui.add_enabled_ui(n > 0, |ui| {
                if count == 0 {
                    if ui.button(format!("Use {n} selected")).clicked() {
                        self.include(selection.ordered(), false)
                    }
                } else {
                    if ui.button(format!("Append {n}")).clicked() {
                        self.include(selection.ordered(), false)
                    }
                    if ui.button(format!("Replace with {n}…")).clicked() {
                        self.confirm = Some(Confirm::Replace(selection.ordered()))
                    }
                }
            });
        });
        let set = selection.working_set;
        ui.add_enabled_ui(!set.is_empty(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(format!("Append Working Set ({})", set.len()))
                    .clicked()
                {
                    self.include_working_set(set.to_vec(), false);
                }
                if count > 0
                    && ui
                        .button(format!("Replace with Working Set ({})…", set.len()))
                        .clicked()
                {
                    self.confirm = Some(Confirm::ReplaceWorkingSet(set.to_vec()));
                }
            });
        });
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
        if matches!(self.view.base, 1 | 4 | views::BOOK) {
            views::controls(ui, self.view.base, &mut self.view.prefs);
            ui.weak("144 ppi · sRGB · Print from a PDF viewer");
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
        ui.horizontal_wrapped(|ui| {
            let setting = if self.view.prefs.reuse {
                &mut self.view.prefs.edge
            } else {
                &mut self.project.edge
            };
            let edge = *setting;
            egui::ComboBox::from_id_salt("deliver-edge")
                .selected_text(format!("{edge} px"))
                .show_ui(ui, |ui| {
                    for n in [1600, 2400, 3840] {
                        ui.selectable_value(setting, n, format!("{n} px"));
                    }
                });
            if *setting != edge {
                self.dirty |= !self.view.prefs.reuse;
                self.status.clear()
            }
            if ui.button("Destination…").clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.destination = Some(dir);
                self.status.clear();
                self.note.clear();
            }
            if self.destination.is_some() {
                if ui.button("Check changes").clicked() {
                    self.run(ui.ctx().clone(), false);
                }
            }
        });
        if let Some(p) = &self.destination {
            ui.weak(p.to_string_lossy());
        }
    }
    fn rows(&mut self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let mut menu_open = false;
        let mut choice = None;
        let count = self.project.items.len();
        if count == 0 {
            return;
        }
        let mut remove = None;
        let mut reorder = None;
        let mut request = None;
        let height = if self.view.prefs.compact { 62. } else { 88. };
        let mut scroll = egui::ScrollArea::vertical().id_salt("deliver-list");
        if let Some(target) = self.reveal.take() {
            scroll = scroll
                .vertical_scroll_offset(target as f32 * (height + ui.spacing().item_spacing.y));
        }
        scroll.show_rows(ui, height, count, |ui, range| {
            for index in range {
                let item = &mut self.project.items[index];
                if self.page == Some(index) {
                    let r = egui::Rect::from_min_size(
                        ui.next_widget_position(),
                        egui::vec2(ui.available_width(), height),
                    );
                    ui.painter()
                        .rect_filled(r, 3., ui.visuals().selection.bg_fill);
                }
                let row = ui
                    .push_id(item.id, |ui| {
                        ui.horizontal(|ui| {
                            ui.dnd_drag_source(
                                ui.id().with("order"),
                                MovePhoto(item.id, index),
                                |ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(17., 38.),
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
                            let (r, choose) = ui.allocate_exact_size(
                                egui::vec2(44., height - 6.),
                                egui::Sense::click(),
                            );
                            if choose.on_hover_text("Show in preview").clicked() {
                                self.page = Some(index);
                                self.playing = None;
                            }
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
                                    "Copy",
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
                                    item.display_label(),
                                    if self.web_mode {
                                        if pick.is_some() { "Chosen" } else { "" }
                                    } else {
                                        self.status.get(&item.id).map(Status::label).unwrap_or("")
                                    }
                                );
                                if ui
                                    .add(
                                        egui::Label::new(egui::RichText::new(&label).strong())
                                            .sense(egui::Sense::click())
                                            .truncate(),
                                    )
                                    .on_hover_text(format!(
                                        "{label}\n{}\n{}",
                                        item.path.display(),
                                        pick.unwrap_or("")
                                    ))
                                    .clicked()
                                {
                                    self.page = Some(index);
                                    self.playing = None;
                                }
                                ui.horizontal(|ui| {
                                    if ui
                                        .small_button("Remove")
                                        .on_hover_text("Remove from list only")
                                        .clicked()
                                    {
                                        remove = Some(index)
                                    }
                                    ui.menu_button(
                                        if item.version.is_none() {
                                            "Edit"
                                        } else {
                                            "Copy"
                                        },
                                        |ui| {
                                            menu_open = true;
                                            if self.copies.as_ref().map(|c| c.0) != Some(item.id) {
                                                match develop::versions::delivery_choices(
                                                    &item.path,
                                                ).and_then(|versions| versions.into_iter()
                                                    .map(|(name, recipe, id)| Ok((name, copy_hash(&recipe)?, id)))
                                                    .collect::<Result<Vec<_>>>()) {
                                                    Ok(v) => {
                                                        self.copies = Some((item.id, v))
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
                                                if let Some(stable) = &item.copy_id
                                                    && let Some((new_name, _, _)) = versions.iter().find(|(_, _, id)| id == stable)
                                                    && item.version.as_ref() != Some(new_name) {
                                                    item.version = Some(new_name.clone());
                                                    self.dirty = true;
                                                }
                                                if let Some(selected) = &item.version
                                                    && !versions.iter().any(|(name, hash, id)| name == selected && Some(*hash) == item.copy_hash && item.copy_id.as_ref() == Some(id)) {
                                                    ui.label(format!("Review “{selected}” and choose a copy to confirm it."));
                                                }
                                                let issued = !item.published.is_empty() || self.project.web.issued(item.id);
                                                if issued {
                                                    ui.weak("Published proof · add other edits under a new number.");
                                                }
                                                ui.label("Use this edit or add it alongside with +");
                                                egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                                                    for candidate in std::iter::once(None).chain(versions.iter().cloned().map(Some)) {
                                                        let same = item.matches_choice(&candidate);
                                                        let (label, current) = match &candidate {
                                                            None => ("Working edit", same),
                                                            Some((label, digest, stable)) => (label.as_str(), same && Some(*digest) == item.copy_hash && item.copy_id.as_ref() == Some(stable)),
                                                        };
                                                        ui.horizontal(|ui| {
                                                            if ui.add_enabled(!same, egui::Button::new("+"))
                                                                .on_hover_text("Add alongside as a separate proof").clicked() {
                                                                choice = Some((index, candidate.clone(), true));
                                                                ui.close_menu();
                                                            }
                                                            if ui.add_enabled(!issued || same, egui::SelectableLabel::new(current, label))
                                                                .on_hover_text("Use for this proof number").clicked() {
                                                                choice = Some((index, candidate.clone(), false));
                                                                ui.close_menu();
                                                            }
                                                        });
                                                    }
                                                });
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
        if let Some((index, edit, alongside)) = choice {
            match self.project.choose(index, edit, alongside) {
                Ok(target) => {
                    self.page = Some(target);
                    self.reveal = self.page;
                    self.playing = None;
                    self.slide = None;
                    self.proxies = None;
                    self.dirty = true;
                    self.status.remove(&self.project.items[target].id);
                    self.note.clear();
                    self.copies = None;
                    ui.ctx().request_repaint();
                }
                Err(e) => self.note = e,
            }
        }
        if !menu_open {
            self.copies = None;
        }
        if let Some(path) = request {
            tiles.request(ui.ctx(), path, None);
        }
        if let Some(i) = remove {
            let item = self.project.items.remove(i);
            self.status.remove(&item.id);
            let page = self.page.unwrap_or(0);
            self.page = Some(
                (page - usize::from(i < page)).min(self.project.items.len().saturating_sub(1)),
            );
            self.reveal = self.page;
            self.playing = None;
            self.dirty = true;
        }
        if let Some((i, j)) = reorder {
            self.move_frame(i, j);
        }
    }
}
impl Browser {
    pub(crate) fn deliver_ui(&mut self, ui: &mut egui::Ui) {
        let d = &mut self.delivery;
        if !self.store.enabled {
            d.preview_cache = None;
        } else if d.preview_cache.is_none() {
            d.preview_cache = self.store.disk.clone();
        }
        d.poll(ui.ctx());
        if d.show_reply_review(ui.ctx()) || d.show_web_review(ui.ctx()) {
            return;
        }
        self.nav.tiles.poll(ui.ctx());
        let selection = welcome::Selection {
            paths: &self.paths,
            selected: &self.desk.multi,
            active: self.selected,
            working_set: self.working_set.picks(),
        };
        let action = d.columns(ui, &selection, &mut self.nav.tiles);
        if let Some(action) = action {
            let favourites = matches!(action, Action::Favourites);
            let rows = d.project.workflow_rows(favourites);
            let files = rows
                .items
                .iter()
                .map(|i| i.path.clone())
                .collect::<Vec<_>>();
            match action {
                Action::Workflow | Action::Favourites => {
                    if self.desk.export_dialog.retained() || self.desk.export_dialog.busy() {
                        d.note =
                            "Finish the current output job before changing Workflow inputs.".into();
                        return;
                    }
                    match rows.workflow_source() {
                        Ok(recipe) => {
                            let mut missing: HashSet<_> =
                                files.iter().map(PathBuf::as_path).collect();
                            for path in &self.paths {
                                missing.remove(path.as_path());
                                if missing.is_empty() {
                                    break;
                                }
                            }
                            let project_unrated = !missing.is_empty();
                            let mut files = files.into_iter();
                            let Some(first) = files.next() else { return };
                            self.desk.export_job = Some((first, files.collect(), recipe));
                            self.desk
                                .export_dialog
                                .open_browser(&self.desk.output_defaults);
                            self.desk.export_dialog.project_unrated = project_unrated;
                            self.desk
                                .export_dialog
                                .set_project_copies(rows.workflow_copies());
                            self.desk.export_dialog.client_favourites = favourites;
                            d.leave_view();
                            self.studio.project_flow();
                            ui.ctx().request_repaint();
                        }
                        Err(e) => d.note = e,
                    }
                }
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
