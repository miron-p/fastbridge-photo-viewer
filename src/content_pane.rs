use super::*;
#[path = "content_pane/views.rs"]
mod views;
use catalog::Mark;
use egui::{Key, Modifiers, Ui};
use std::collections::{BTreeSet, HashMap};
use views::Mode;
#[derive(Clone)]
enum Action {
    Info,
    Organize,
    CopyFromMain,
    CopyToMain,
    Dropped(Vec<PathBuf>),
    Export,
    Open,
    Stars(u8),
    Label(&'static str),
    Reject(bool),
    Flag(u8),
    Keywords(String),
}
impl Action {
    fn apply(&self, m: &mut Mark) {
        match self {
            Self::Stars(s) => {
                m.set_stars(*s);
            }
            Self::Label(l) => {
                m.label = (*l).into();
                m.mask |= 4;
            }
            Self::Reject(r) => {
                m.set_reject(*r);
            }
            Self::Flag(flag) => {
                m.set_flag(*flag);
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
        .prepare("SELECT stars,reject,label,keywords,collections,mask,pick FROM marks WHERE path=?")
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
                        pick: r.get(6)?,
                        external_flag_conflict: false,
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
            } else {
                effective.inherit(&Mark::default());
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
    views: views::Views,
    pairs: Pairs,
    film_preview: Option<Box<Peek>>,
    preview: Option<Box<Peek>>,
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
// Only indices into the current sorted scan survive. No duplicate paths or pixels.
#[derive(Default)]
struct Pairs {
    enabled: bool,
    mates: HashMap<usize, (usize, usize)>,
    expanded: std::collections::HashSet<usize>,
}
impl Pairs {
    fn rebuild(&mut self, files: &[PathBuf], enabled: bool) {
        *self = Self {
            enabled,
            ..Default::default()
        };
        if !enabled || !files.iter().any(|p| desk::jpeg(p)) {
            return;
        }
        let matches = desk::paired_files(files.iter(), &Default::default());
        self.mates.reserve(matches.len() * 2);
        for (raw, jpeg) in matches {
            if let (Ok(r), Ok(j)) = (files.binary_search(&raw), files.binary_search(&jpeg)) {
                self.mates.insert(r, (r, j));
                self.mates.insert(j, (r, j));
            }
        }
    }
    fn pair(&self, id: usize) -> Option<(usize, usize)> {
        self.mates.get(&id).copied()
    }
    fn cover(&self, id: usize) -> Option<usize> {
        let (raw, jpeg) = self.pair(id)?;
        (id == raw && !self.expanded.contains(&raw)).then_some(jpeg)
    }
}

/// One shared-cache read at a time even during rapid arrow-key traversal.
#[derive(Default)]
struct Peek {
    path: Option<PathBuf>,
    pending: Option<(speed::Cancel, mpsc::Receiver<Result<Photo, String>>)>,
    shown: Option<Result<Photo, String>>,
    texture: colour::ViewportTexture,
    stale: bool,
    requested_edge: u32,
    upgrade_failed: bool,
}
impl Drop for Peek {
    fn drop(&mut self) {
        if let Some((token, _)) = &self.pending {
            speed::stop(token)
        }
    }
}
impl Peek {
    fn show(
        &mut self,
        ui: &mut Ui,
        path: &Path,
        pair: Option<&Path>,
        store: &speed::Store,
        excluded: bool,
    ) {
        if self.path.as_deref() != Some(path) {
            self.path = Some(path.to_owned());
            self.shown = None;
            self.requested_edge = 0;
            self.upgrade_failed = false;
            self.texture = Default::default();
            if let Some((cancel, _)) = &self.pending {
                speed::stop(cancel);
                self.stale = true;
            }
        }
        if let Some((_, rx)) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    self.pending = None;
                    if !self.stale {
                        let result = result.unwrap_or_else(|_| Err("Preview interrupted".into()));
                        if result.is_err() && self.shown.is_some() {
                            self.upgrade_failed = true;
                        } else {
                            self.shown = Some(result);
                        }
                    }
                    self.stale = false;
                }
            }
        }
        // A resize or DPI change can make the current preview visibly soft.
        // Keep it on screen during the read and never alternate sizes while
        // dragging the window or toggling the filmstrip.
        let pixels = ui.available_size() * ui.ctx().pixels_per_point();
        let upgrade = self.requested_edge == 1024
            && matches!(&self.shown, Some(Ok(photo))
            if photo.img.width().max(photo.img.height()) == 1024
                && pixels.x > photo.img.width() as f32 * 1.075
                && pixels.y > photo.img.height() as f32 * 1.075);
        if self.pending.is_none() && (self.shown.is_none() || upgrade) {
            let mut reader = store.clone();
            // The main grid may be expanded or browsing a different folder.
            if reader.pairs.get(path).map(PathBuf::as_path) != pair {
                reader.pairs = match pair {
                    Some(jpeg) => std::sync::Arc::new([(path.to_owned(), jpeg.to_owned())].into()),
                    None => Default::default(),
                };
            }
            reader.edge = if upgrade || pixels.x > 1100. {
                2560
            } else {
                1024
            };
            self.requested_edge = reader.edge;
            reader.enabled &= !excluded;
            let path = path.to_owned();
            let token: speed::Cancel = Default::default();
            let (tx, rx) = mpsc::channel();
            self.pending = Some((token.clone(), rx));
            let ctx = ui.ctx().clone();
            let viewport = ctx.viewport_id();
            std::thread::spawn(move || {
                let _ = tx.send(reader.read(&path, false, false, &token));
                ctx.request_repaint_of(viewport);
                if viewport != egui::ViewportId::ROOT {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
        }
        match &self.shown {
            None => {
                ui.spinner();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(Err(e)) => {
                ui.label(e);
                if ui.button("Retry preview").clicked() {
                    self.shown = None;
                    ui.ctx().request_repaint();
                }
            }
            Some(Ok(photo)) => {
                let texture = self.texture.get(ui.ctx(), &photo.img, 0, 0.);
                let rect = ui.available_rect_before_wrap();
                let size = texture.size_vec2();
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                ui.painter().image(
                    texture.id(),
                    egui::Rect::from_center_size(rect.center(), size * scale),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    C::WHITE,
                );
                if self.upgrade_failed && ui.button("Retry higher resolution").clicked() {
                    self.upgrade_failed = false;
                    self.requested_edge = 1024;
                    ui.ctx().request_repaint();
                }
            }
        }
    }
}
impl Pane {
    fn navigate(&mut self, ctx: &egui::Context, dir: PathBuf, remember: bool) {
        if remember && self.folder != dir && !self.folder.as_os_str().is_empty() {
            self.back.push(self.folder.clone());
            self.forward.clear();
        }
        self.folder = dir;
        self.preview = None;
        self.film_preview = None;
        self.pairs = Default::default();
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
    fn rebuild_rows(&mut self) {
        self.preview = None;
        self.film_preview = None;
        let q = self.search.to_lowercase();
        let matches = |i: usize| q.is_empty() || name(&self.files[i]).to_lowercase().contains(&q);
        self.view.clear();
        // Keep the RAW first within an expanded pair, even in reverse order.
        // A filename search for only the JPEG still reaches that member.
        for n in 0..self.files.len() {
            let i = if self.reverse {
                self.files.len() - 1 - n
            } else {
                n
            };
            if !matches(i) {
                continue;
            }
            if let Some((raw, jpeg)) = self.pairs.pair(i) {
                if i == jpeg && matches(raw) {
                    continue;
                }
                if i == raw && self.pairs.expanded.contains(&raw) && matches(jpeg) {
                    self.view.extend([raw, jpeg]);
                    continue;
                }
            }
            self.view.push(i);
        }
        self.reveal = true;
        self.request = None;
    }
    fn filter(&mut self) {
        self.rebuild_rows();
        self.selected = Default::default();
    }
    fn reorder(&mut self) {
        let query = self.search.to_lowercase();
        let identity = |row: &usize| {
            let &id = self.view.get(*row)?;
            Some(match self.pairs.pair(id) {
                Some((raw, _))
                    if !self.pairs.expanded.contains(&raw)
                        && (self.search.is_empty()
                            || name(&self.files[raw]).to_lowercase().contains(&query)) =>
                {
                    raw
                }
                _ => id,
            })
        };
        let chosen: std::collections::HashSet<_> =
            self.selected.chosen.iter().filter_map(identity).collect();
        let cursor = self.selected.cursor.as_ref().and_then(identity);
        let anchor = self.selected.anchor.as_ref().and_then(identity);
        self.rebuild_rows();
        self.selected = Default::default();
        for (row, &id) in self.view.iter().enumerate() {
            if chosen.contains(&id) {
                self.selected.chosen.insert(row);
            }
            if Some(id) == cursor {
                self.selected.cursor = Some(row);
            }
            if Some(id) == anchor {
                self.selected.anchor = Some(row);
            }
        }
    }
    fn set_expanded(&mut self, id: usize, open: bool) {
        let Some((raw, _)) = self.pairs.pair(id) else {
            return;
        };
        let changed = if open {
            self.pairs.expanded.insert(raw)
        } else {
            self.pairs.expanded.remove(&raw)
        };
        if changed {
            self.reorder();
        }
    }
    fn copy_paths(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for &row in &self.selected.chosen {
            let id = self.view[row];
            files.push(self.files[id].clone());
            if let Some(jpeg) = self.pairs.cover(id) {
                files.push(self.files[jpeg].clone());
            }
        }
        files
    }
    fn paths(&self) -> Vec<PathBuf> {
        self.selected
            .chosen
            .iter()
            .map(|&i| self.files[self.view[i]].clone())
            .collect()
    }
    // Filmstrip and Space show the same selection. Move the entire reader,
    // including the display texture or in-flight read, between the two layouts.
    fn toggle_preview(&mut self) {
        if let Some(peek) = self.preview.take() {
            if self.views.mode() == Mode::Filmstrip {
                self.film_preview = Some(peek);
            }
        } else {
            self.preview = Some(self.film_preview.take().unwrap_or_default());
        }
    }

    fn key(&mut self, k: Key, m: Modifiers) {
        let n = self.view.len();
        let cur = self.selected.cursor.unwrap_or(0);
        if m.command {
            match k {
                Key::A if m.shift => self.selected = Default::default(),
                Key::A => self.selected.all(n),
                Key::I if m.alt && m.shift => self.request = Some(Action::Info),
                Key::ArrowLeft | Key::ArrowRight if self.selected.cursor.is_some() => {
                    self.set_expanded(self.view[cur], k == Key::ArrowRight);
                }
                Key::S => self.request = Some(Action::Export),
                _ => {}
            }
        }
        if !m.command && !m.alt {
            match k {
                Key::Escape => {
                    if self.preview.is_some() {
                        self.toggle_preview();
                        return;
                    }
                    self.selected = Default::default();
                    self.focused = false;
                }
                Key::Space if self.selected.cursor.is_some() => {
                    self.toggle_preview();
                }
                Key::Enter => self.request = Some(Action::Open),
                Key::P if !m.shift => self.request = Some(Action::Flag(1)),
                Key::X if !m.shift => self.request = Some(Action::Flag(2)),
                Key::U if !m.shift => self.request = Some(Action::Flag(0)),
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
        if m.is_none()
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
        let previous = (self.reverse, self.edge, self.views.mode());
        self.views.bar(ui, &mut self.edge, &mut self.reverse);
        if self.views.mode() == Mode::Filmstrip
            && previous.2 != Mode::Filmstrip
            && self.selected.cursor.is_none()
            && !self.view.is_empty()
        {
            self.selected.select(0, Modifiers::NONE);
        }
        if self.reverse != previous.0 {
            self.reorder();
        }
        if self.edge != previous.1 || self.views.mode() != previous.2 {
            self.preview = None;
            self.film_preview = None;
            self.reveal = true;
        }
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
                self.reorder();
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
    pub(crate) fn release_content_preview(&mut self) {
        self.pane.preview = None;
        self.pane.film_preview = None;
    }
    pub(crate) fn content_busy(&self) -> bool {
        self.second && self.pane.read.is_some()
    }
}
impl Browser {
    pub(crate) fn content_keys(&mut self, ctx: &egui::Context) -> bool {
        let pane = &mut self.extra.pane;
        if self.extra.browse_detached
            || !self.extra.second
            || self.desk.hidden
            || self.fullscreen
            || !pane.focused
        {
            return false;
        }
        Self::pane_keys(ctx, pane);
        true
    }
    fn pane_keys(ctx: &egui::Context, pane: &mut Pane) {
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
    }
    pub(super) fn second_content(&mut self, ctx: &egui::Context) {
        if !self.extra.browse_detached {
            self.content_body(ctx, false);
        }
    }
    pub(super) fn content_body(&mut self, ctx: &egui::Context, detached: bool) {
        if detached && ctx.input(|i| i.focused) && !ctx.wants_keyboard_input() {
            self.apply_browse_bindings(ctx);
        }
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
            || self.migration.visible
            || self.gallery.is_some()
            || self.paste_plan.is_some()
            || self.editor.is_some()
            || !self.studio.browse_active()
            || self.fullscreen;
        if detached {
            w.focused = ctx.input(|i| i.focused);
            if w.focused && !ctx.wants_keyboard_input() {
                Self::pane_keys(ctx, w);
            }
        }
        if w.folder.as_os_str().is_empty() {
            w.edge = 110.;
            w.navigate(ctx, self.nav.folder.clone(), true);
        }
        if w.refresh && !blocked {
            w.refresh = false;
            self.nav.tiles.invalidate_folder(&w.folder);
            w.navigate(ctx, w.folder.clone(), false);
        }
        for _ in 0..library::SCAN_PAGES_PER_FRAME {
            let Some(rx) = &w.scan else { break };
            let mut page = match rx.try_recv() {
                Ok(page) => page,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    w.scan = None;
                    w.notice = "Folder scan interrupted. Refresh to try again.".into();
                    break;
                }
            };
            w.files.append(&mut page.files);
            w.children.append(&mut page.folders);
            if page.done {
                w.files.sort();
                w.children.sort();
                w.scan = None;
                w.notice = page.message.unwrap_or_default();
                w.pairs.rebuild(&w.files, self.desk.pairs_enabled());
                w.filter();
                if w.views.mode() == Mode::Filmstrip && !w.view.is_empty() {
                    w.selected.select(0, Modifiers::NONE);
                }
            }
            ctx.request_repaint();
        }
        if w.scan.is_none() && w.pairs.enabled != self.desk.pairs_enabled() {
            w.pairs.rebuild(&w.files, self.desk.pairs_enabled());
            w.reorder();
        }
        let render = |ui: &mut Ui| {
            if w.read.is_some() {
                ui.spinner();
                ui.label("Reading metadata…");
                ui.disable();
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if detached {
                        "Dock in Browse"
                    } else {
                        "Open in window"
                    })
                    .clicked()
                {
                    self.extra.browse_detached = !detached;
                    w.focused = false;
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                let same = w.folder == self.nav.folder;
                let count = self
                    .desk
                    .multi
                    .len()
                    .max(usize::from(!self.paths.is_empty()));
                if ui
                    .add_enabled(
                        !blocked && !same && count > 0,
                        egui::Button::new(format!("Copy {count} here…")),
                    )
                    .on_hover_text(format!(
                        "Review copies from {}. Collapsed RAW + JPEG pairs include both files.",
                        self.nav.folder.display()
                    ))
                    .clicked()
                {
                    w.request = Some(Action::CopyFromMain);
                }
                let selected = w.selected.chosen.len();
                if ui
                    .add_enabled(
                        !blocked
                            && !same
                            && selected > 0
                            && !self.nav.folder.as_os_str().is_empty(),
                        egui::Button::new(format!("Copy {selected} to Browse…")),
                    )
                    .on_hover_text(format!(
                        "Review copies to {}. Collapsed RAW + JPEG pairs include both files.",
                        self.nav.folder.display()
                    ))
                    .clicked()
                {
                    w.request = Some(Action::CopyToMain);
                }
            });
            if detached && blocked {
                ui.weak("Return to Browse in the main window for file actions.");
            }
            if detached
                && !blocked
                && let Some(drop) = ctx.input(|i| {
                    (!i.raw.dropped_files.is_empty()).then(|| {
                        i.raw
                            .dropped_files
                            .iter()
                            .filter_map(|f| f.path.clone())
                            .collect::<Vec<_>>()
                    })
                })
            {
                if drop.len() == 1 && drop[0].is_dir() {
                    w.navigate(ctx, drop[0].clone(), true)
                } else if !drop.is_empty() && drop.iter().all(|p| decode::supported(p)) {
                    w.request = Some(Action::Dropped(drop))
                } else {
                    w.notice = "Drop a folder to browse or photos to review copying.".into()
                }
            }
            let max_header = (ui.available_height() * 0.48).max(64.);
            egui::ScrollArea::vertical()
                .id_salt("content2-header")
                .max_height(max_header)
                .show(ui, |ui| {
                    w.top(ctx, ui, &mut self.extra.second);
                });
            if !self.extra.second {
                return;
            }
            let mode = w.views.mode();
            let film = mode == Mode::Filmstrip;
            if !film {
                w.film_preview = None;
            }

            if let Some(i) = w.selected.cursor {
                if ui
                    .button(if w.preview.is_some() {
                        "Back to view · Space"
                    } else {
                        "Preview · Space"
                    })
                    .clicked()
                {
                    w.toggle_preview();
                }
                let id = w.view[i];
                let path = &w.files[id];
                let pair = w.pairs.cover(id).map(|j| w.files[j].as_path());
                let excluded = self
                    .desk
                    .maintenance
                    .excluded
                    .iter()
                    .any(|dir| path.starts_with(dir));
                if let Some(peek) = w.preview.as_mut() {
                    w.film_preview = None;
                    w.columns = 1;
                    peek.show(ui, path, pair, &self.store, excluded);
                    return;
                }
                if film {
                    let space = ui.available_size();
                    let strip = w.edge.min(space.y * 0.42).max(48.);
                    let height = (space.y - strip - 26.).max(1.);
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(space.x, height), egui::Sense::hover());
                    let mut canvas = ui.new_child(egui::UiBuilder::new().max_rect(r));
                    canvas.set_clip_rect(ui.clip_rect().intersect(r));
                    w.film_preview.get_or_insert_with(Box::default).show(
                        &mut canvas,
                        path,
                        pair,
                        &self.store,
                        excluded,
                    );
                }
            } else {
                w.preview = None;
                w.film_preview = None;
            }
            let details = mode == Mode::Details;
            let edge = if film {
                w.edge.min((ui.available_height() - 18.).max(42.))
            } else {
                w.edge
            };
            let size = if details {
                egui::vec2(ui.available_width().max(1.), (edge * 0.65).clamp(62., 118.))
            } else {
                egui::Vec2::splat(edge)
            };
            let step = size + ui.spacing().item_spacing;
            let cols = if details || film {
                1
            } else {
                (ui.available_width() / step.x).floor().max(1.) as usize
            };
            w.columns = cols;
            let n = w.view.len();
            let mut scroll = if film {
                egui::ScrollArea::horizontal()
            } else {
                egui::ScrollArea::vertical()
            };
            scroll = scroll
                .id_salt(("content2", mode as u8))
                .auto_shrink([false, false]);
            if w.reveal {
                let row = w.selected.cursor.unwrap_or(0) / cols;
                scroll = if film {
                    scroll.horizontal_scroll_offset(
                        (row as f32 * step.x - ui.available_width() / 3.).max(0.),
                    )
                } else {
                    scroll.vertical_scroll_offset(
                        (row as f32 * step.y - ui.available_height() / 3.).max(0.),
                    )
                };
                w.reveal = false;
            }
            let mut toggle = None;
            let mut draw = |ui: &mut Ui, i: usize| {
                let id = w.view[i];
                let path = &w.files[id];
                let pair = w.pairs.cover(id).map(|j| w.files[j].as_path());
                let face = match w.pairs.pair(id) {
                    Some((raw, _)) if w.pairs.expanded.contains(&raw) => {
                        browser_ui::StackFace::pair(Some(usize::from(id != raw)))
                    }
                    _ if pair.is_some() => browser_ui::StackFace::pair(None),
                    _ => Default::default(),
                };
                let (r, b) = ui.allocate_exact_size(size, egui::Sense::click());
                let paint = ui.painter_at(r);
                if w.selected.chosen.contains(&i) {
                    paint.rect_filled(r, 2., crate::theme::panel().lerp_to_gamma(accent(), 0.21));
                    paint.rect_stroke(
                        r,
                        2.,
                        (if w.selected.cursor == Some(i) { 2. } else { 1. }, accent()),
                        egui::StrokeKind::Inside,
                    );
                } else if b.hovered() {
                    paint.rect_filled(r, 2., crate::theme::raised());
                }
                let mut photo = r.shrink(3.);
                if details {
                    photo.max.x = photo.right().min(photo.left() + size.y * 1.35);
                } else if w.views.names() {
                    photo.max.y -= 16.;
                }
                let can_load = (detached || !self.pending) && !self.nav.tiles.busy();
                match self.nav.tiles.get_for(path, pair) {
                    Some(Ok(t)) => {
                        let frame = face.frame(&paint, photo, Some(t.size_vec2()));
                        paint.image(
                            t.id(),
                            frame,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            C::WHITE,
                        );
                    }
                    Some(Err(_)) => {
                        paint.text(
                            photo.center(),
                            egui::Align2::CENTER_CENTER,
                            "!",
                            egui::FontId::proportional(17.),
                            fg(),
                        );
                    }
                    None if can_load => {
                        let cache = if self.store.enabled
                            && !self
                                .desk
                                .maintenance
                                .excluded
                                .iter()
                                .any(|dir| path.starts_with(dir))
                        {
                            self.store.disk.clone()
                        } else {
                            None
                        };
                        self.nav.tiles.request_for(
                            ctx,
                            path.clone(),
                            cache,
                            pair.map(Path::to_owned),
                        );
                    }
                    _ => {}
                }
                if w.views.badges() {
                    self.org.badge(path, &paint, photo);
                }
                if details {
                    let x = photo.right() + 10.;
                    let area = egui::Rect::from_min_max(egui::pos2(x, r.top()), r.max);
                    let text = paint.with_clip_rect(area);
                    let ext = decode::extension(path).to_ascii_uppercase();
                    let kind = if pair.is_some() {
                        format!("{ext} + JPEG")
                    } else {
                        ext
                    };
                    let state = if self.store.edits.contains(path) {
                        "    Edited"
                    } else {
                        ""
                    };
                    let y = r.center().y;
                    if w.views.names() {
                        text.text(
                            egui::pos2(x, y - 11.),
                            egui::Align2::LEFT_CENTER,
                            name(path),
                            egui::FontId::proportional(13.),
                            fg(),
                        );
                    }
                    text.text(
                        egui::pos2(x, y + 9.),
                        egui::Align2::LEFT_CENTER,
                        format!("{kind}{state}"),
                        egui::FontId::proportional(11.),
                        crate::theme::muted(),
                    );
                } else if w.views.names() {
                    paint.text(
                        r.center_bottom() - egui::vec2(0., 2.),
                        egui::Align2::CENTER_BOTTOM,
                        name(path),
                        egui::FontId::proportional(11.),
                        fg(),
                    );
                }
                if face.badge(&paint, photo, &b) {
                    toggle = Some((id, pair.is_some()));
                } else if b.clicked() {
                    w.selected.select(i, ui.input(|s| s.modifiers));
                }
                if b.double_clicked() && toggle.is_none() {
                    w.selected.select(i, Modifiers::NONE);
                    if detached {
                        w.preview = w.film_preview.take().or_else(|| Some(Box::default()))
                    } else {
                        w.request = Some(Action::Open);
                    }
                }
                if b.secondary_clicked() && !w.selected.chosen.contains(&i) {
                    w.selected.select(i, Modifiers::NONE);
                }
                let paired = pair.is_some();
                b.on_hover_ui_at_pointer(|ui| {
                    ui.label(path.display().to_string());
                })
                .context_menu(|ui| {
                    if let Some((raw, _)) = w.pairs.pair(id) {
                        let open = w.pairs.expanded.contains(&raw);
                        if (open || paired)
                            && ui
                                .button(if open {
                                    "Collapse RAW + JPEG"
                                } else {
                                    "Expand RAW + JPEG"
                                })
                                .clicked()
                        {
                            toggle = Some((id, !open));
                            ui.close_menu();
                        }
                    }
                    for (label, a) in [
                        ("Open in main Browse", Action::Open),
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
            };
            if film {
                scroll.show_viewport(ui, |ui, viewport| {
                    ui.set_min_width((step.x * n as f32 - ui.spacing().item_spacing.x).max(0.));
                    let start = (viewport.left() / step.x).floor().max(0.) as usize;
                    let end = ((viewport.right() / step.x).ceil() as usize).min(n);
                    ui.horizontal(|ui| {
                        ui.add_space(step.x * start as f32);
                        for i in start..end {
                            draw(ui, i);
                        }
                    });
                });
            } else {
                scroll.show_rows(ui, size.y, n.div_ceil(cols), |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            for i in row * cols..((row + 1) * cols).min(n) {
                                draw(ui, i);
                            }
                        });
                    }
                });
            }
            if let Some((id, open)) = toggle {
                w.set_expanded(id, open);
                ctx.request_repaint();
            }
        };
        let panel = if detached {
            egui::CentralPanel::default().show(ctx, render)
        } else {
            let available = ctx.available_rect().width();
            let max = (available - 350.).max(available * 0.45).max(1.);
            egui::SidePanel::right("second content")
                .width_range(275_f32.min(max)..=max)
                .default_width(345_f32.min(max))
                .resizable(true)
                .show(ctx, render)
        };
        if blocked {
            if w.request.take().is_some() {
                w.notice = "Finish the current operation and return to Browse first.".into();
            }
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
                        if self.nav.scan.is_some() || !self.org.marks_ready_for_sidecars() {
                            self.desk.message = self.org.sidecar_readiness_message().into();
                            return;
                        }
                        self.metadata.open(
                            rows.into_iter().map(|r| (r.path, r.effective)).collect(),
                            self.org.read_xmp,
                            self.desk.adobe_xmp_naming,
                            self.desk.xmp_develop,
                        );
                    } else {
                        let n = rows.len();
                        let label_target = if let Action::Label(label) = &read.action {
                            ["Red", "Yellow", "Green", "Blue", "Purple"].iter().position(|name| name == label).map(|i| self.org.names[i].clone())
                        } else { None };
                        let clear_label = label_target.as_ref().is_some_and(|target| rows.iter().all(|row| row.effective.label.eq_ignore_ascii_case(target)));
                        let mut edits = Vec::new();
                        for mut row in rows {
                            if let Action::Label(_) = &read.action {
                                if let Some(target) = &label_target {
                                    row.effective.label = if clear_label { String::new() } else { target.clone() };
                                    row.effective.mask |= 4;
                                } else {
                                    read.action.apply(&mut row.effective);
                                }
                            } else {
                                read.action.apply(&mut row.effective);
                            }
                            edits.push((row.path, row.old, row.effective));
                        }
                        self.org.save_from_pane_batch(edits);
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
        if detached {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        if matches!(
            action,
            Action::CopyFromMain | Action::CopyToMain | Action::Dropped(_)
        ) {
            let destination = if matches!(action, Action::CopyToMain) {
                self.nav.folder.clone()
            } else {
                w.folder.clone()
            };
            w.refresh = true;
            let files = match action {
                Action::CopyFromMain => {
                    let mut files = self.selection();
                    if !self.store.pairs.is_empty() {
                        let companions: Vec<_> = files
                            .iter()
                            .filter_map(|path| self.store.pairs.get(path).cloned())
                            .collect();
                        files.extend(companions);
                    }
                    files
                }
                Action::Dropped(files) => files,
                _ => w.copy_paths(),
            };
            if let Some(root) = files.first().and_then(|f| f.parent()).map(Path::to_owned) {
                self.files.open_copy(files, root, destination);
            }
            return;
        }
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
    // tools/pane_pairs.py provides copies of the public Nikon fixture and
    // a separate profile. No actions in this check write to a photograph.
    pub(crate) fn pair_window_smoke(&mut self, ctx: &egui::Context) -> bool {
        assert!(std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some());
        assert!(
            self.nav.last_selection.elapsed().as_secs() < 80,
            "Secondary preview timeout at step {}",
            self.review_frames
        );
        self.extra.second = true;
        self.extra.browse_detached = true;
        ctx.request_repaint_of(egui::ViewportId::from_hash_of("fastbridge-browse-2"));
        let w = &mut self.extra.pane;
        if w.scan.is_some() || w.files.is_empty() {
            return false;
        }
        assert_eq!(self.paths.len(), 5);
        assert_eq!(self.store.pairs.len(), 3);
        assert_eq!(w.views.mode(), Mode::Filmstrip);
        assert_eq!(w.view.len(), if self.review_frames == 1 { 6 } else { 5 });
        let peek = if self.review_frames > 4 && self.review_frames % 2 == 1 {
            w.preview.as_ref()
        } else {
            w.film_preview.as_ref()
        };
        let Some(peek) = peek else {
            return false;
        };
        let path = &w.files[w.view[w.selected.cursor.unwrap()]];
        if peek.path.as_ref() != Some(path) {
            return false;
        }
        let Some(shown) = peek.shown.as_ref() else {
            return false;
        };
        let image = shown.as_ref().unwrap();
        assert!(self.store.pairs.contains_key(path));
        let cover = image.dims.starts_with("JPEG preview");
        let edited = image.detail.starts_with("ADJUSTED");
        match self.review_frames {
            0 => {
                assert_eq!(name(path), "a.NEF");
                assert!(cover && !edited);
                assert_eq!(image.img.dimensions(), (64, 24));
                assert_eq!(w.copy_paths().len(), 2);
                w.key(Key::ArrowRight, Modifiers::COMMAND);
            }
            1 => {
                assert_eq!(name(path), "a.NEF");
                assert!(!cover && !edited && image.img.width() > 64);
                w.key(Key::ArrowLeft, Modifiers::COMMAND);
            }
            2 => {
                assert_eq!(name(path), "a.NEF");
                assert!(cover);
                w.key(Key::ArrowRight, Modifiers::NONE);
            }
            3 => {
                assert_eq!(name(path), "b.NEF");
                assert!(edited && !cover);
                w.key(Key::ArrowRight, Modifiers::NONE);
            }
            _ => {
                assert_eq!(name(path), "c.NEF");
                assert!(!cover && !edited && image.img.width() > 64);
                if self.review_frames < 24 {
                    let pixels = image.img.clone();
                    let key = if self.review_frames % 4 == 3 {
                        Key::Escape
                    } else {
                        Key::Space
                    };
                    w.key(key, Modifiers::NONE);
                    let moved = w.preview.as_ref().or(w.film_preview.as_ref()).unwrap();
                    let shown = moved.shown.as_ref().unwrap().as_ref().unwrap();
                    assert!(Arc::ptr_eq(&pixels, &shown.img) && moved.pending.is_none());
                    self.review_frames += 1;
                    return false;
                }
                bench::sample("second-pairs", 0.);
                println!("BROWSE2_OK jpeg raw jpeg adjusted fallback reuse=20");
                self.extra.browse_detached = false;
                self.extra.second = false;
                self.extra.pane = Default::default();
                return true;
            }
        }
        self.review_frames += 1;
        false
    }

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
    fn second_preview_upgrades_in_place_on_dpi_change() {
        let dir = std::env::temp_dir().join(format!("pane-dpi-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let photo = dir.join("wide.png");
        let ctx = egui::Context::default();
        let store = speed::Store::new();
        let draw = |peek: &mut Peek, scale: f32, events| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 610.),
                )),
                events,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    peek.show(ui, &photo, None, &store, true);
                });
            })
        };
        let settle = |peek: &mut Peek, scale| {
            let start = Instant::now();
            loop {
                let frame = draw(peek, scale, vec![]);
                if peek.pending.is_none() {
                    break frame;
                }
                assert!(start.elapsed().as_secs() < 10);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut peek = Peek::default();
        let make = || image::RgbImage::new(1600, 900).save(&photo).unwrap();
        make();
        settle(&mut peek, 1.);
        let pixels = |p: &Peek| p.shown.as_ref().unwrap().as_ref().unwrap().img.clone();
        let small = pixels(&peek);
        assert_eq!(small.width(), 1024);
        std::fs::remove_file(&photo).unwrap();
        draw(&mut peek, 1.5, vec![]);
        assert!(peek.pending.is_some() && Arc::ptr_eq(&small, &pixels(&peek)));
        let frame = settle(&mut peek, 1.5);
        assert!(peek.upgrade_failed && Arc::ptr_eq(&small, &pixels(&peek)));
        let pos = frame
            .shapes
            .iter()
            .find_map(|s| {
                let egui::Shape::Text(t) = &s.shape else {
                    return None;
                };
                (t.galley.text() == "Retry higher resolution")
                    .then(|| egui::Rect::from_min_size(t.pos, t.galley.size()).center())
            })
            .unwrap();
        make();
        for pressed in [true, false] {
            draw(
                &mut peek,
                1.5,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        settle(&mut peek, 1.5);
        let large = pixels(&peek);
        assert_eq!(large.width(), 1600);
        for scale in [1., 1.25, 1.5, 1.] {
            draw(&mut peek, scale, vec![]);
            assert!(peek.pending.is_none() && Arc::ptr_eq(&large, &pixels(&peek)));
        }
        std::fs::remove_file(&photo).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn preview_esc_preserves_selection_and_does_not_open_parent() {
        let mut pane = Pane {
            files: vec!["a.nef".into(), "b.nef".into()],
            ..Default::default()
        };
        pane.filter();
        pane.key(Key::Home, Modifiers::NONE);
        pane.key(Key::Space, Modifiers::NONE);
        assert!(pane.preview.is_some());
        pane.key(Key::ArrowRight, Modifiers::NONE);
        pane.key(Key::Escape, Modifiers::NONE);
        assert!(pane.preview.is_none() && pane.request.is_none());
        assert!(pane.film_preview.is_none());
        assert_eq!(pane.paths(), vec![PathBuf::from("b.nef")]);
    }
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
    fn independent_pairs_keep_raw_identity_and_explicit_copy_members() {
        let mut pane = Pane {
            files: ["a.JPG", "a.NEF", "b.png", "c.jpg", "c.nef"]
                .map(PathBuf::from)
                .to_vec(),
            ..Default::default()
        };
        pane.pairs.rebuild(&pane.files, true);
        pane.filter();
        assert_eq!(pane.view, [1, 2, 4]);
        pane.key(Key::Home, Modifiers::NONE);
        assert_eq!(pane.paths(), [PathBuf::from("a.NEF")]);
        assert_eq!(
            pane.copy_paths(),
            [PathBuf::from("a.NEF"), PathBuf::from("a.JPG")]
        );
        pane.key(Key::ArrowRight, Modifiers::COMMAND);
        assert_eq!(pane.view, [1, 0, 2, 4]);
        assert!(pane.pairs.cover(1).is_none());
        pane.key(Key::ArrowRight, Modifiers::NONE);
        pane.reverse = true;
        pane.reorder();
        assert_eq!(pane.view, [4, 2, 1, 0]);
        assert_eq!(pane.copy_paths(), [PathBuf::from("a.JPG")]);
        pane.key(Key::ArrowLeft, Modifiers::COMMAND);
        assert_eq!(pane.paths(), [PathBuf::from("a.NEF")]);
        assert_eq!(pane.pairs.cover(1), Some(0));
        pane.search = ".jpg".into();
        pane.filter();
        assert_eq!(pane.view, [3, 0]);
        pane.search.clear();
        pane.pairs.rebuild(&pane.files, false);
        pane.filter();
        assert_eq!(pane.view.len(), 5);
        pane.files[0] = "a-other.JPG".into();
        pane.files.sort();
        pane.pairs.rebuild(&pane.files, true);
        pane.filter();
        assert_eq!(pane.view.len(), 4);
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
