//! Delivery owns no additional native window or browser. Panels reserve their own
//! clipping and scroll areas. On narrow displays they become switchable drawers.
use super::*;
use egui::{Rect, Ui, vec2};
const DIV: f32 = 7.;
pub(super) fn sketch_widths(width: f32, prefs: views::Panels) -> (f32, f32) {
    let columns = layout(width, prefs, None);
    (columns.left, columns.right)
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    left: f32,
    right: f32,
    solo: bool,
}
fn layout(width: f32, p: views::Panels, drawer: Option<bool>) -> Columns {
    let mut c = Columns {
        left: 0.,
        right: 0.,
        solo: false,
    };
    if width >= 920. {
        c.left = if p.left { p.source as f32 } else { 0. };
        c.right = if p.right { p.settings as f32 } else { 0. };
        let overflow = (c.left + c.right + 2. * DIV + 390. - width).max(0.);
        let shrink = (c.left - 260.).max(0.).min(overflow);
        c.left -= shrink;
        c.right = (c.right - (overflow - shrink)).max(0.);
    } else {
        let choice = drawer.or_else(|| (width >= 640. && p.right).then_some(true));
        c.solo = width < 640. && choice.is_some();
        let limit = if c.solo { width } else { width - 355. };
        match choice {
            Some(true) => {
                c.right = if c.solo {
                    width
                } else {
                    (p.settings as f32).min(limit)
                }
            }
            Some(false) => {
                c.left = if c.solo {
                    width
                } else {
                    (p.source as f32).min(limit)
                }
            }
            _ => {}
        }
    }
    c
}
fn panel(parent: &mut Ui, id: &str, rect: Rect, center: bool) -> Ui {
    let mut ui = parent.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect.shrink(7.)));
    ui.set_clip_rect(parent.clip_rect().intersect(rect));
    let bg = if center {
        ui.visuals().extreme_bg_color
    } else {
        ui.visuals().panel_fill
    };
    ui.painter().rect_filled(rect, 3., bg);
    ui.spacing_mut().item_spacing = vec2(4., 5.);
    ui
}
fn splitter(ui: &mut Ui, area: Rect, boundary: f32, right: bool, width: &mut u16) {
    let bounds = egui::Rect::from_center_size(
        egui::pos2(boundary, area.center().y),
        vec2(DIV, area.height()),
    );
    let response = ui
        .interact(
            bounds,
            ui.id().with(("deliver-divider", right)),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to resize · Double-click to reset");
    if response.double_clicked() {
        *width = if right { 266 } else { 300 };
    } else if response.dragged()
        && let Some(p) = response.interact_pointer_pos()
    {
        *width = if right {
            (area.right() - p.x).round().clamp(222., 440.) as u16
        } else {
            (p.x - area.left()).round().clamp(260., 460.) as u16
        };
    }
    if response.hovered() || response.dragged() {
        ui.painter()
            .rect_filled(bounds, 2., ui.visuals().selection.bg_fill);
    }
    ui.painter().vline(
        boundary,
        area.center().y - 16. ..=area.center().y + 16.,
        ui.visuals().widgets.noninteractive.fg_stroke,
    );
}
impl Workspace {
    fn templates(&mut self, ui: &mut Ui) {
        let names: &[&str] = match self.view.base {
            0 => &["Web JPEG", "Large JPEG", "3840 TIFF"],
            1 | 4 => &["Single", "2 × 2", "3 × 4", "4 × 5"],
            2 | 3 => &["Grid", "Story", "Contact sheet"],
            5 => &["Quick", "Review", "Slow"],
            views::BOOK => &["Classic", "Wide", "Portfolio"],
            _ => &["1600 px", "2400 px", "3840 px"],
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong("Templates");
            for (i, label) in names.iter().enumerate() {
                if ui
                    .small_button(*label)
                    .on_hover_text("Apply layout and output settings without writing files")
                    .clicked()
                {
                    let s = &mut self.view.prefs;
                    match self.view.base {
                        0 => {
                            s.reuse = true;
                            s.format = if i == 2 { 3 } else { 0 };
                            s.quality = [82, 95, 95][i];
                            s.edge = [1600, 3840, 3840][i];
                        }
                        1 | 4 => {
                            (s.cols, s.rows) = [(1, 1), (2, 2), (3, 4), (4, 5)][i];
                            s.pages = true;
                            s.numbers = i != 0;
                        }
                        2 | 3 => {
                            s.layout = i as u8;
                            s.pages = true;
                        }
                        views::BOOK => {
                            s.margin = [20, 12, 42][i];
                            s.landscape = i == 1;
                            s.pages = true;
                        }
                        5 => {
                            s.seconds = [2, 5, 10][i];
                            s.pages = false;
                        }
                        _ => {
                            s.edge = [1600, 2400, 3840][i];
                            s.reuse = true;
                            self.status.clear();
                        }
                    }
                }
            }
        });
    }
    fn primary(&mut self, ui: &mut Ui, selection: &welcome::Selection<'_>) -> Option<Action> {
        let n = self.project.items.len();
        let base = self.view.base;
        let working = self.project.items.iter().all(|i| i.version.is_none());
        let changed = self.status.values().filter(|s| s.queued()).count();
        let mut enabled = true;
        let title = if n == 0 {
            enabled = selection.len() > 0;
            format!("Use {} selected", selection.len())
        } else {
            match base {
                0 | 1 | 4 | views::BOOK => {

                    match base {
                        0 if !working => "Export via Workflow…",
                        0 => "Export options…",
                        1 => "Save contact sheet…",
                        views::BOOK => "Save book PDF…",
                        _ => "Save print PDF…",
                    }
                    .to_owned()
                }
                2 | 3 => self.web_action().to_owned(),
                5 => if self.playing.is_some() {
                    "Pause"
                } else {
                    "Play slideshow"
                }
                .to_owned(),
                _ if self.destination.is_none() => "Choose destination…".to_owned(),
                _ if self.status.len() != n || changed == 0 => "Check changes".to_owned(),
                _ => format!("Publish {changed} JPEGs"),
            }
        };
        let style = &ui.visuals().selection;
        let button = egui::Button::new(
            egui::RichText::new(title)
                .strong()
                .color(style.stroke.color),
        )
        .fill(style.bg_fill)
        .min_size(vec2(ui.available_width(), 34.));
        let primary = ui
            .add_enabled(enabled, button)
            .on_disabled_hover_text("Select photos in Browse first.");
        if self.web_mode && n > 0 && enabled {
            crate::guidance::anchor(
                ui.ctx(),
                "Build site",
                primary.rect.intersect(ui.clip_rect()),
            );
        }
        if primary.clicked() {
            if n == 0 {
                self.include(selection.ordered(), false);
                self.drawer = None;
                return None;
            }
            match base {
                0 if !working => return Some(Action::Workflow),
                0 => return Some(Action::Export),
                1 | 4 | views::BOOK => {
                    if let Err(e) = self.start_sheet(ui.ctx().clone()) {
                        self.note = e;
                    }
                }
                2 | 3 => {
                    if let Some(dir) = self.web_destination.clone() {
                        if let Err(e) = self.start_web(dir, ui.ctx().clone()) {
                            self.note = e;
                        }
                    } else {
                        self.web_destination = rfd::FileDialog::new().pick_folder();
                    }
                }
                5 => {
                    self.view.prefs.pages = false;
                    self.drawer = None;
                    self.playing = if self.playing.is_some() {
                        None
                    } else {
                        Some(std::time::Instant::now())
                    };
                }
                _ if self.destination.is_none() => {
                    self.destination = rfd::FileDialog::new().pick_folder();
                    self.status.clear();
                }
                _ => self.run(ui.ctx().clone(), self.status.len() == n && changed > 0),
            }
        }
        None
    }
    pub(crate) fn panel_bar(&mut self, ui: &mut Ui, width: f32) {
        let p = &mut self.view.prefs.panels;
        let c = layout(width, *p, self.drawer);
        ui.horizontal_wrapped(|ui| {
            let project = ui.selectable_label(c.left > 0., "Project");
            if self.web_mode && self.web_job.is_none() && self.job.is_none() {
                crate::guidance::first_use(
                    ui.ctx(),
                    views::NAMES[self.view.base],
                    project.rect.intersect(ui.clip_rect()),
                );
            }
            if project.clicked() {
                if width >= 920. {
                    p.left = !p.left;
                } else {
                    self.drawer = if c.left > 0. { None } else { Some(false) };
                }
            }
            if width < 920.
                && ui
                    .selectable_label(!c.solo && c.left == 0. && c.right == 0., "Preview")
                    .clicked()
            {
                self.drawer = None;
                if width >= 640. {
                    p.right = false;
                }
            }
            let settings = ui.selectable_label(c.right > 0., "Settings");
            if self.web_mode {
                crate::guidance::anchor(
                    ui.ctx(),
                    "Site settings",
                    settings.rect.intersect(ui.clip_rect()),
                );
            }
            if settings.clicked() {
                if width >= 920. {
                    p.right = !p.right;
                } else {
                    self.drawer = if c.right > 0. { None } else { Some(true) };
                    if width >= 640. {
                        p.right = c.right == 0.;
                    }
                }
            }
            ui.toggle_value(&mut p.strip, "Filmstrip").on_hover_text(
                "Show or hide the project filmstrip. Drag its top edge to resize it.",
            );
        });
    }
    fn output_panel(&mut self, ui: &mut Ui) -> Option<Action> {
        let mut action = None;
        let count = self.project.items.len();
        let working = self.project.items.iter().all(|i| i.version.is_none());
        let base = self.view.base;
        ui.heading(views::NAMES[base]);
        ui.separator();
        let section = match base {
            0 => "File settings",
            1 | 4 => "Page layout",
            2 | 3 => "Appearance",
            views::BOOK => "Book layout",
            5 => "Playback",
            _ => "Local JPEGs",
        };
        ui.strong(section);
        if count > 0 && base == 0 && !working {
            ui.label("Choose the format and destination in Workflow. Review each named copy before running the export.");
        } else if count > 0 {
            self.publishing(ui);
        } else {
            if base == 0 {
                ui.checkbox(&mut self.view.prefs.reuse, "Override export defaults");
            }
            if base == 6 {
                let mut local = self.view.prefs;
                if !local.reuse {
                    local.edge = self.project.edge;
                }
                let initial = local.edge;
                views::controls(ui, base, &mut local);
                if initial != local.edge {
                    self.view.prefs.edge = local.edge;
                    self.view.prefs.reuse = true;
                }
            } else if base != 0 || self.view.prefs.reuse {
                views::controls(ui, base, &mut self.view.prefs);
            }
            ui.weak("Use the Browse selection to start a delivery project.");
        }
        if matches!(base, 1 | 4 | views::BOOK) {
            let s = self.view.prefs;
            let (mut width, mut height) = if s.letter {
                (215.9, 279.4)
            } else {
                (210., 297.)
            };
            if s.landscape {
                std::mem::swap(&mut width, &mut height);
            }
            let margin = s.margin as f32 * 25.4 / 72.;
            ui.small(format!("{width} × {height} mm · Margin {margin:.1} mm"));
            if base == views::BOOK {
                ui.label(
                    "The first photo is the cover. Drag in the filmstrip to change the order.",
                );
                ui.small(format!(
                    "{count} PDF pages · One photo per page · No captions or filenames"
                ));
            } else {
                ui.small(format!("{} photos per page", s.cols * s.rows));
            }
            ui.checkbox(
                &mut self.view.prefs.panels.guides,
                if base == views::BOOK {
                    "Show image bounds"
                } else {
                    "Show cell guides"
                },
            );
        }
        if self.web_mode {
            let phone = ui.checkbox(&mut self.view.prefs.panels.phone, "Phone layout preview");
            crate::guidance::anchor(
                ui.ctx(),
                "Phone preview",
                phone.rect.intersect(ui.clip_rect()),
            );
        }
        if count == 0 {
            return None;
        }
        ui.separator();
        ui.strong(photo_count(count));
        if (base != 0 || working) && ui.button(if base == 3 { "Open all in Workflow…" } else { "Open in Workflow…" })
            .on_hover_text("Use this project order and the first photo as the active edit. Review the flowchart before running.")
            .clicked()
        {
            action = Some(Action::Workflow);
        }
        if base == 0 && working {
            ui.weak("Set the folder, naming and watermark before saving.");
        }
        if self.web_mode {
            if base == 3 && self.favourite_controls(ui) {
                action = Some(Action::Favourites);
            }
            if ui
                .add_enabled(working, egui::Button::new("Standalone gallery…"))
                .clicked()
            {
                action = Some(Action::Gallery)
            }
        }
        if !working && self.web_mode {
            ui.weak("This site includes saved versions. Standalone galleries require working edits.");
        }
        if base == 6 {
            for kind in [
                Status::Current,
                Status::New,
                Status::Changed,
                Status::Missing,
            ] {
                let n = self.status.values().filter(|s| **s == kind).count();
                if n > 0 {
                    ui.label(format!("{n} {}", kind.label()));
                }
            }
        }
        if let Some(item) = self.project.items.get(self.page.unwrap_or(0)) {
            ui.separator();
            ui.strong("Preview source");
            ui.add(egui::Label::new(name(&item.path)).truncate())
                .on_hover_text(item.path.display().to_string());
            ui.label(item.version.as_deref().unwrap_or("Working edit"));
            if base == 6 {
                ui.label(format!("Photo-{:05}.jpg", item.id));
            }
            if base == 3
                && let Some(note) = self.project.web.picked(item.id)
            {
                ui.label(format!("Private client note · {note}"));
            }
        }
        action
    }
    pub(super) fn columns(
        &mut self,
        ui: &mut Ui,
        selection: &welcome::Selection<'_>,
        tiles: &mut crate::library::Thumbs,
    ) -> Option<Action> {
        let mut action = None;
        let width = ui.available_width();
        if width < 920. {
            self.panel_bar(ui, width);
        }
        if !self.note.is_empty() {
            ui.horizontal(|ui| {
                if ui.small_button("Dismiss").clicked() {
                    self.note.clear();
                }
                ui.add(egui::Label::new(self.note.as_str()).truncate())
                    .on_hover_text(&self.note);
            });
        }
        if let Some(job) = &self.web_job {
            job.progress(ui, self.project.items.len());
        } else if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Checking and publishing {} / {}",
                    job.done,
                    self.project.items.len()
                ));
                if ui.button("Cancel").clicked() {
                    speed::stop(&job.cancel)
                }
            });
        }
        let busy = self.job.is_some() || self.web_job.is_some();
        let mut area = ui.available_rect_before_wrap();
        if area.height() < 30. || width < 50. {
            return None;
        }
        let c = layout(width, self.view.prefs.panels, self.drawer);
        let strip = self.strip_area(&mut area);
        if let Some(proxies) = self.proxies.as_mut() {
            proxies.prepare(ui.ctx());
        }
        let mut middle = area;
        if c.left > 0. {
            let mut r = area;
            r.max.x = r.min.x + c.left;
            middle.min.x = r.right() + DIV;
            if !c.solo {
                splitter(
                    ui,
                    area,
                    r.right() + DIV / 2.,
                    false,
                    &mut self.view.prefs.panels.source,
                );
            }
            let mut left = panel(ui, "source", r, false);
            if busy {
                left.disable();
            }
            let max_h = (left.available_height() - 94.).max(65.);
            egui::ScrollArea::vertical()
                .id_salt("project-tools")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(&mut left, |ui| {
                    ui.strong("Delivery project");
                    self.toolbar(ui, selection);
                    if self.confirm.is_none() {
                        ui.separator();
                        self.templates(ui);
                    }
                    if !self.project.items.is_empty() {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Photo order").on_hover_text(
                                "Changing the Browse selection leaves this project intact.",
                            );
                            ui.checkbox(&mut self.view.prefs.compact, "Compact");
                        });
                    } else {
                        ui.weak("Open a saved project or start with photos from Browse.");
                    }
                });
            if self.confirm.is_some() {
                left.disable();
            }
            self.rows(&mut left, tiles);
        }
        if c.right > 0. {
            let mut r = area;
            r.min.x = r.max.x - c.right;
            middle.max.x = r.left() - DIV;
            if !c.solo {
                splitter(
                    ui,
                    area,
                    r.left() - DIV / 2.,
                    true,
                    &mut self.view.prefs.panels.settings,
                );
            }
            let mut right = panel(ui, "output", r, false);
            if busy || self.confirm.is_some() {
                right.disable();
            }
            let body_height = (right.available_height() - 44.).max(1.);
            egui::ScrollArea::vertical()
                .id_salt(("settings", self.view.base))
                .max_height(body_height)
                .auto_shrink([false, false])
                .show(&mut right, |ui| {
                    action = self.output_panel(ui);
                });
            if let Some(output) = self.primary(&mut right, selection) {
                action = Some(output);
            }
        }
        if c.solo {
            if let Some(r) = strip {
                self.filmstrip(ui, r, tiles, busy);
            }
            self.playing = None;
            return action;
        }
        let mut center = panel(ui, "preview", middle, true);
        if self.confirm.is_some() {
            center.label("Review the pending change in Project.");
        } else if self.project.items.is_empty() {
            self.leave_view();
            action = self.welcome(&mut center, selection, tiles);
        } else {
            self.preview(&mut center, tiles);
        }
        if let Some(r) = strip {
            self.filmstrip(ui, r, tiles, busy);
        }
        action
    }
    fn preview(&mut self, ui: &mut Ui, tiles: &mut crate::library::Thumbs) {
        let n = self.project.items.len();
        let mut index = self.page.unwrap_or(0).min(n - 1);
        let base = self.view.base;
        let pages = &mut self.view.prefs.pages;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(pages, false, if base == 5 { "Slideshow" } else { "Photo" });
            ui.selectable_value(
                pages,
                true,
                match base {
                    views::BOOK => "Spreads",
                    1 | 4 => "Page",
                    2 | 3 => "Gallery",
                    _ => "Overview",
                },
            );
            if !*pages && base != 5 {
                ui.separator();
                if ui
                    .add_enabled(index > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    index -= 1;
                }
                ui.label(format!("{} / {n}", index + 1));
                if ui
                    .add_enabled(index + 1 < n, egui::Button::new("Next"))
                    .clicked()
                {
                    index += 1;
                }
                if ui.button("Refresh").clicked() {
                    self.slide = None;
                }
            }
        });
        if self.page != Some(index) {
            self.reveal = Some(index);
        }
        self.page = Some(index);

        if *pages {
            self.slide = None;
            self.playing = None;
            if base == views::BOOK {
                self.book(ui);
            } else {
                self.proof(ui, tiles);
            }
        } else if base == 5 {
            self.slideshow(ui);
            if self.page != Some(index) {
                self.reveal = self.page;
            }
        } else {
            self.slide
                .get_or_insert_with(Default::default)
                .present(ui, &self.project.items[index], self.preview_cache.as_ref());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_keeps_preview_and_drawers_reachable() {
        let mut prefs = views::Panels::default();
        for width in [920., 1024., 1366., 1920.] {
            for (l, r) in [(260, 222), (460, 440), (300, 266)] {
                prefs.source = l;
                prefs.settings = r;
                let c = layout(width, prefs, None);
                assert!(c.left >= 260. && c.right >= 222.);
                assert!(width - c.left - c.right - 2. * DIV >= 390.);
            }
        }
        assert!(layout(800., prefs, None).left == 0.);
        assert!(layout(800., prefs, Some(false)).right == 0.);
        assert!(layout(500., prefs, Some(true)).solo);
        assert!(layout(500., prefs, None).right == 0.);
    }
}
