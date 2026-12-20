use super::*;
use catalog::Mark;
use egui::{Key, Modifiers, Ui};
use std::collections::{BTreeSet, HashMap};
#[derive(Clone)]
enum Action {
    Info,
    Organize,
    Export,
    Open,
    Stars(u8),
    Label(&'static str),
    Reject(bool),
    Keywords(String),
}
impl Action {
    fn apply(&self, m: &mut Mark) {
        match self {
            Self::Stars(s) => {
                m.stars = *s;
                m.mask |= 1;
            }
            Self::Label(l) => {
                m.label = (*l).into();
                m.mask |= 4;
            }
            Self::Reject(r) => {
                m.reject = *r;
                m.mask |= 2;
            }
            Self::Keywords(s) => {
                catalog::add(&mut m.keywords, s);
                m.mask |= 8;
            }
            _ => {}
        }
    }
}
#[derive(Default)]
struct Selection {
    chosen: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
}
impl Selection {
    fn select(&mut self, i: usize, m: Modifiers) {
        if m.shift {
            let anchor = *self.anchor.get_or_insert(i);
            if !m.command {
                self.chosen.clear();
            }
            self.chosen.extend(i.min(anchor)..=i.max(anchor));
            self.cursor = Some(i);
        } else {
            if !m.command {
                self.chosen.clear();
            }
            if !self.chosen.insert(i) {
                self.chosen.remove(&i);
            }
            self.cursor = if self.chosen.contains(&i) {
                Some(i)
            } else {
                self.chosen.last().copied()
            };
            self.anchor = self.cursor;
        }
    }
    fn all(&mut self, n: usize) {
        self.chosen = (0..n).collect();
        self.cursor = self.chosen.first().copied();
        self.anchor = self.cursor;
    }
}
struct Row {
    path: PathBuf,
    old: Option<Mark>,
    effective: Mark,
}
fn read_marks(files: Vec<PathBuf>, xmp: bool) -> Result<Vec<Row>, String> {
    use rusqlite::OptionalExtension;
    let db = desk::db()?;
    let mut q = db
        .prepare("SELECT stars,reject,label,keywords,collections,mask FROM marks WHERE path=?")
        .map_err(|e| e.to_string())?;
    let mut cache = HashMap::new();
    files
        .into_iter()
        .map(|path| {
            let old = q
                .query_row([catalog::key(&path)], |r| {
                    Ok(Mark {
                        stars: r.get(0)?,
                        reject: r.get(1)?,
                        label: r.get(2)?,
                        keywords: r.get::<_, String>(3)?.lines().map(str::to_owned).collect(),
                        collections: r.get::<_, String>(4)?.lines().map(str::to_owned).collect(),
                        mask: r.get(5)?,
                    })
                })
                .optional()
                .map_err(|e| e.to_string())?;
            let mut effective = old.clone().unwrap_or_default();
            if xmp {
                let external = match metadata::migration_sidecar(&path, &mut cache)? {
                    Some(s) => xmp::parse(&s).ok_or("Could not read XMP sidecar")?,
                    None => xmp::embedded(&path).unwrap_or_default(),
                };
                effective.inherit(&external);
            }
            Ok(Row {
                path,
                old,
                effective,
            })
        })
        .collect()
}
struct Read {
    rx: mpsc::Receiver<Result<Vec<Row>, String>>,
    action: Action,
    revision: u64,
}
#[derive(Default)]
pub(super) struct Pane {
    folder: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    children: Vec<PathBuf>,
    files: Vec<PathBuf>,
    scan: Option<mpsc::Receiver<library::Page>>,
    search: String,
    reverse: bool,
    view: Vec<usize>,
    edge: f32,
    columns: usize,
    selected: Selection,
    focused: bool,
    reveal: bool,
    notice: String,
    keywords: String,
    request: Option<Action>,
    read: Option<Read>,
    refresh: bool,
}
impl Pane {
    fn navigate(&mut self, ctx: &egui::Context, dir: PathBuf, remember: bool) {
        if remember && self.folder != dir && !self.folder.as_os_str().is_empty() {
            self.back.push(self.folder.clone());
            self.forward.clear();
        }
        self.folder = dir;
        self.files.clear();
        self.children.clear();
        self.view.clear();
        self.selected = Default::default();
        self.search.clear();
        self.notice.clear();
        self.request = None;
        self.keywords.clear();
        self.reveal = true;
        self.scan = Some(library::scan(self.folder.clone(), ctx.clone(), false));
    }
    fn filter(&mut self) {
        let q = self.search.to_lowercase();
        self.view = (0..self.files.len())
            .filter(|&i| q.is_empty() || name(&self.files[i]).to_lowercase().contains(&q))
            .collect();
        if self.reverse {
            self.view.reverse();
        }
        self.selected = Default::default();
        self.reveal = true;
        self.request = None;
    }
    fn paths(&self) -> Vec<PathBuf> {
        self.selected
            .chosen
            .iter()
            .map(|&i| self.files[self.view[i]].clone())
            .collect()
    }
    fn key(&mut self, k: Key, m: Modifiers) {
        let n = self.view.len();
        let cur = self.selected.cursor.unwrap_or(0);
        if m.command {
            match k {
                Key::A if m.shift => self.selected = Default::default(),
                Key::A => self.selected.all(n),
                Key::I if m.alt && m.shift => self.request = Some(Action::Info),
                Key::S => self.request = Some(Action::Export),
                _ => {}
            }
        }
        if !m.command && !m.alt {
            match k {
                Key::Escape => {
                    self.selected = Default::default();
                    self.focused = false;
                }
                Key::Enter => self.request = Some(Action::Open),
                Key::X if !m.shift => self.request = Some(Action::Reject(true)),
                Key::V if !m.shift => self.request = Some(Action::Label("Purple")),
                Key::F5 => self.refresh = true,
                _ => {}
            }
            let to = match k {
                Key::Home => Some(0),
                Key::End => Some(n.saturating_sub(1)),
                Key::ArrowUp => Some(cur.saturating_sub(self.columns)),
                Key::ArrowDown => Some(cur + self.columns),
                Key::ArrowLeft => Some(cur.saturating_sub(1)),
                Key::ArrowRight => Some(cur + 1),
                _ => None,
            };
            if let Some(i) = to
                && n > 0
            {
                self.selected.select(i.min(n - 1), m);
                self.reveal = true;
            }
        }
        if m.alt && !m.command && k == Key::Delete {
            self.request = Some(Action::Reject(true));
        }
        if !m.alt
            && !m.shift
            && let Some(n) = [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ]
            .iter()
            .position(|&x| x == k)
        {
            self.request = Some(if n < 6 {
                Action::Stars(n as u8)
            } else {
                Action::Label(["Red", "Yellow", "Green", "Blue"][n - 6])
            });
        }
    }
    fn top(&mut self, ctx: &egui::Context, ui: &mut Ui, open: &mut bool) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(if self.focused { accent() } else { fg() }, "Content 2");
            if ui
                .add_enabled(!self.back.is_empty(), egui::Button::new("<"))
                .on_hover_text("Back")
                .clicked()
                && let Some(p) = self.back.pop()
            {
                self.forward.push(self.folder.clone());
                self.navigate(ctx, p, false);
            }
            if ui
                .add_enabled(!self.forward.is_empty(), egui::Button::new(">"))
                .on_hover_text("Forward")
                .clicked()
                && let Some(p) = self.forward.pop()
            {
                self.back.push(self.folder.clone());
                self.navigate(ctx, p, false);
            }
            if ui.button("Up").on_hover_text("Parent").clicked()
                && let Some(p) = self.folder.parent()
            {
                self.navigate(ctx, p.to_owned(), true);
            }
            if ui.button("Folder…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_directory(&self.folder)
                    .pick_folder()
            {
                self.navigate(ctx, p, true);
            }
            if ui.button("Refresh").clicked() {
                self.refresh = true;
            }
            if ui.button("×").clicked() {
                *open = false;
            }
        });
        let text = self.folder.display().to_string();
        ui.add(egui::Label::new(&text).truncate())
            .on_hover_text(text);
        if !self.children.is_empty() {
            let mut go = None;
            ui.menu_button(format!("{} subfolders", self.children.len()), |ui| {
                egui::ScrollArea::vertical().max_height(240.).show_rows(
                    ui,
                    22.,
                    self.children.len(),
                    |ui, range| {
                        for p in &self.children[range] {
                            if ui.button(name(p)).clicked() {
                                go = Some(p.clone());
                                ui.close_menu();
                            }
                        }
                    },
                );
            });
            if let Some(p) = go {
                self.navigate(ctx, p, true);
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [ui.available_width() - 62., 22.],
                    egui::TextEdit::singleline(&mut self.search).hint_text("Filter filenames"),
                )
                .changed()
            {
                self.filter();
            }
            if ui
                .button(if self.reverse { "Z-A" } else { "A-Z" })
                .clicked()
            {
                self.reverse = !self.reverse;
                self.filter();
            }
        });
        ui.add(egui::Slider::new(&mut self.edge, 80.0..=225.).text("Size"));
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} of {} selected",
                self.selected.chosen.len(),
                self.view.len()
            ));
            if self.scan.is_some() {
                ui.spinner();
            }
            if ui.button("All").clicked() {
                self.selected.all(self.view.len());
            }
            if ui.button("None").clicked() {
                self.selected = Default::default();
            }
        });
        if let Some(i) = self.selected.cursor {
            let p = &self.files[self.view[i]];
            ui.add(egui::Label::new(name(p)).truncate())
                .on_hover_text(p.display().to_string());
        } else {
            ui.add(egui::Label::new("Ctrl-click to toggle • Shift-click for a range").truncate());
        }
        ui.add_enabled_ui(self.selected.cursor.is_some(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("File Info…").clicked() {
                    self.request = Some(Action::Info);
                }
                if ui.button("Organize files…").clicked() {
                    self.request = Some(Action::Organize);
                }
                if ui.button("Export…").clicked() {
                    self.request = Some(Action::Export);
                }
                ui.menu_button("Rate / Label", |ui| self.actions(ui));
            });
        });
        if !self.notice.is_empty() {
            ui.add(egui::Label::new(&self.notice).truncate())
                .on_hover_text(&self.notice);
        }
    }
    fn actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for i in 0..=5 {
                if ui.button(format!("{i}★")).clicked() {
                    self.request = Some(Action::Stars(i));
                    ui.close_menu();
                }
            }
        });
        for l in ["Red", "Yellow", "Green", "Blue", "Purple", ""] {
            if ui
                .button(if l.is_empty() { "Clear label" } else { l })
                .clicked()
            {
                self.request = Some(Action::Label(l));
                ui.close_menu();
            }
        }
        for (label, reject) in [("Reject", true), ("Clear rejection", false)] {
            if ui.button(label).clicked() {
                self.request = Some(Action::Reject(reject));
                ui.close_menu();
            }
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut self.keywords).hint_text("Keywords, comma separated"),
        );
        if ui
            .add_enabled(
                !self.keywords.trim().is_empty(),
                egui::Button::new("Add keywords"),
            )
            .clicked()
        {
            self.request = Some(Action::Keywords(std::mem::take(&mut self.keywords)));
            ui.close_menu();
        }
    }
}
impl Extras {
    pub(crate) fn content_busy(&self) -> bool {
        self.second && self.pane.read.is_some()
    }
}
impl Browser {
    pub(crate) fn content_keys(&mut self, ctx: &egui::Context) -> bool {
        let pane = &mut self.extra.pane;
        if !self.extra.second || self.desk.hidden || self.fullscreen || !pane.focused {
            return false;
        }
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = event
                {
                    if matches!(key, Key::F1 | Key::Tab)
                        || modifiers.command
                            && matches!(key, Key::K | Key::T | Key::W | Key::N | Key::Z)
                    {
                        return true;
                    }
                    if pane.read.is_none()
                        && (!repeat
                            || matches!(
                                key,
                                Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
                            ))
                    {
                        pane.key(*key, *modifiers);
                    }
                    return false;
                }
                true
            })
        });
        true
    }
    pub(super) fn second_content(&mut self, ctx: &egui::Context) {
        let w = &mut self.extra.pane;
        if !self.extra.second {
            *w = Default::default();
            return;
        }
        let blocked = self.files.visible()
            || self.metadata.visible()
            || self.settings
            || self.ingest.visible()
            || self.relink.visible()
            || self.desk.rename.open
            || self.desk.export_dialog.visible()
            || self.merge.visible
            || self.places.visible
            || self.migration.visible;
        if w.folder.as_os_str().is_empty() {
            w.edge = 110.;
            w.navigate(ctx, self.nav.folder.clone(), true);
        }
        if w.refresh && !blocked {
            w.refresh = false;
            w.navigate(ctx, w.folder.clone(), false);
        }
        if let Some(rx) = &w.scan
            && let Ok(mut page) = rx.try_recv()
        {
            w.files.append(&mut page.files);
            w.children.append(&mut page.folders);
            if page.done {
                w.files.sort();
                w.children.sort();
                w.scan = None;
                w.notice = page.message.unwrap_or_default();
                w.filter();
            }
            ctx.request_repaint();
        }
        let panel = egui::SidePanel::right("second content")
            .default_width(345.)
            .resizable(true)
            .show(ctx, |ui| {
                if w.read.is_some() {
                    ui.spinner();
                    ui.label("Reading metadata…");
                    ui.disable();
                }
                w.top(ctx, ui, &mut self.extra.second);
                let cols = (ui.available_width() / (w.edge + 10.)).floor().max(1.) as usize;
                w.columns = cols;
                let mut scroll = egui::ScrollArea::vertical().id_salt("content2");
                if w.reveal {
                    let row = w.selected.cursor.unwrap_or(0) / cols;
                    scroll = scroll.vertical_scroll_offset(
                        (row as f32 * (w.edge + ui.spacing().item_spacing.y)
                            - ui.available_height() / 3.)
                            .max(0.),
                    );
                    w.reveal = false;
                }
                scroll.show_rows(ui, w.edge, w.view.len().div_ceil(cols), |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            for i in row * cols..((row + 1) * cols).min(w.view.len()) {
                                let p = &w.files[w.view[i]];
                                let (r, b) = ui.allocate_exact_size(
                                    egui::vec2(w.edge, w.edge),
                                    egui::Sense::click(),
                                );
                                let paint = ui.painter_at(r);
                                if w.selected.chosen.contains(&i) {
                                    paint.rect_filled(
                                        r,
                                        2.,
                                        crate::theme::panel().lerp_to_gamma(accent(), 0.21),
                                    );
                                    let width = if w.selected.cursor == Some(i) { 2. } else { 1. };
                                    paint.rect_stroke(
                                        r,
                                        2.,
                                        (width, accent()),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if b.hovered() {
                                    paint.rect_filled(r, 2., crate::theme::raised());
                                }
                                if let Some(Ok(t)) = self.nav.tiles.get(p) {
                                    let sz = t.size_vec2();
                                    let sz = sz
                                        * ((r.width() - 6.) / sz.x).min((r.height() - 22.) / sz.y);
                                    paint.image(
                                        t.id(),
                                        egui::Rect::from_center_size(
                                            r.center() - egui::vec2(0., 9.),
                                            sz,
                                        ),
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1., 1.),
                                        ),
                                        C::WHITE,
                                    );
                                } else if !self.pending && !self.nav.tiles.busy() {
                                    self.nav
                                        .tiles
                                        .request(ctx, p.clone(), self.store.disk.clone());
                                }
                                self.org.badge(p, &paint, r);
                                paint.text(
                                    r.center_bottom() - egui::vec2(0., 3.),
                                    egui::Align2::CENTER_BOTTOM,
                                    name(p),
                                    egui::FontId::proportional(11.),
                                    fg(),
                                );
                                if b.clicked() {
                                    w.selected.select(i, ui.input(|s| s.modifiers));
                                }
                                if b.double_clicked() {
                                    w.selected.select(i, Modifiers::NONE);
                                    w.request = Some(Action::Open);
                                }
                                if b.secondary_clicked() && !w.selected.chosen.contains(&i) {
                                    w.selected.select(i, Modifiers::NONE);
                                }
                                b.context_menu(|ui| {
                                    for (label, a) in [
                                        ("File Info…", Action::Info),
                                        ("Organize files…", Action::Organize),
                                        ("Export…", Action::Export),
                                    ] {
                                        if ui.button(label).clicked() {
                                            w.request = Some(a);
                                            ui.close_menu();
                                        }
                                    }
                                    ui.separator();
                                    w.actions(ui);
                                });
                            }
                        });
                    }
                });
            });
        if blocked {
            return;
        }
        if let Some(pos) = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        }) {
            w.focused = panel.response.rect.contains(pos);
        }
        if let Some(read) = w.read.take() {
            match read.rx.try_recv() {
                Ok(Ok(rows)) if read.revision == self.org.tag_revision && self.org.editable() => {
                    if matches!(read.action, Action::Info) {
                        self.metadata.open(
                            rows.into_iter().map(|r| (r.path, r.effective)).collect(),
                            self.org.read_xmp,
                        );
                    } else {
                        let n = rows.len();
                        for mut row in rows {
                            read.action.apply(&mut row.effective);
                            self.org.save_from_pane(&row.path, row.old, row.effective);
                        }
                        w.notice = if self.org.ready {
                            format!("Submitted catalog edits for {n} photos")
                        } else {
                            self.org.error.clone()
                        };
                    }
                }
                Ok(Ok(_)) => w.notice = "Catalog changed while reading. Try again.".into(),
                Ok(Err(e)) => w.notice = e,
                Err(mpsc::TryRecvError::Disconnected) => w.notice = "Metadata read stopped".into(),
                Err(mpsc::TryRecvError::Empty) => {
                    w.read = Some(read);
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            return;
        }
        let Some(action) = w.request.take() else {
            return;
        };
        let Some(i) = w.selected.cursor else { return };
        let active = w.files[w.view[i]].clone();
        match action {
            Action::Open => {
                w.focused = false;
                self.open(active);
            }
            Action::Organize => {
                self.files.open(w.paths(), w.folder.clone());
                w.refresh = true;
            }
            Action::Export => {
                if self.desk.export_dialog.retained() {
                    w.notice = "Finish or dismiss the current export queue first.".into();
                    return;
                }
                match develop::saved_recipe(&active) {
                    Ok(recipe) => {
                        let mut files = w.paths();
                        files.retain(|p| p != &active);
                        self.desk.export_job = Some((active, files, recipe));
                        self.desk.export_dialog.open_selection(
                            &self.desk.output_defaults,
                            w.selected.chosen.len() > 1,
                        );
                    }
                    Err(e) => w.notice = e,
                }
            }
            _ => {
                if !self.org.editable() || self.org.pending > 0 {
                    w.notice = "Waiting for catalog. Please retry after saving.".into();
                    return;
                }
                let files = w.paths();
                let xmp = self.org.read_xmp && matches!(action, Action::Info | Action::Keywords(_));
                let (tx, rx) = mpsc::channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(read_marks(files, xmp));
                    ctx.request_repaint();
                });
                w.read = Some(Read {
                    rx,
                    action,
                    revision: self.org.tag_revision,
                });
            }
        }
    }
}
impl Browser {
    pub(crate) fn pane_smoke(&mut self) -> bool {
        assert!(
            self.nav.last_selection.elapsed().as_secs() < 40,
            "Second content timeout"
        );
        self.extra.second = true;
        let w = &mut self.extra.pane;
        if w.scan.is_some() || w.view.is_empty() {
            return false;
        }
        assert!(w.view.len() >= 3, "Use a folder with at least three photos");
        if self.review_frames == 0 {
            let first = self.selected;
            w.focused = true;
            w.key(Key::Home, Modifiers::NONE);
            w.key(Key::ArrowRight, Modifiers::SHIFT);
            w.key(Key::ArrowRight, Modifiers::SHIFT);
            assert_eq!(self.selected, first);
        }
        assert_eq!(w.paths().len(), 3);
        self.review_frames += 1;
        if self.review_frames < 6 {
            return false;
        }
        bench::sample("second", 0.);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_range_selection_and_filter() {
        let mut p = Pane {
            files: ["a.nef", "b.jpg", "c.nef", "d.png"]
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            ..Default::default()
        };
        p.filter();
        p.selected.select(0, Modifiers::NONE);
        p.selected.select(2, Modifiers::SHIFT);
        p.selected.select(1, Modifiers::COMMAND);
        assert_eq!(p.paths(), [PathBuf::from("a.nef"), PathBuf::from("c.nef")]);
        p.search = "NEF".into();
        p.reverse = true;
        p.filter();
        assert!(p.paths().is_empty());
        p.key(Key::A, Modifiers::COMMAND);
        assert_eq!(p.paths(), [PathBuf::from("c.nef"), PathBuf::from("a.nef")]);
        p.key(Key::Escape, Modifiers::NONE);
        assert!(p.paths().is_empty());
    }
    #[test]
    fn quick_edits_only_override_requested_catalog_fields() {
        let mut m = Mark {
            stars: 4,
            reject: true,
            keywords: vec!["Summer".into()],
            ..Default::default()
        };
        Action::Label("Blue").apply(&mut m);
        Action::Keywords("summer, travel".into()).apply(&mut m);
        assert_eq!(m.mask, 12);
        assert_eq!(m.stars, 4);
        assert!(m.reject);
        assert_eq!(m.keywords, ["Summer", "travel"]);
        Action::Stars(0).apply(&mut m);
        Action::Reject(false).apply(&mut m);
        assert_eq!(m.mask, 15);
        assert!(!m.reject);
        assert_eq!(m.stars, 0);
    }
}
