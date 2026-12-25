use super::*;
use egui::{Align2, FontId, Key, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use library::{Page, Thumbs};
mod quick;
mod views;
#[derive(Default)]
struct Paint {
    words: String,
    remove: bool,
    touched: Vec<PathBuf>,
}
fn reveal_after_edit(scroll: f32, top: f32, height: f32, viewport: f32) -> f32 {
    scroll.clamp((top - (viewport - height).max(0.)).max(0.), top)
}

#[test]
fn done_scrolls_only_as_far_as_the_active_row_needs() {
    assert_eq!(reveal_after_edit(145., 180., 100., 400.), 145.);
    assert_eq!(reveal_after_edit(145., 90., 100., 400.), 90.);
    assert_eq!(reveal_after_edit(145., 480., 100., 400.), 180.);
    assert_eq!(reveal_after_edit(145., 480., 100., 80.), 480.);
}

pub struct Navigation {
    crumbs: PathBar,
    select_address: bool,
    quick: quick::Controls,
    restore_selection: std::collections::BTreeSet<PathBuf>,
    paint: Option<Box<Paint>>,
    pub facts: order::Facts,
    pub fact_cancel: speed::Cancel,
    pub ctx: egui::Context,
    pub recursive: bool,
    bypass_index: bool,
    pub scan: Option<mpsc::Receiver<Page>>,
    pub folder: PathBuf,
    address: String,
    pub target: Option<PathBuf>,
    pub children: Vec<PathBuf>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    skipped: usize,
    pub tiles: Thumbs,
    pub reveal: bool,
    pub return_grid: bool,
    pub switched: usize,
    pub last_selection: Instant,
    viewport: std::ops::Range<usize>,
    resize_anchor: Option<usize>,
    scrolled: Instant,
    backwards: bool,
    pub focus: bool,
    pub(super) columns: usize,
    pub edge: f32,
    pub edit_path: bool,
}
impl Navigation {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            quick: Default::default(),
            crumbs: Default::default(),
            select_address: false,
            restore_selection: Default::default(),
            paint: None,
            facts: Default::default(),
            fact_cancel: Default::default(),
            ctx,
            bypass_index: false,
            recursive: std::env::var_os("GRAINSTRIDE_RECURSIVE").is_some(),
            scan: None,
            folder: PathBuf::new(),
            address: String::new(),
            target: None,
            children: vec![],
            back: vec![],
            forward: vec![],
            skipped: 0,
            tiles: Thumbs::default(),
            focus: false,
            reveal: false,
            return_grid: false,
            switched: 0,
            last_selection: Instant::now(),
            viewport: 0..0,
            resize_anchor: None,
            scrolled: Instant::now(),
            backwards: false,
            columns: 1,
            edge: 155.,
            edit_path: false,
        }
    }
}
pub(crate) fn working_key_event(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Key { key: egui::Key::W, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none())
}

#[test]
fn working_key_rejects_repeats_releases_and_modifiers() {
    let event = |key, pressed, repeat, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat,
        modifiers,
    };
    assert!(working_key_event(&event(
        egui::Key::W,
        true,
        false,
        egui::Modifiers::NONE
    )));
    assert!(!working_key_event(&event(
        egui::Key::W,
        true,
        true,
        egui::Modifiers::NONE
    )));
    assert!(!working_key_event(&event(
        egui::Key::W,
        false,
        false,
        egui::Modifiers::NONE
    )));
    assert!(!working_key_event(&event(
        egui::Key::W,
        true,
        false,
        egui::Modifiers::CTRL
    )));
    assert!(!working_key_event(&event(
        egui::Key::A,
        true,
        false,
        egui::Modifiers::NONE
    )));
}

pub(crate) fn painter_working_badge(painter: &egui::Painter, at: egui::Pos2) {
    painter.circle_filled(at, 9., bg());
    painter.line(
        vec![at + vec2(-5., 0.), at + vec2(-1., 4.), at + vec2(5., -4.)],
        Stroke::new(2_f32, accent()),
    );
}
fn display_name(p: &Path) -> String {
    if p.file_name().is_none() {
        p.display().to_string()
    } else {
        name(p)
    }
}

// Widths include spacing for the adjacent chevron. Ancestors are never
// measured again during thumbnail redraws unless the path or font changes.
#[derive(Default)]
struct PathBar {
    folder: PathBuf,
    font: Option<FontId>,
    names: Vec<String>,
    widths: Vec<f32>,
}
const CHEVRON: f32 = 26.;
const OVERFLOW: f32 = 35.;
#[derive(Debug)]
struct CrumbFit {
    root: f32,
    start: usize,
    current: f32,
}
fn fit_path(widths: &[f32], width: f32) -> CrumbFit {
    let last = widths.len().saturating_sub(1);
    let room = (width - CHEVRON).max(0.);
    if last == 0 {
        return CrumbFit {
            root: 0.,
            start: 0,
            current: room,
        };
    }
    // Below this width the root itself remains reachable in the overflow menu.
    if room < 110. {
        return CrumbFit {
            root: 0.,
            start: last,
            current: (room - OVERFLOW).max(0.),
        };
    }
    let root = widths[0].min(96.).min((room * 0.25).max(36.));
    let available = (room - root - CHEVRON).max(0.);
    let all = widths[1..last].iter().sum::<f32>() + (last - 1) as f32 * CHEVRON;
    if all + widths[last] <= available || last == 1 {
        return CrumbFit {
            root,
            start: 1,
            current: available - all,
        };
    }
    let mut left = (available - OVERFLOW).max(0.);
    let mut start = last;
    while start > 2 && left >= widths[last] + widths[start - 1] + CHEVRON {
        start -= 1;
        left -= widths[start] + CHEVRON;
    }
    CrumbFit {
        root,
        start,
        current: left,
    }
}

fn path_from_input(text: &str) -> Option<PathBuf> {
    let s = text.trim();
    let s = s
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(s);
    (!s.is_empty() && !s.contains(['\n', '\r', '\0'])).then(|| PathBuf::from(s))
}
impl PathBar {
    fn measure(&mut self, ui: &Ui, folder: &Path) {
        let font = egui::TextStyle::Button.resolve(ui.style());
        if self.folder == folder && self.font.as_ref() == Some(&font) {
            return;
        }
        folder.clone_into(&mut self.folder);
        self.names.clear();
        self.widths.clear();
        for ancestor in folder.ancestors() {
            let label = display_name(ancestor);
            let width = ui
                .painter()
                .layout_no_wrap(label.clone(), font.clone(), fg())
                .size()
                .x
                .ceil()
                + 14.;
            self.widths.push(if self.widths.is_empty() {
                width
            } else {
                width.min(165.)
            });
            self.names.push(label);
        }
        self.names.reverse();
        self.widths.reverse();
        self.font = Some(font);
    }
}
fn folder_choices<'a>(
    ui: &mut Ui,
    current: &Path,
    n: usize,
    item: impl Fn(usize) -> &'a Path,
) -> Option<PathBuf> {
    let mut picked = None;
    ui.set_min_width(175.);
    ui.set_max_width(320.);
    egui::ScrollArea::vertical()
        .max_height((ui.ctx().screen_rect().height() * 0.55).min(390.))
        .show_rows(ui, 23., n, |ui, range| {
            for i in range {
                let path = item(i);
                let r = ui.add_sized(
                    [ui.available_width(), 23.],
                    egui::Button::new(display_name(path))
                        .selected(path == current)
                        .frame(false)
                        .truncate(),
                );
                if r.on_hover_text(path.display().to_string()).clicked() {
                    picked = Some(path.to_owned());
                    ui.close_menu();
                }
            }
        });
    picked
}
impl Browser {
    fn edit_address(&mut self) {
        self.nav.address = self.nav.folder.display().to_string();
        self.nav.edit_path = true;
        self.nav.select_address = true;
    }
    fn folder_bar(&mut self, ui: &mut Ui) {
        if self.nav.edit_path {
            let mut field = egui::TextEdit::singleline(&mut self.nav.address)
                .desired_width(ui.available_width())
                .hint_text("Type or paste a folder path")
                .show(ui);
            let response = field.response;
            if std::mem::take(&mut self.nav.select_address) {
                response.request_focus();
                field
                    .state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(self.nav.address.chars().count()),
                    )));
                field.state.store(ui.ctx(), response.id);
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                response.surrender_focus();
                self.nav.edit_path = false;
                if let Some(path) = path_from_input(&self.nav.address)
                    && path != self.nav.folder
                {
                    self.open(path);
                }
            } else if ui.input(|i| i.key_pressed(Key::Escape))
                || response.clicked_elsewhere()
                || response.lost_focus()
            {
                response.surrender_focus();
                self.nav.edit_path = false;
            }
            return;
        }
        let folder = &self.nav.folder;
        self.nav.crumbs.measure(ui, folder);
        let crumbs = &self.nav.crumbs;
        let mut paths: Vec<_> = folder.ancestors().collect();
        paths.reverse();
        let last = paths.len() - 1;
        let fit = fit_path(&crumbs.widths, ui.available_width());
        let mut pick = None;
        let mut edit = false;
        ui.spacing_mut().item_spacing.x = 1.;
        ui.spacing_mut().button_padding = vec2(4., 2.);
        let first = usize::from(fit.root > 0.);
        for i in 0..=last {
            if i == first && fit.start > first {
                let menu = ui
                    .push_id("path-overflow", |ui| {
                        ui.menu_button("…", |ui| {
                            pick =
                                folder_choices(ui, folder, fit.start - first, |j| paths[first + j]);
                            // If even the parent label was folded away, keep
                            // neighbouring folders accessible in this menu.
                            if fit.start == last
                                && let Some(parent) = folder.parent()
                            {
                                let siblings = self.tree.cached_children(parent);
                                if !siblings.is_empty() {
                                    ui.separator();
                                    ui.menu_button("Other folders here", |ui| {
                                        pick = folder_choices(ui, folder, siblings.len(), |j| {
                                            siblings[j].as_path()
                                        });
                                    });
                                }
                            }
                        })
                    })
                    .inner;
                menu.response.on_hover_text("Show hidden ancestors");
            }
            if i >= first && i < fit.start {
                continue;
            }
            let p = paths[i];
            let current = i == last;
            let width = if current {
                fit.current.min(crumbs.widths[i])
            } else if i == 0 {
                fit.root
            } else {
                crumbs.widths[i]
            };
            let text = Text::new(&crumbs.names[i]).color(if current { accent() } else { fg() });
            let r = ui.add_sized(
                [(width - 2.).max(1.), 24.],
                egui::Button::new(text).frame(false).truncate(),
            );
            if r.on_hover_text(p.display().to_string()).clicked() {
                if current {
                    edit = true;
                } else {
                    pick = Some(p.to_owned());
                }
            }
            let children = if current {
                self.nav.children.as_slice()
            } else {
                self.tree.cached_children(p)
            };
            let menu = ui
                .push_id(("path-children", p), |ui| {
                    ui.menu_button(">", |ui| {
                        if !children.is_empty() {
                            pick = folder_choices(
                                ui,
                                paths.get(i + 1).copied().unwrap_or(folder),
                                children.len(),
                                |j| children[j].as_path(),
                            );
                        } else if current {
                            ui.weak(if self.nav.scan.is_some() {
                                "Scanning…"
                            } else {
                                "No subfolders"
                            });
                        } else if ui.button(format!("Open {}", crumbs.names[i])).clicked() {
                            pick = Some(p.to_owned());
                            ui.close_menu();
                        }
                    })
                })
                .inner;
            menu.response.on_hover_text("Choose a subfolder");
        }
        let rest = ui.available_width();
        if rest > 0.
            && ui
                .allocate_response(vec2(rest, 24.), Sense::click())
                .on_hover_text("Edit path   Alt+D")
                .clicked()
        {
            edit = true;
        }
        if let Some(path) = pick {
            if path != *folder {
                self.open(path);
            }
        } else if edit {
            self.edit_address();
        }
    }
}
#[cfg(test)]
mod breadcrumb_tests {
    use super::*;
    #[test]
    fn hidden_middle_keeps_root_and_current() {
        let widths = [37., 120., 90., 80., 68., 105.];
        let fit = fit_path(&widths, 350.);
        assert_eq!(fit.root, 37.);
        assert_eq!(fit.start, 4);
        assert!(fit.current >= 105.);
        assert_eq!(fit_path(&widths, 900.).start, 1);
    }
    #[test]
    fn constrained_paths_do_not_overrun() {
        for width in [86., 140., 240., 700., 1510.] {
            let widths = [97., 158., 114., 33., 72., 455.];
            let f = fit_path(&widths, width);
            let mut needed = f.current + CHEVRON;
            if f.root > 0. {
                needed += f.root + CHEVRON;
            }
            if f.start > usize::from(f.root > 0.) {
                needed += OVERFLOW;
            }
            for w in &widths[f.start..widths.len() - 1] {
                needed += w + CHEVRON;
            }
            assert!(f.current > 0. && needed <= width + 0.01);
        }
        assert_eq!(fit_path(&[50.], 140.).start, 0);
    }
    #[test]
    fn quoted_paths_keep_internal_spaces() {
        assert_eq!(
            path_from_input(" \"Photos 2026/Summer\" "),
            Some(PathBuf::from("Photos 2026/Summer"))
        );
        for s in [" ", "\"\"", "bad\nname"] {
            assert_eq!(path_from_input(s), None);
        }
    }
}

impl Browser {
    pub(crate) fn open_path_source(&mut self, label: String, paths: Vec<PathBuf>) {
        self.switch_path_source(working_set::PathSource::Collection(label), paths);
    }
    pub(crate) fn switch_path_source(
        &mut self,
        source: working_set::PathSource,
        paths: Vec<PathBuf>,
    ) {
        if self.path_source.is_none() && self.nav.scan.is_some() {
            self.desk.message = "Wait for the folder scan to finish before switching source".into();
            return;
        }
        if self.path_source.is_none() {
            self.folder_snapshot = Some(working_set::FolderSnapshot {
                paths: self.paths.clone(),
                all: self.org.all.clone(),
                filter: self.org.filter.clone(),
                sidecars: self.org.sidecars.clone(),
                stamps: self.org.stamps.clone(),
                selected: self.selected,
                multi: self.desk.multi.clone(),
                scroll: self.desk.grid_scroll(),
            });
        }
        self.working_pick = None;
        self.nav.scan = None;
        speed::stop(&self.nav.fact_cancel);
        self.nav.fact_cancel = Default::default();
        self.nav.facts = Default::default();
        self.org.reset();
        self.desk.clear_folder();
        self.store.pairs = Default::default();
        self.nav.tiles.pairs = self.store.pairs.clone();
        self.ahead.cancel();
        self.paths = paths;
        self.path_source = Some(source);
        self.org
            .start_path_source(&self.paths, self.nav.ctx.clone());
        self.selected = 0;
        self.select(0);
        if self.paths.is_empty() {
            self.info = "This source is empty".into();
        }
    }
    pub(crate) fn restore_folder_source(&mut self) {
        let Some(snapshot) = self.folder_snapshot.take() else {
            return;
        };
        self.path_source = None;
        self.nav.scan = None;
        speed::stop(&self.nav.fact_cancel);
        self.nav.fact_cancel = Default::default();
        self.nav.facts = Default::default();
        self.org.reset();
        self.org.sidecars = snapshot.sidecars;
        self.org.stamps = snapshot.stamps;
        self.desk.clear_folder();
        self.paths = snapshot.paths;
        self.org.start(
            snapshot.all.as_deref().unwrap_or(&self.paths),
            self.nav.ctx.clone(),
            None,
            false,
        );
        self.org.all = snapshot.all;
        self.org.filter = snapshot.filter;
        self.org.dirty = true;
        self.desk.multi = snapshot.multi;
        self.desk.restore = Some(snapshot.scroll);
        self.select(snapshot.selected.min(self.paths.len().saturating_sub(1)));
    }
    pub(crate) fn add_to_working_set(&mut self, paths: &[PathBuf]) {
        if let Some(error) = self.working_set.unavailable() {
            self.working_notice = Some((error.to_owned(), Instant::now()));
            return;
        }
        let n = self.working_set.add(paths);
        self.working_notice = Some((
            format!(
                "{n} added · {} in Working Set",
                self.working_set.picks().len()
            ),
            Instant::now(),
        ));
        self.sync_working_source();
    }
    fn toggle_working_set(&mut self, paths: &[PathBuf]) {
        if let Some(error) = self.working_set.unavailable() {
            self.working_notice = Some((error.to_owned(), Instant::now()));
            return;
        }
        let (n, removed) = self.working_set.toggle(paths);
        self.working_notice = Some((
            format!(
                "{n} {} · {} in Working Set",
                if removed { "removed" } else { "added" },
                self.working_set.picks().len()
            ),
            Instant::now(),
        ));
        self.sync_working_source();
    }
    pub(crate) fn sync_working_source(&mut self) {
        self.working_missing = None;
        self.working_check = None;
        if !matches!(self.path_source, Some(working_set::PathSource::WorkingSet)) {
            return;
        }
        let previous = self.paths.get(self.selected).cloned();
        if self.working_pick.as_ref().is_some_and(|(path, id)| {
            !self
                .working_set
                .picks()
                .iter()
                .any(|p| &p.path == path && &p.version.as_ref().map(|v| v.id.clone()) == id)
        }) {
            self.working_pick = None;
        }
        let index = self.selected;
        let old_paths: std::collections::HashSet<_> = self
            .org
            .all
            .as_ref()
            .unwrap_or(&self.paths)
            .iter()
            .cloned()
            .collect();
        let needs_load = self
            .working_set
            .paths()
            .iter()
            .any(|p| !old_paths.contains(p));
        self.paths = self.working_set.paths().to_vec();
        if needs_load {
            speed::stop(&self.nav.fact_cancel);
            self.nav.fact_cancel = Default::default();
            self.nav.facts = Default::default();
            self.org
                .start_path_source(&self.paths, self.nav.ctx.clone());
        }
        self.org.all = None;
        self.org.dirty = self.org.filter != organize::Filter::default();
        let selected = previous
            .as_ref()
            .and_then(|p| self.paths.iter().position(|q| q == p));
        let next = selected.unwrap_or(index.min(self.paths.len().saturating_sub(1)));
        if selected.is_none() {
            self.select(next);
        } else {
            self.selected = next;
        }
        let visible: std::collections::HashSet<_> = self.paths.iter().collect();
        self.desk.multi.retain(|p| visible.contains(p));
    }
    pub fn open(&mut self, path: PathBuf) {
        if !self.nav.folder.as_os_str().is_empty() && path != self.nav.folder {
            self.nav.back.push(self.nav.folder.clone());
            self.nav.forward.clear();
        }
        self.navigate(path);
    }
    pub(crate) fn refresh_view(&mut self) {
        if self.path_source.is_some() {
            self.org.dirty = true;
            return;
        }
        let selection = std::mem::take(&mut self.desk.multi);
        let filter = self.org.filter.clone();
        let scroll = self.desk.grid_scroll();
        let selected = self.paths.get(self.selected).cloned();
        if filter.roots.is_empty() {
            self.navigate(self.nav.folder.clone());
        } else {
            self.run_roots(filter.roots.clone(), filter.rule.clone());
        }
        self.nav.target = selected;
        self.nav.restore_selection = selection;
        self.org.filter = filter;
        self.desk.restore = Some(scroll);
    }
    pub fn navigate(&mut self, path: PathBuf) {
        self.path_source = None;
        self.folder_snapshot = None;
        self.nav.restore_selection.clear();
        self.nav.paint = None;
        self.desk.restore = None;
        self.desk.scroll = 0.;
        self.desk.clear_folder();
        self.store.pairs = Default::default();
        self.nav.tiles.pairs = self.store.pairs.clone();
        self.org.reset();
        let n = &mut self.nav;
        speed::stop(&n.fact_cancel);
        n.fact_cancel = Default::default();
        n.facts = Default::default();
        n.bypass_index = false;
        n.folder = std::path::absolute(&path).unwrap_or(path);
        n.address = n.folder.display().to_string();
        n.edit_path = false;
        n.tiles.clear();
        self.ahead.cancel();
        n.children.clear();
        n.target = None;
        n.skipped = 0;
        n.scan = Some(library::scan(n.folder.clone(), n.ctx.clone(), n.recursive));
        self.paths.clear();
        self.select(0);
        self.info = "Scanning folder…".into();
    }
    pub fn receive_pages(&mut self) {
        for _ in 0..library::SCAN_PAGES_PER_FRAME {
            let Some(rx) = &self.nav.scan else { break };
            let page = match rx.try_recv() {
                Ok(p) => p,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.nav.scan = None;
                    self.info = "Folder scan interrupted".into();
                    break;
                }
            };
            if let Some(target) = page.target {
                self.nav.folder = target.parent().unwrap().to_owned();
                self.nav.address = self.nav.folder.display().to_string();
                self.nav.target = Some(target);
            }
            let first = self.paths.is_empty();
            self.paths.extend(page.files);
            self.org.sidecars.extend(page.sidecars);
            self.org.stamps.extend(page.stamps);
            self.nav.children.extend(page.folders);
            self.nav.skipped += page.skipped;
            if page.done {
                if page.message.is_none() {
                    self.desk.remember_folder(&self.nav.folder);
                }
                self.nav.scan = None;
                let targeted = self.nav.target.is_some();
                let selected = self.nav.target.take().or_else(|| {
                    if first {
                        None
                    } else {
                        self.paths.get(self.selected).cloned()
                    }
                });
                self.paths.sort();
                self.org.dirty = true;
                // Preserve selections made while streaming the first pages. A
                // refresh also restores prior visible members, unless the user
                // already made a new selection while the folder was loading.
                let mut old = std::mem::take(&mut self.nav.restore_selection);
                if targeted && self.desk.multi.is_empty() && !old.is_empty() {
                    old.retain(|p| self.paths.binary_search(p).is_ok());
                    self.desk.multi = old;
                }
                self.org.start(
                    &self.paths,
                    self.nav.ctx.clone(),
                    if self.store.enabled
                        && (self.desk.maintenance.excluded.is_empty()
                            || (!self.nav.recursive
                                && !self
                                    .desk
                                    .maintenance
                                    .excluded
                                    .iter()
                                    .any(|p| self.nav.folder.starts_with(p))))
                    {
                        self.store
                            .disk
                            .as_ref()
                            .map(|d| d.root().join("xmp-v2.sqlite3"))
                    } else {
                        None
                    },
                    self.nav.bypass_index,
                );
                self.nav.children.sort();
                let index = selected
                    .and_then(|p| self.paths.binary_search(&p).ok())
                    .unwrap_or_default();
                if first || targeted {
                    self.select(index)
                } else {
                    self.selected = index;
                    self.nav.reveal = true;
                }
                if self.paths.is_empty() {
                    self.info = page
                        .message
                        .unwrap_or_else(|| "No supported photos in this folder".into());
                }
                break;
            } else if first && !self.paths.is_empty() && self.nav.target.is_none() {
                self.select(0);
            }
            self.nav.ctx.request_repaint();
        }
    }
    fn history(&mut self, back: bool) {
        let n = &mut self.nav;
        if let Some(p) = if back { n.back.pop() } else { n.forward.pop() } {
            if back {
                n.forward.push(n.folder.clone());
            } else {
                n.back.push(n.folder.clone());
            }
            self.navigate(p);
        }
    }
    pub(crate) fn working_selection(&self) -> Vec<PathBuf> {
        if self.fullscreen || self.desk.multi.is_empty() {
            self.paths.get(self.selected).cloned().into_iter().collect()
        } else {
            self.paths
                .iter()
                .filter(|p| self.desk.multi.contains(*p))
                .cloned()
                .collect()
        }
    }
    pub(crate) fn handle_working_key(&mut self, ctx: &egui::Context) -> bool {
        let pressed =
            !ctx.wants_keyboard_input() && ctx.input(|i| i.events.iter().any(working_key_event));
        if pressed {
            let paths = self.working_selection();
            self.toggle_working_set(&paths);
        }
        pressed
    }
    pub fn controls(&mut self, ctx: &egui::Context) {
        self.working_set.poll();
        if self.desk.rename.open {
            return;
        }
        if !self.settings
            && !self.places.visible
            && !self.merge.visible
            && !self.migration.visible
            && !self.files.visible()
            && !self.relink.visible()
            && !self.metadata.visible()
            && !self.ingest.visible()
            && !self.desk.export_dialog.visible()
            && let Some(p) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.open(p);
        }
        let n = self.paths.len();
        if !self.settings
            && !self.places.visible
            && !self.merge.visible
            && !self.migration.visible
            && !self.files.visible()
            && !self.relink.visible()
            && !self.metadata.visible()
            && !self.ingest.visible()
            && !self.desk.export_dialog.visible()
            && !self.desk.popup.is_open()
            && !ctx.wants_keyboard_input()
            && !ctx.input(|i| i.modifiers.command || i.modifiers.alt)
        {
            let space_toggle =
                if self.nav.focus && (self.review.zoom.is_some() || self.desk.compare.zoomed()) {
                    crate::panning::space_tap(ctx)
                } else {
                    ctx.input(|i| i.key_pressed(Key::Space))
                };
            if self.handle_working_key(ctx) {
            } else if ctx.input(|i| i.key_pressed(Key::F11)) {
                if !self.fullscreen {
                    self.desk.return_focus = self.nav.focus;
                }
                self.fullscreen = !self.fullscreen;
                self.nav.focus = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            } else if ctx.input(|i| i.key_pressed(Key::Z)) {
                self.nav.focus = true;
                if self.desk.compare.active() {
                    self.desk
                        .compare
                        .zoom(if self.desk.compare.native() { -1. } else { 1. })
                } else {
                    self.review.toggle_zoom();
                }
            } else if self.fullscreen && (ctx.input(|i| i.key_pressed(Key::Escape)) || space_toggle)
            {
                self.fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                self.nav.focus = self.desk.return_focus;
                self.nav.reveal = true;
            } else if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.tree.refresh();
                self.refresh_view();
                self.nav.bypass_index = ctx.input(|i| i.modifiers.shift);
            } else if space_toggle {
                self.desk.return_focus = self.nav.focus;
                self.fullscreen = true;
                self.nav.focus = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                self.nav.reveal = true;
            } else if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.nav.focus = false;
                self.nav.reveal = true;
            } else if n > 0 {
                let stride = if self.nav.focus { 1 } else { self.nav.columns };
                let index = ctx.input(|i| {
                    if i.key_pressed(Key::ArrowRight) {
                        Some((self.selected + 1) % n)
                    } else if i.key_pressed(Key::ArrowLeft) {
                        Some((self.selected + n - 1) % n)
                    } else if i.key_pressed(Key::ArrowDown) {
                        Some((self.selected + stride).min(n - 1))
                    } else if i.key_pressed(Key::ArrowUp) {
                        Some(self.selected.saturating_sub(stride))
                    } else if i.key_pressed(Key::Home) {
                        Some(0)
                    } else if i.key_pressed(Key::End) {
                        Some(n - 1)
                    } else {
                        None
                    }
                });
                if let Some(i) = index {
                    self.nav.target = None;
                    self.choose(i, ctx.input(|i| i.modifiers));
                }
            }
        }
        self.working_notice_ui(ctx);
        if self.fullscreen {
            return;
        }
        egui::TopBottomPanel::top("brand")
            .frame(egui::Frame::NONE.fill(raised()).inner_margin(6.))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.single_folder_tab(ui);
                    if ui
                        .add_enabled(!self.nav.back.is_empty(), egui::Button::new(" < "))
                        .on_hover_text("Back")
                        .clicked()
                    {
                        self.history(true)
                    }
                    if ui
                        .add_enabled(!self.nav.forward.is_empty(), egui::Button::new(" > "))
                        .on_hover_text("Forward")
                        .clicked()
                    {
                        self.history(false)
                    }
                    if ui.button(" Up ").on_hover_text("Parent folder").clicked()
                        && let Some(p) = self.nav.folder.parent()
                    {
                        self.open(p.to_path_buf())
                    }
                    if !self.settings
                        && !self.desk.popup.is_open()
                        && !ctx.wants_keyboard_input()
                        && !self.ingest.visible()
                        && !self.desk.export_dialog.visible()
                        && !self.files.visible()
                        && !self.metadata.visible()
                        && !self.relink.visible()
                        && !self.migration.visible
                        && !self.places.visible
                        && !self.merge.visible
                        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, Key::D))
                    {
                        self.edit_address();
                    }
                    let show_import = ui.available_width() > 610. || self.desk.multi.is_empty();
                    let reserve = if show_import { 88. } else { 0. }
                        + match self.desk.multi.len() {
                            0 => 168.,
                            1 => 258.,
                            _ => 412.,
                        };
                    ui.allocate_ui(vec2((ui.available_width() - reserve).max(76.), 24.), |ui| {
                        self.folder_bar(ui)
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(Text::new(" Open folder… ").color(bg()).strong())
                                    .fill(accent()),
                            )
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_folder()
                        {
                            self.open(path)
                        }
                        if show_import
                            && ui
                                .button("Import…")
                                .on_hover_text("Import photos from a camera, card or folder")
                                .clicked()
                        {
                            self.ingest.open(false);
                        }
                        if ui
                            .button("Path")
                            .on_hover_text("Type or paste a folder path   Alt+D")
                            .clicked()
                        {
                            self.edit_address();
                        }
                        self.selection_actions(ui);
                    });
                });
            });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(26.);
                ui.small(self.org.count(self.paths.len()));
                if !self.paths.is_empty() && ui.available_width() > 480. {
                    ui.small(format!("{} selected", self.desk.multi.len().max(1)));
                }
                if let Some(p) = self.paths.get(self.selected)
                    && self.is_edited(p)
                {
                    ui.colored_label(accent(), "Adjusted");
                }
                self.org.status(ui);
                self.browse_filter_menu(ui);
                if self.nav.scan.is_some() || self.nav.tiles.busy() || self.busy.is_some() {
                    ui.small(if self.nav.scan.is_some() {
                        "Scanning…"
                    } else if self.busy.is_some() {
                        "Decoding…"
                    } else {
                        "Thumbnails…"
                    });
                }
                if self.nav.skipped > 0 {
                    ui.small(format!("{} unreadable", self.nav.skipped));
                }
                ui.separator();
                let info_width = (ui.available_width() - 660.).max(0.);
                if info_width > 48. {
                    ui.allocate_ui(vec2(info_width, 22.), |ui| {
                        let mut text = self.info.clone();
                        if let (Some(path), Some(photo)) =
                            (self.paths.get(self.selected), self.photo.as_ref())
                        {
                            text = format!(
                                "{}   {}   {}   {}",
                                name(path),
                                photo.dims,
                                photo.metadata,
                                self.info
                            );
                        }
                        ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate())
                            .on_hover_text(text);
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    {
                        let quality = match self.desk.captions.preview_quality {
                            1 => "Fast",
                            2 => "HQ",
                            _ => "Auto",
                        };
                        ui.menu_button(quality, |ui| {
                            ui.label("Browse previews");
                            self.desk.captions.preview_ui(ui);
                        })
                        .response
                        .on_hover_text("Preview size and speed");
                    }
                    self.content_footer(ui);
                });
            });
        });
        self.working_strip_ui(ctx);
        egui::TopBottomPanel::bottom("quick-rating-filter").show(ctx, |ui| self.quick_rating_filter(ui));
    }
    pub(crate) fn working_notice_ui(&mut self, ctx: &egui::Context) {
        if let Some(error) = &self.working_set.error {
            egui::Area::new(egui::Id::new("working-set-persistent-error"))
                .anchor(Align2::RIGHT_TOP, vec2(-24., 48.))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.colored_label(C::LIGHT_RED, error);
                    });
                });
        }
        let Some((text, started)) = &self.working_notice else {
            return;
        };
        let remaining = std::time::Duration::from_secs(3).saturating_sub(started.elapsed());
        if remaining.is_zero() {
            self.working_notice = None;
            return;
        }
        egui::Area::new(egui::Id::new("working-set-notice"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24., -48.))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(text);
                });
            });
        ctx.request_repaint_after(remaining);
    }
    fn working_strip_ui(&mut self, ctx: &egui::Context) {
        let count = self.working_set.picks().len();
        if let Some((paths, rx)) = &self.working_check {
            if let Ok(missing) = rx.try_recv() {
                if paths.as_slice() == self.working_set.paths() {
                    self.working_missing = Some(missing);
                }
                self.working_check = None;
            }
        }
        let mut add = None;
        let mut select = None;
        let mut develop = false;
        let mut reorder = None;
        let mut request = Vec::new();
        let film_view = self.nav.focus && self.desk.film && !self.desk.hidden;
        let show_working = if film_view {
            matches!(self.path_source, Some(working_set::PathSource::WorkingSet))
        } else { self.working_strip };
        egui::TopBottomPanel::bottom(if show_working { "working-set-strip-open" } else { "working-set-strip-closed" })
            .resizable(show_working)
            .default_height(if show_working { 145. } else { 30. })
            .min_height(if show_working { 105. } else { 30. })
            .max_height(if show_working { 240. } else { 30. })
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let toggle = ui.add_enabled(!film_view, egui::Button::new(" ").min_size(vec2(24., 22.))).on_hover_text(if film_view { "Choose Folder or Working Set to switch the filmstrip" } else { "Show or hide Working Set strip" });
                    let c = toggle.rect.center();
                    let points = if show_working { vec![c + vec2(-5., -3.), c + vec2(5., -3.), c + vec2(0., 4.)] } else { vec![c + vec2(-3., -5.), c + vec2(-3., 5.), c + vec2(4., 0.)] };
                    ui.painter().add(egui::Shape::convex_polygon(points, fg(), Stroke::NONE));
                    if toggle.clicked() { self.working_strip = !self.working_strip; }
                    if let Some(payload) = toggle.dnd_release_payload::<working_set::DragPhotos>() {
                        add = Some(payload.0.clone()); self.working_strip = true;
                    }
                    if ui.selectable_label(self.path_source.is_none(), "Folder").clicked() { self.restore_folder_source(); }
                    let source = ui.selectable_label(matches!(self.path_source, Some(working_set::PathSource::WorkingSet)), format!("Working Set ({count})")).on_hover_text("Browse shows source files once. Named copies are shown in the strip. Drop photos here to add them.");
                    if source.hovered() && egui::DragAndDrop::has_payload_of_type::<working_set::DragPhotos>(ctx) {
                        ui.painter().rect_stroke(source.rect, 3., Stroke::new(2_f32, accent()), StrokeKind::Inside);
                    }
                    if source.clicked() {
                        self.switch_path_source(working_set::PathSource::WorkingSet, self.working_set.paths().to_vec());
                    }
                    if let Some(payload) = source.dnd_release_payload::<working_set::DragPhotos>() {
                        add = Some(payload.0.clone()); self.working_strip = true;
                    }
                    if self.working_set.can_undo() && ui.button("Undo").clicked() {
                        self.working_set.undo(); self.sync_working_source();
                    }
                    if count > 0 && ui.button("Clear").on_hover_text("Remove references only; originals remain untouched").clicked() {
                        self.working_set.clear(); self.sync_working_source();
                    }
                    if matches!(self.path_source, Some(working_set::PathSource::WorkingSet)) {
                        if self.working_check.is_some() { ui.small("Checking files…"); }
                        else if ui.button("Check files").on_hover_text("Check Working Set availability in the background").clicked() {
                            let paths = self.working_set.paths().to_vec();
                            let input = paths.clone();
                            let (tx, rx) = mpsc::channel();
                            let ctx = ctx.clone();
                            std::thread::spawn(move || { let result = input.into_iter().filter(|p| !p.is_file()).collect(); let _ = tx.send(result); ctx.request_repaint(); });
                            self.working_check = Some((paths, rx));
                            self.working_missing = None;
                        }
                        if let Some(missing) = &self.working_missing {
                            ui.label(format!("{} unavailable", missing.len()));
                            if let Some(old) = missing.first().cloned() {
                                if ui.button("Locate…").on_hover_text(old.display().to_string()).clicked() {
                                    if let Some(replacement) = rfd::FileDialog::new().pick_file() {
                                        if !decode::supported(&replacement) {
                                            self.working_notice = Some(("Choose a supported photograph".into(), Instant::now()));
                                        } else {
                                            match self.working_set.locate_master(&old, replacement) {
                                                Ok(()) => { self.sync_working_source(); self.working_notice = Some(("Reference updated (saving)".into(), Instant::now())); }
                                                Err(error) => self.working_notice = Some((error.into(), Instant::now())),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(error) = &self.working_set.error { ui.colored_label(C::LIGHT_RED, error); }
                });
                if show_working {
                    let items = self.working_set.picks();
                    let total = items.len();
                    let height = (ui.available_height() - 3.).max(40.);
                    egui::ScrollArea::horizontal().id_salt("working-strip-scroll").show_viewport(ui, |ui, viewport| {
                        let width = 112.;
                        let (rect, response) = ui.allocate_exact_size(vec2(width * total.max(1) as f32, height), Sense::hover());
                        if let Some(payload) = response.dnd_release_payload::<working_set::DragPhotos>() { add = Some(payload.0.clone()); }
                        let start = (viewport.min.x / width).floor().max(0.) as usize;
                        let end = ((viewport.max.x / width).ceil() as usize + 1).min(total);
                        for i in start.min(total)..end {
                            let pick = &items[i];
                            let path = &pick.path;
                            let item = Rect::from_min_size(rect.min + vec2(i as f32 * width, 0.), vec2(width - 3., height));
                            let hit = ui.interact(item, ui.id().with(("working-item", i)), Sense::click_and_drag());
                            let identity = (path.clone(), pick.version.as_ref().map(|v| v.id.clone()));
                            let active = self.paths.get(self.selected) == Some(path) && self.path_source.is_some()
                                && self.working_pick.as_ref().map_or(pick.version.is_none(), |selected| selected == &identity);
                            ui.painter().rect_filled(item, 3., if active { raised() } else { panel() });
                            let picture = Rect::from_min_max(item.min + vec2(3., 3.), item.max - vec2(3., 22.));
                            match self.nav.tiles.get(path) {
                                Some(Ok(tile)) => {
                                    let dim = tile.size_vec2(); let size = dim * (picture.width()/dim.x).min(picture.height()/dim.y);
                                    ui.painter().image(tile.id(), Rect::from_center_size(picture.center(), size), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.,1.)), C::WHITE);
                                }
                                Some(Err(_)) => { ui.painter().text(picture.center(), Align2::CENTER_CENTER, "Unavailable", FontId::proportional(12.), muted()); }
                                None => {
                                    if request.len() < 8 { request.push(path.clone()); }
                                    ui.painter().text(picture.center(), Align2::CENTER_CENTER, "Loading…", FontId::proportional(12.), muted());
                                }
                            }
                            ui.painter().with_clip_rect(item).text(item.center_bottom() - vec2(0., 10.), Align2::CENTER_CENTER, pick.version.as_ref().map_or_else(|| name(path), |v| format!("{} · {}", name(path), v.label)), FontId::proportional(11.), fg());
                            if let Some(payload) = hit.dnd_release_payload::<working_set::DragPhotos>() { add = Some(payload.0.clone()); }
                            if hit.drag_started() { hit.dnd_set_drag_payload(working_set::StripDrag(i)); }
                            if let Some(from) = hit.dnd_release_payload::<working_set::StripDrag>() { reorder = Some((from.0, i)); }
                            if let Some(version) = &pick.version {
                                hit.clone().on_hover_text(format!("{} · {}\nDouble-click to open this saved version in Develop", path.display(), version.label));
                            } else { hit.clone().on_hover_text(path.display().to_string()); }
                            hit.context_menu(|ui| { if ui.button("Remove from Working Set").clicked() { reorder = Some((i, usize::MAX)); ui.close_menu(); } });
                            if hit.clicked() || hit.double_clicked() { select = Some(i); develop = hit.double_clicked(); }
                        }
                    });
                }
            });
        if !request.is_empty() && !self.pending && self.busy.is_none() && !self.nav.tiles.busy() {
            let wait =
                std::time::Duration::from_millis(300).saturating_sub(self.nav.scrolled.elapsed());
            if wait.is_zero() {
                let disk = if self.store.enabled {
                    self.store.disk.clone()
                } else {
                    None
                };
                self.nav.tiles.visible_batch(ctx, request, disk);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        if let Some(paths) = add {
            self.add_to_working_set(&paths);
        }
        if let Some((from, to)) = reorder {
            if to == usize::MAX {
                self.working_set.remove_at(from);
            } else {
                self.working_set.move_to(from, to);
            }
            self.sync_working_source();
        }
        if let Some(i) = select {
            let pick = self.working_set.picks().get(i).cloned();
            let path = pick.as_ref().map(|p| p.path.clone());
            if !matches!(self.path_source, Some(working_set::PathSource::WorkingSet)) {
                self.switch_path_source(
                    working_set::PathSource::WorkingSet,
                    self.working_set.paths().to_vec(),
                );
            }
            if let Some(i) = path.and_then(|p| self.paths.iter().position(|q| *q == p)) {
                self.choose(i, egui::Modifiers::NONE);
                self.working_pick = pick
                    .as_ref()
                    .map(|p| (p.path.clone(), p.version.as_ref().map(|v| v.id.clone())));
                if develop {
                    if let Some(pick) = pick.filter(|p| p.version.is_some()) {
                        self.open_working_copy(ctx, &pick);
                    } else {
                        self.raw_editor(ctx);
                    }
                }
            } else {
                self.working_notice = Some((
                    "Photo is hidden by the current filter. Clear the filter to open it.".into(),
                    Instant::now(),
                ));
                ctx.request_repaint();
            }
        }
    }
    pub fn preview(&mut self, ui: &mut Ui, h: f32) -> egui::Response {
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        ui.painter().rect_filled(r, 4., bg());
        if let Some(p) = &self.photo {
            let floating = ui.ctx().viewport_id() != egui::ViewportId::ROOT;
            let id = if floating {
                self.extra
                    .panel_preview
                    .get(ui.ctx(), &p.img, self.generation, self.ev)
                    .id()
            } else {
                self.frame
                    .as_ref()
                    .map(|f| f.id)
                    .or_else(|| self.texture.as_ref().map(|t| t.id()))
                    .unwrap()
            };
            let size = vec2(p.img.width() as f32, p.img.height() as f32);
            let scale = (r.width() / size.x).min(r.height() / size.y).min(1.);
            let image_rect = Rect::from_center_size(r.center(), size * scale);
            if !floating
                && !self.pending
                && self.busy.is_none()
                && let Some(check) = self.bench.as_mut().and_then(|b| b.rendered.as_mut())
            {
                check.request(ui.ctx(), image_rect, self.selected);
            }
            ui.painter().image(
                id,
                image_rect,
                Rect::from_min_max(
                    egui::Pos2::ZERO,
                    if floating {
                        egui::pos2(1., 1.)
                    } else {
                        self.frame
                            .as_ref()
                            .map_or(egui::pos2(1., 1.), gpu::Frame::uv)
                    },
                ),
                C::WHITE,
            );
        } else if (self.pending || self.busy.is_some())
            && let Some(path) = self.paths.get(self.selected)
            && let Some(Ok(tile)) = self.nav.tiles.get(path)
        {
            let size = tile.size_vec2();
            let scale = (r.width() / size.x).min(r.height() / size.y);
            ui.painter().image(
                tile.id(),
                Rect::from_center_size(r.center(), size * scale),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                C::WHITE,
            );
            let g = ui.painter().layout_no_wrap(
                "Thumbnail · loading…".into(),
                FontId::proportional(13.),
                fg(),
            );
            let at = r.left_top() + vec2(6., 6.);
            ui.painter()
                .rect_filled(Rect::from_min_size(at, g.size()).expand(2.), 2., bg());
            ui.painter().galley(at, g, fg());
        } else {
            ui.painter().with_clip_rect(r).text(
                r.center(),
                Align2::CENTER_CENTER,
                &self.info,
                FontId::proportional(13.),
                muted(),
            );
        }
        if response.secondary_clicked() {
            self.image_context(
                self.selected,
                response.interact_pointer_pos().unwrap_or(r.center()),
            );
        }
        response
    }
    pub fn panels(&mut self, ctx: &egui::Context) {
        self.dialogs(ctx);
        if self.desk.rename.open {
            return;
        }
        self.toolbar(ctx);
        self.desk.panel_rects.fill(None);
        if self.fullscreen || !self.desk.keys.bridge() {
            self.desk.maximized = None;
        }
        if self.desk.maximized.is_none() {
            self.dock_panels(ctx);
        }
        if !self.fullscreen && !self.desk.hidden && self.desk.maximized.is_none() {
            self.extra_windows(ctx);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg()).inner_margin(8.))
            .show(ctx, |ui| {
                if self.desk.maximized.is_some()
                    && ui.small_button("Restore panel layout").clicked()
                {
                    self.desk.maximized = None;
                }
                if let Some(crate::desk::Maximized::Group(slot)) = self.desk.maximized {
                    let rect = ui.available_rect_before_wrap();
                    self.dock_group(ui, slot, rect);
                } else if self.desk.compare.active() {
                    self.comparison(ui);
                } else if self.nav.focus {
                    self.inspect_panel(ui);
                } else {
                    self.grid(ui);
                }
                self.render_context(ui);
            });
    }
}
impl Browser {
    pub fn begin_paint(&mut self) {
        self.desk.compare = Default::default();
        self.nav.focus = false;
        self.desk.maximized = None;
        self.nav.paint = Some(Box::default());
        self.desk.tools.drag = None;
    }
    fn grid(&mut self, ui: &mut Ui) {
        if let Some(mode) = &mut self.nav.paint {
            let mut stop = false;
            ui.horizontal_wrapped(|ui| {
                ui.strong("Keyword painter");
                ui.add(
                    egui::TextEdit::singleline(&mut mode.words)
                        .hint_text("Keywords, separated by commas")
                        .desired_width(200.)
                        .char_limit(512),
                );
                ui.selectable_value(&mut mode.remove, false, "Add");
                ui.selectable_value(&mut mode.remove, true, "Remove");
                ui.label(format!("{} touched", mode.touched.len()));
                if ui.button("Undo").clicked() {
                    self.org.undo();
                }
                stop = ui.button("Done").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
            if stop {
                self.nav.paint = None;
            }
        }
        let painting = self.nav.paint.is_some();
        let inline = ui.available_width() >= 500.;

        ui.horizontal(|ui| {
            let heading = ui.label(Text::new("Content").size(14.).strong().color(fg()));
            ui.painter().hline(
                heading.rect.x_range(),
                heading.rect.bottom() + 2.,
                (2., accent()),
            );
            if !self.paths.is_empty() {
                ui.small(format!("{} / {}", self.selected + 1, self.paths.len()));
                if inline && !painting {
                    self.quick_toggle(ui);
                }
            }
            if ui.available_width() < 220. {
                self.order_menu(ui);
                self.content_view_menu(ui);
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.order_menu(ui);
                self.content_view_menu(ui);
            });
        });
        if self.paths.is_empty() {
            ui.centered_and_justified(|ui| {
                if !self.org.filter.view_criteria().inactive() && self.org.ready {
                    ui.label("No photos match the current filters.");
                } else {
                    ui.label(&self.info);
                }
                self.clear_filter(ui);
            });
            return;
        }
        if !painting {
            if !inline {
                self.quick_toggle(ui);
            }
            self.quick_develop(ui);
        }
        let touch = crate::touch::gesture(ui, ui.available_rect_before_wrap(), "grid");
        if let Some(p) = touch.pinch {
            let next = (self.nav.edge * p.factor).clamp(90., 300.);
            if next != self.nav.edge {
                self.nav.edge = next;
                self.keep_grid_position();
            }
        }
        use crate::desk::Caption;
        let mut captions = self.desk.captions.clone();
        if captions.only && !self.desk.details {
            captions.filename = false;
            captions.badges = false;
            captions.extra = Caption::None;
            captions.second = Caption::None;
        }
        let caption_font = egui::TextStyle::Small.resolve(ui.style()).size;
        let line_height = (caption_font * 1.35).ceil();
        let marks_height = if captions.badges && !self.desk.details { line_height } else { 0. };
        let caption_height = 4. + marks_height
            + line_height
                * (u8::from(captions.filename)
                    + u8::from(captions.extra != Caption::None)
                    + u8::from(captions.second != Caption::None)) as f32;
        let details = self.desk.details;
        let list = details && captions.list;
        let compact = !details && captions.compact_grid;
        let gap = if list {
            1.
        } else if details || compact {
            2.
        } else {
            7.
        };
        let available = (ui.available_width() - 12.).max(96.);
        let edge = thumbnail_width(self.nav.edge, available, compact);
        let columns = ((available + gap) / (edge + gap)).floor().max(1.) as usize;
        // Keep the visible tiles inside the texture budget even in a dense grid.
        let min_height = edge * 0.72 + if compact { 5. } else { 15. } + caption_height + gap;
        let rows = (ui.available_height() / min_height).ceil() as usize + 2;
        let columns = columns.min(156 / rows).max(1);
        let columns = if details { 1 } else { columns };
        let w = if details { available } else { edge };
        let margin = ((available + gap - columns as f32 * (w + gap)) * 0.5).max(0.);
        let h = if list {
            34. + (self.nav.edge - 90.) * 20. / 210.
        } else if details {
            54. + (self.nav.edge - 90.) * 50. / 210.
        } else {
            w * 0.72 + if compact { 5. } else { 15. } + caption_height
        };
        let row_thumb = ((h - 8.) * 1.4).min(w * 0.36);
        let text_start = row_thumb + 12.;
        self.nav.columns = columns;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("photos")
            .auto_shrink([false, false]);
        // The first grid can be smaller while XMP, EXIF or manual sort data
        // is pending. Reapply the original (unclamped) offset until settled.
        let interacted = self.desk.restore.is_some()
            && ui.input(|i| {
                (i.pointer
                    .hover_pos()
                    .is_some_and(|p| ui.max_rect().contains(p))
                    && (i.pointer.any_pressed() || i.raw_scroll_delta.y != 0.))
                    || [
                        Key::ArrowRight,
                        Key::ArrowLeft,
                        Key::ArrowUp,
                        Key::ArrowDown,
                        Key::Home,
                        Key::End,
                    ]
                    .iter()
                    .any(|k| i.key_pressed(*k))
            });
        let settled = !self.org.restoring_catalog() && !self.nav.facts.loading() && !self.org.dirty;
        if let Some(y) = self
            .desk
            .restore_grid(self.nav.scan.is_none(), settled, interacted)
        {
            self.nav.reveal = false;
            scroll = scroll.vertical_scroll_offset(y);
        } else if let Some(first) = self.nav.resize_anchor.take() {
            scroll = scroll.vertical_scroll_offset((first / columns) as f32 * (h + gap));
        } else if self.nav.reveal {
            self.nav.reveal = false;
            let y = (self.selected / columns) as f32 * (h + gap);
            let offset = if std::mem::take(&mut self.nav.return_grid) {
                reveal_after_edit(self.desk.scroll, y, h, ui.available_height())
            } else {
                (y - ((ui.available_height() - h) * 0.5).max(0.)).max(0.)
            };
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let mut secondary = None;
        let mut clicked = None;
        let mut rating_click = None;
        let mut request = Vec::new();

        ui.spacing_mut().item_spacing = vec2(gap, gap);
        let manual = !painting && captions.order.manual() && !touch.multi;
        if painting {
            scroll = scroll.drag_to_scroll(false);
        }
        let mut drop_at = None;
        let painted = scroll.show_rows(ui, h, self.paths.len().div_ceil(columns), |ui, range| {
            let window = range.start * columns..(range.end * columns).min(self.paths.len());
            if self.nav.viewport != window {
                let old = &self.nav.viewport;
                if !old.is_empty() && (old.end <= window.start || window.end <= old.start) {
                    self.nav.tiles.jump();
                } else {
                    self.nav.tiles.cancel_idle();
                }
                self.nav.backwards = window.start < self.nav.viewport.start;
                self.nav.viewport = window;
                self.nav.scrolled = Instant::now();
            }
            for row in range {
                ui.horizontal(|ui| {
                    ui.add_space(margin);
                    for i in row * columns..((row + 1) * columns).min(self.paths.len()) {
                        let path = &self.paths[i];
                        let selected = i == self.selected || self.desk.multi.contains(path);
                        let (r, response) = ui.allocate_exact_size(
                            vec2(w, h),
                            if manual
                                || painting
                                || !touch.multi && !ui.input(|i| i.has_touch_screen())
                            {
                                Sense::click_and_drag()
                            } else {
                                Sense::click()
                            },
                        );
                        let rating_pointer = !details && captions.badges && !painting && self.org.can_rate_grid(path)
                            && ui.input(|input| input.pointer.interact_pos()).is_some_and(|position| {
                                let center = egui::pos2(r.center().x, r.bottom() - caption_height + line_height * 0.5);
                                Rect::from_center_size(center, vec2((w / 5.).min(18.) * 5., line_height)).contains(position)
                            });
                        if !painting && !rating_pointer {
                            self.studio.pointer_tile(&response, path);
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                selected,
                                name(path),
                            )
                        });
                        if i == self.selected && ui.is_rect_visible(r) {
                            self.desk.popup.anchor(r.center());
                            if self.smoke && ui.clip_rect().expand(1.).contains_rect(r) {
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(egui::Id::new("smoke-visible-row"), i)
                                });
                            }
                        }
                        if !manual && !painting && !rating_pointer && response.drag_started() {
                            let paths = if self.desk.multi.contains(path) {
                                self.paths
                                    .iter()
                                    .filter(|p| self.desk.multi.contains(*p))
                                    .cloned()
                                    .collect()
                            } else {
                                vec![path.clone()]
                            };
                            response.dnd_set_drag_payload(working_set::DragPhotos(paths));
                        }
                        if !touch.multi
                            && (response.secondary_clicked()
                                || ui.input(|input| {
                                    input.pointer.secondary_clicked()
                                        && input
                                            .pointer
                                            .interact_pos()
                                            .is_some_and(|p| r.expand(gap * 0.5).contains(p))
                                }))
                        {
                            secondary = Some((
                                i,
                                ui.input(|input| input.pointer.interact_pos())
                                    .unwrap_or(r.center()),
                            ));
                        }
                        if manual {
                            if !rating_pointer && response.drag_started() {
                                self.desk.tools.drag = Some(path.clone());
                            }
                            if self.desk.tools.drag.is_some() && response.contains_pointer() {
                                ui.painter().vline(
                                    r.left(),
                                    r.y_range(),
                                    Stroke::new(3_f32, accent()),
                                );
                                if ui.input(|s| s.pointer.any_released()) {
                                    drop_at = Some(i);
                                }
                            }
                        }
                        if !touch.multi
                            && !painting
                            && !rating_pointer
                            && (response.clicked() || response.double_clicked())
                        {
                            clicked = Some((i, response.double_clicked()));
                        }
                        let painter = ui.painter();
                        let touched = if let Some(mode) = &mut self.nav.paint {
                            let (pressed, down, at) = ui.input(|i| {
                                (
                                    i.pointer.button_pressed(egui::PointerButton::Primary),
                                    i.pointer.primary_down(),
                                    i.pointer.interact_pos(),
                                )
                            });
                            if !touch.multi
                                && !mode.words.trim().is_empty()
                                && ((response.clicked_by(egui::PointerButton::Primary))
                                    || ((pressed || !mode.touched.is_empty())
                                        && down
                                        && at.is_some_and(|p| r.contains(p))
                                        && response.contains_pointer()))
                                && !mode.touched.contains(path)
                            {
                                mode.touched.push(path.clone());
                            }
                            mode.touched.contains(path)
                        } else {
                            false
                        };
                        let tile_fill = if touched {
                            accent()
                        } else if selected {
                            panel().lerp_to_gamma(accent(), 0.21)
                        } else if response.hovered() {
                            raised()
                        } else {
                            panel()
                        };
                        if captions.tiles || touched || selected || response.hovered() {
                            painter.rect_filled(r, 2., tile_fill);
                        }
                        if selected {
                            painter.rect_stroke(
                                r,
                                2.,
                                Stroke::new(
                                    if i == self.selected { 2_f32 } else { 1_f32 },
                                    accent(),
                                ),
                                StrokeKind::Inside,
                            );
                        }
                        let pic = if details {
                            Rect::from_min_size(r.min + vec2(4., 4.), vec2(row_thumb, h - 8.))
                        } else {
                            Rect::from_min_max(
                                r.min + vec2(1., 1.) * if compact { 2. } else { 8. },
                                r.max
                                    - vec2(
                                        if compact { 2. } else { 8. },
                                        caption_height + if compact { 3. } else { 9. },
                                    ),
                            )
                        };

                        let stack =
                            StackFace::new(&self.desk, path, self.store.pairs.contains_key(path));
                        let tile = self.nav.tiles.get(path);
                        let image_area = stack.frame(
                            painter,
                            pic,
                            tile.and_then(|t| t.as_ref().ok()).map(|t| t.size_vec2()),
                        );
                        match tile {
                            Some(Ok(tex)) => {
                                painter.image(
                                    tex.id(),
                                    image_area,
                                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                    C::WHITE,
                                );
                            }
                            Some(Err(e)) => {
                                painter.text(
                                    pic.center(),
                                    Align2::CENTER_CENTER,
                                    "Unavailable",
                                    FontId::proportional(13.),
                                    muted(),
                                );
                                response.clone().on_hover_text(e);
                            }
                            None => {
                                painter.text(
                                    pic.center(),
                                    Align2::CENTER_CENTER,
                                    decode::extension(path).to_ascii_uppercase(),
                                    FontId::monospace(13.),
                                    muted(),
                                );
                                if request.len() < 24 && !self.nav.tiles.busy() {
                                    request.push(path.clone());
                                }
                            }
                        }
                        if self.working_set.contains(path) {
                            painter_working_badge(ui.painter(), r.right_top() + vec2(-12., 12.));
                        }
                        if self.org.mark(path).is_some_and(|m| m.external_flag_conflict) {
                            response.clone().on_hover_text("Lightroom flag and rating conflict or cannot be read safely. Resolve the flag in Lightroom before writing ratings.");
                            if details && list && w <= 340. { self.org.grid_flag(path, painter, pic); }
                        }
                        if !details {
                            self.org.grid_flag(path, painter, pic);
                        }
                        let badge_area = if details && w > 340. {
                            Rect::from_min_size(r.right_center() - vec2(150., 11.), vec2(140., 24.))
                        } else {
                            pic
                        };
                        if details && (!list || w > 340.) {
                            self.org.badge(path, painter, badge_area);
                        }
                        if (details || captions.badges) && self.is_edited(path) {
                            edited_badge(painter, pic);
                        }
                        if !painting && stack.badge(painter, pic, &response) {
                            clicked = None;
                            self.desk.toggle_group(path);
                            self.org.dirty = true;
                            ui.ctx().request_repaint();
                        }
                        if list {
                            let width = (w - text_start - 8.).max(1.);
                            let text = egui::WidgetText::from(name(path)).into_galley(
                                ui,
                                Some(egui::TextWrapMode::Truncate),
                                width,
                                FontId::proportional(14.),
                            );
                            painter.galley(
                                r.left_center() + vec2(text_start, -text.size().y * 0.5),
                                text,
                                fg(),
                            );
                        } else if details {
                            let text_width =
                                (w - text_start - if w > 340. { 152. } else { 10. }).max(20.);
                            let pos = r.left_center() + vec2(text_start, -19.);
                            let columns = self.nav.facts.columns(
                                path,
                                &captions.columns,
                                self.org.mark(path),
                            );
                            let cell = text_width / columns.len().max(1) as f32;
                            let draw = |text: String,
                                        width: f32,
                                        offset: egui::Vec2,
                                        size: f32,
                                        color: C| {
                                let line = egui::WidgetText::from(text).into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    width,
                                    FontId::proportional(size),
                                );
                                painter.galley(pos + offset, line, color);
                            };
                            draw(name(path), text_width, vec2(0., 0.), 14., fg());
                            for (i, text) in columns.into_iter().enumerate() {
                                draw(
                                    text,
                                    (cell - 4.).max(1.),
                                    vec2(i as f32 * cell, 21.),
                                    12.,
                                    muted(),
                                );
                            }
                        } else {
                            let mut top = r.bottom() - caption_height;
                            if captions.badges {
                                let center = egui::pos2(r.center().x, top + line_height * 0.5);
                                self.org.grid_marks(path, painter, center, w);
                                if !painting && self.org.can_rate_grid(path) {
                                    let star_width = (w / 5.).min(18.);
                                    let hit = Rect::from_center_size(center, vec2(star_width * 5., line_height));
                                    let response = ui.interact(hit, ui.id().with(("grid-stars", i)), Sense::click())
                                        .on_hover_text("Click a star or dot to rate this photo");
                                    if response.clicked() {
                                        if let Some(position) = response.interact_pointer_pos() {
                                            rating_click = Some((path.clone(), grid_star_at(hit, position)));
                                            clicked = None;
                                        }
                                    }
                                }
                                top += line_height;
                            }
                            let mut line = |text: String, size: f32, color: C| {
                                let label = egui::WidgetText::from(text).into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    w - 14.,
                                    FontId::proportional(size),
                                );
                                painter.galley(
                                    egui::pos2(r.center().x - label.size().x / 2., top),
                                    label,
                                    color,
                                );
                                top += line_height;
                            };
                            if captions.filename {
                                line(
                                    name(path),
                                    caption_font,
                                    if selected { accent() } else { fg() },
                                );
                            }
                            for field in [captions.extra, captions.second] {
                                if field == Caption::None {
                                    continue;
                                }
                                let text = match field {
                                    Caption::Format => decode::extension(path).to_ascii_uppercase(),
                                    Caption::Folder => path.parent().map(name).unwrap_or_default(),
                                    Caption::Keywords => self
                                        .org
                                        .mark(path)
                                        .map(|m| m.keywords.join(", "))
                                        .unwrap_or_default(),
                                    Caption::Label => self
                                        .org
                                        .mark(path)
                                        .map(|m| m.label.clone())
                                        .unwrap_or_default(),
                                    Caption::Camera => self.nav.facts.caption(path),
                                    Caption::None => String::new(),
                                };
                                line(text, caption_font, muted());
                            }
                        }
                        response.on_hover_ui(|ui| {
                            ui.label(path.display().to_string());
                            if captions.hover_info {
                                let details = self.nav.facts.caption(path);
                                if !details.is_empty() {
                                    ui.label(details);
                                }
                                if let Some(mark) = self.org.mark(path) {
                                    if !mark.label.is_empty() {
                                        ui.label(&mark.label);
                                    }
                                    if !mark.keywords.is_empty() {
                                        ui.label(mark.keywords.join(", "));
                                    }
                                }
                            }
                        });
                    }
                });
            }
        });
        self.desk.scroll = painted.state.offset.y;
        if secondary.is_none()
            && !touch.multi
            && ui.rect_contains_pointer(painted.inner_rect)
            && ui.input(|i| i.pointer.secondary_clicked())
            && let Some(at) = ui.input(|i| i.pointer.interact_pos())
        {
            self.desk.popup.grid_menu(at);
        }
        if let Some(mode) = &mut self.nav.paint {
            if touch.multi || !ui.input(|i| i.focused) {
                mode.touched.clear();
            } else if !ui.input(|i| i.pointer.primary_down()) && !mode.touched.is_empty() {
                self.org
                    .paint_keywords(&mode.touched, &mode.words, mode.remove);
                mode.touched.clear();
            }
        }
        if manual
            && ui.input(|s| s.pointer.any_released())
            && let Some(src) = self.desk.tools.drag.take()
            && let Some(dst) = drop_at
        {
            self.manual_move(src, dst);
        }
        if let Some((path, stars)) = rating_click {
            let mut mark = self.org.mark(&path).cloned().unwrap_or_default();
            mark.set_stars(stars);
            self.org.save_batch(vec![(path, mark)]);
            ui.ctx().request_repaint();
        } else if let Some((i, at)) = secondary {
            self.image_context(i, at);
        } else if let Some((i, focus)) = clicked {
            self.nav.target = None;
            {
                self.choose(i, ui.input(|s| s.modifiers));
                self.nav.reveal = false;
            }
            if focus {
                self.raw_editor(ui.ctx());
            }
            ui.ctx().request_repaint();
        } else if !self.pending && !self.nav.tiles.busy() {
            let disk = || {
                if self.store.enabled
                    && (self.desk.maintenance.excluded.is_empty()
                        || (!self.nav.recursive
                            && !self
                                .desk
                                .maintenance
                                .excluded
                                .iter()
                                .any(|p| self.nav.folder.starts_with(p))))
                {
                    self.store.disk.clone()
                } else {
                    None
                }
            };
            let idle = request.is_empty();
            if idle {
                if self.busy.is_some()
                    || self.throttle
                    || self.ahead.depth == 0
                    || self.ahead.heavy(&self.store)
                {
                    return;
                }
                let wait = std::time::Duration::from_millis(150).saturating_sub(
                    self.nav
                        .scrolled
                        .elapsed()
                        .min(self.nav.last_selection.elapsed()),
                );
                if !wait.is_zero() {
                    ui.ctx().request_repaint_after(wait);
                    return;
                }
                request = self.nav.tiles.neighbors(
                    &self.paths,
                    self.nav.viewport.clone(),
                    self.nav.backwards,
                    columns,
                );
                if self.pressure {
                    request.retain(|p| self.nav.tiles.lightweight(p));
                    request.truncate(2);
                }
                if request.is_empty() {
                    // Keep the first grid responsive: sharpen only visible large
                    // tiles after the user and preview workers have become idle.
                    if !details && !self.pressure && self.desk.captions.preview_quality != 1 {
                        let edge =
                            (w.max(h - caption_height) * ui.ctx().pixels_per_point()).ceil() as u32;
                        let visible = self.nav.viewport.clone();
                        if self
                            .nav
                            .tiles
                            .upgrade_visible(ui.ctx(), &self.paths[visible], edge)
                        {
                            return;
                        }
                    }
                    if self.nav.scan.is_none()
                        && self.editor.is_none()
                        && let Some(cache) = disk()
                    {
                        let wait = std::time::Duration::from_millis(750).saturating_sub(
                            self.nav
                                .scrolled
                                .elapsed()
                                .min(self.nav.last_selection.elapsed()),
                        );
                        if wait.is_zero() {
                            self.nav.tiles.warm_session(
                                ui.ctx(),
                                &self.paths,
                                cache,
                                self.pressure,
                            );
                        } else {
                            ui.ctx().request_repaint_after(wait);
                        }
                    }
                    return;
                }
            }
            // Give fast arrow-key navigation priority over speculative work.
            // Cached grids can fill almost immediately. Avoid starting another
            // large decode while a speculative one is still occupying memory.
            let delay = std::time::Duration::from_millis(if self.pressure { 70 } else { 32 })
                .saturating_sub(self.nav.last_selection.elapsed());
            // While the selected preview is still decoding, allow a small
            // batch of independent embedded thumbnails to make progress.
            if self.busy.is_some() || self.ahead.heavy(&self.store) {
                request.retain(|p| {
                    self.nav.tiles.lightweight(p)
                        && (self.busy.is_none() || self.paths.get(self.selected) != Some(p))
                });
                if self.busy.is_some() {
                    request.truncate(6);
                }
                if request.is_empty() {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(16));
                    return;
                }
            }
            if delay.is_zero() {
                if idle {
                    self.nav.tiles.idle_batch(ui.ctx(), request, disk());
                } else {
                    self.nav.tiles.visible_batch(ui.ctx(), request, disk());
                }
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }
    }
}

impl Browser {
    fn inspect_panel(&mut self, ui: &mut Ui) {
        if self.fullscreen {
            ui.horizontal(|ui| {
                if ui.button("Exit full screen").clicked() {
                    self.fullscreen = false;
                    self.nav.focus = self.desk.return_focus;
                    self.nav.reveal = true;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
                self.slide_button(ui);
                if let Some(p) = self.paths.get(self.selected) {
                    ui.strong(name(p));
                }
                if self
                    .paths
                    .get(self.selected)
                    .is_some_and(|p| self.working_set.contains(p))
                {
                    let (r, _) = ui.allocate_exact_size(vec2(19., 19.), Sense::hover());
                    painter_working_badge(ui.painter(), r.center());
                    ui.colored_label(accent(), "Working Set");
                }
                self.summary_mark(ui);
                if self.desk.multi.len() > 1 {
                    ui.small(format!("{} selected", self.desk.multi.len()));
                }
                self.org.status(ui);
                ui.small(&self.info);
            });
        }
        if self.paths.is_empty() {
            self.clear_filter(ui);
        }
        if self.inspect.img.is_some() {
            ui.small(
                if self
                    .paths
                    .get(self.selected)
                    .is_some_and(|p| decode::raw(p))
                {
                    "Native RAW detail   ·   Fit uses the selected preview"
                } else {
                    "Native image detail"
                },
            );
        }
        if let Some(error) = &self.inspect.error {
            ui.colored_label(accent(), format!("Native detail unavailable · {error}"));
        }
        if let Some(p) = &self.photo {
            let id = self
                .frame
                .as_ref()
                .map(|f| f.id)
                .or_else(|| self.texture.as_ref().map(|t| t.id()))
                .unwrap();
            let uv = self
                .frame
                .as_ref()
                .map_or(egui::pos2(1., 1.), gpu::Frame::uv);
            let canvas = ui.available_rect_before_wrap();
            if self.slide_image(ui, id, uv, [p.img.width(), p.img.height()]) {
                return;
            }
            let swipe = self.review.ui(
                ui,
                id,
                uv,
                [p.img.width(), p.img.height()],
                self.inspect.img.as_ref(),
                self.inspect.error.is_some(),
                self.ev,
            );
            if swipe != 0 && self.paths.len() > 1 && !self.desk.popup.is_open() {
                let index = (self.selected as isize + swipe as isize)
                    .rem_euclid(self.paths.len() as isize) as usize;
                self.nav.target = None;
                self.choose(index, Default::default());
                ui.ctx().request_repaint();
                return;
            }
            if ui.rect_contains_pointer(canvas) && ui.input(|s| s.pointer.secondary_clicked()) {
                self.image_context(
                    self.selected,
                    ui.input(|s| s.pointer.interact_pos())
                        .unwrap_or(canvas.center()),
                );
            }
        } else {
            self.preview(ui, ui.available_height());
        }
    }
}
pub fn edited_badge(painter: &egui::Painter, r: Rect) {
    let badge = Rect::from_min_size(r.right_top() + vec2(-24., 3.), vec2(21., 19.));
    painter.rect_filled(badge, 2., bg());
    for (row, x) in [5., 10., 7.].into_iter().enumerate() {
        let a = badge.min + vec2(4., 4.5 + 5. * row as f32);
        painter.line_segment([a, a + vec2(13., 0.)], (1_f32, accent()));
        painter.circle_filled(a + vec2(x, 0.), 1.8, accent());
    }
}

impl Browser {
    /// Exercise normal widget interaction on a private egui surface without moving the system cursor.
    pub fn context_smoke(&mut self) {
        use egui::{Context, Event, PointerButton, RawInput};
        let test = Context::default();
        let start = self.selected;
        assert!(
            self.paths.len() > 1 && start < 2,
            "Use the public sample set"
        );
        self.desk.details = false;
        self.desk.multi = self.paths.iter().take(2).cloned().collect();
        let pos = egui::pos2(70., 90.);
        for press in [None, Some(true), Some(false)] {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 620.))),
                ..Default::default()
            };
            input.events.push(Event::PointerMoved(pos));
            if let Some(pressed) = press {
                input.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let _ = test.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.grid(ui);
                    self.render_context(ui);
                });
            });
        }
        assert_eq!(
            self.selected, 0,
            "Secondary click must select the clicked tile"
        );
        assert_eq!(
            self.desk.multi.len(),
            2,
            "Selected set must survive context actions"
        );
        assert!(
            self.desk.popup.is_open(),
            "Secondary click did not open the menu"
        );
        self.desk.popup = Default::default();
        self.image_context(start, egui::pos2(360., 220.));
        println!("Secondary click and selection checks passed");
    }
}

/// Reuse the cover texture. The sheets behind it never schedule image decodes.
#[derive(Default, Copy, Clone)]
pub(crate) struct StackFace {
    count: usize,
    position: Option<usize>,
    pair: bool,
}
impl StackFace {
    pub(crate) fn pair(position: Option<usize>) -> Self {
        Self {
            count: 2,
            position,
            pair: true,
        }
    }

    pub fn new(d: &desk::Desk, p: &Path, paired: bool) -> Self {
        let Some(g) = d.groups.get(p) else {
            return Self::default();
        };
        Self {
            count: g.len(),
            position: if d.expanded.contains(p) {
                g.iter().position(|q| q == p)
            } else {
                None
            },
            pair: paired && g.len() == 2,
        }
    }
    fn gutter(self, r: Rect) -> f32 {
        if self.count < 2 {
            0.
        } else {
            (r.height() * 0.2).clamp(12., 18.).min(r.height() * 0.4)
        }
    }
    fn layout(self, mut r: Rect, size: Option<egui::Vec2>) -> (Rect, usize, egui::Vec2) {
        r.max.y -= self.gutter(r);
        let layers = if self.position.is_some() {
            0
        } else {
            self.count.saturating_sub(1).min(2)
        };
        let gap = (r.height().min(r.width()) * 0.055).clamp(0., 5.);
        let step = vec2(gap, -gap);
        let offset = step * layers as f32;
        let area = Rect::from_min_max(r.min + vec2(0., -offset.y), r.max - vec2(offset.x, 0.));
        let image = if let Some(s) = size {
            Rect::from_center_size(
                area.center(),
                s * (area.width() / s.x).min(area.height() / s.y),
            )
        } else {
            area
        };
        (image, layers, step)
    }
    pub fn frame(self, p: &egui::Painter, r: Rect, size: Option<egui::Vec2>) -> Rect {
        let (front, layers, step) = self.layout(r, size);
        if self.position.is_some() {
            p.rect_stroke(r.expand(1.), 2., (1., accent()), StrokeKind::Inside);
        }
        for i in (1..=layers).rev() {
            let back = front.translate(step * i as f32);
            p.rect_filled(
                back,
                2.,
                panel().lerp_to_gamma(fg(), if i == 1 { 0.38 } else { 0.22 }),
            );
            p.rect_stroke(back, 2., (1., muted()), StrokeKind::Inside);
        }
        if layers > 0 {
            p.rect_filled(front.expand(1.), 1., bg());
        }
        front
    }
    pub fn badge(self, p: &egui::Painter, r: Rect, response: &egui::Response) -> bool {
        if self.count < 2 {
            return false;
        }
        let expanded = self.position.is_some();
        let label = if let Some(i) = self.position {
            format!("{} / {}", i + 1, self.count)
        } else if self.pair && r.width() >= 220. {
            "RAW + JPEG".into()
        } else if self.pair {
            String::new()
        } else {
            self.count.to_string()
        };
        let font = FontId::proportional(if self.gutter(r) < 16. { 10. } else { 12. });
        let text = p.layout_no_wrap(label, font, fg());
        let size = vec2(
            (text.size().x + if self.pair { 36. } else { 25. }).min(r.width()),
            self.gutter(r),
        );
        let badge = Rect::from_min_size(r.left_bottom() - vec2(0., size.y), size);
        let hover = response.hovered() && response.hover_pos().is_some_and(|pt| badge.contains(pt));
        if hover {
            p.rect_filled(badge, 3., raised());
        }
        let c = badge.left_center() + vec2(10., 0.);
        let direction = if expanded {
            [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
        } else {
            [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
        };
        p.line_segment([c + direction[0], c + direction[1]], (1.5, accent()));
        p.line_segment([c + direction[1], c + direction[2]], (1.5, accent()));
        if self.pair {
            let sheets = p.with_clip_rect(badge);
            for offset in [vec2(13., -1.), vec2(10., 1.)] {
                let sheet = Rect::from_center_size(c + offset, vec2(9., 7.));
                sheets.rect_filled(sheet, 1., bg());
                sheets.rect_stroke(sheet, 1., (1., fg()), StrokeKind::Inside);
            }
        }
        let at = badge.left_center() + vec2(if self.pair { 32. } else { 19. }, -text.size().y / 2.);
        p.with_clip_rect(badge).galley(at, text, fg());
        if hover {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if expanded {
                    "Collapse stack · Ctrl+Left"
                } else if self.pair {
                    "Expand RAW + JPEG · Ctrl+Right"
                } else {
                    "Expand stack · Ctrl+Right"
                });
        }
        response.clicked()
            && response
                .interact_pointer_pos()
                .is_some_and(|pt| badge.contains(pt))
    }
}
// Keep size independent of the number of columns. Stretching a row to fit
// makes the slider appear stuck between successive column changes.
fn thumbnail_width(size: f32, available: f32, compact: bool) -> f32 {
    let scale = if compact { 0.72 } else { 1. };
    let max = (300_f32 * scale).min(available);
    let min = (90_f32 * scale).min(max * 0.75);
    egui::remap_clamp(size, 90.0..=300.0, min..=max)
}

#[test]
fn thumbnail_size_changes_even_with_the_same_column_count() {
    for available in [96., 220., 868., 1390., 3200.] {
        for compact in [false, true] {
            let width = |size| thumbnail_width(size, available, compact);
            for size in 90..300 {
                assert!(width(size as f32) < width((size + 1) as f32));
            }
            assert!(width(300.) <= available);
        }
    }
}

#[test]
fn badge_never_covers_a_stacked_image() {
    for w in [64., 90., 96., 128., 168., 220., 256.] {
        let tile = Rect::from_min_size(egui::Pos2::ZERO, vec2(w, w * 0.62));
        for position in [None, Some(0)] {
            let face = StackFace {
                count: 2,
                position,
                pair: true,
            };
            for dims in [vec2(3., 2.), vec2(2., 3.), vec2(1., 1.)] {
                let (front, _, _) = face.layout(tile, Some(dims));
                assert!(front.bottom() <= tile.bottom() - face.gutter(tile) + 0.01);
            }
        }
    }
}
#[test]
fn stack_faces_keep_layers_inside_the_tile() {
    for size in [vec2(90., 55.), vec2(140., 120.), vec2(84., 46.)] {
        let r = Rect::from_min_size(egui::pos2(10., 10.), size);
        for count in [1, 2, 3, 200] {
            let face = StackFace {
                count,
                ..Default::default()
            };
            for s in [vec2(600., 400.), vec2(400., 600.)] {
                let (front, n, step) = face.layout(r, Some(s));
                assert_eq!(n, (count - 1).min(2));
                assert!(r.expand(0.01).contains_rect(front));
                assert!(
                    r.expand(0.01)
                        .contains_rect(front.translate(step * n as f32))
                );
                assert_eq!(
                    StackFace {
                        position: Some(0),
                        ..face
                    }
                    .layout(r, Some(s))
                    .1,
                    0
                );
            }
        }
    }
}

fn grid_star_at(rect: Rect, position: egui::Pos2) -> u8 {
    (((position.x - rect.left()) / (rect.width() / 5.)).floor() as i32 + 1).clamp(1, 5) as u8
}

#[test]
fn grid_star_hit_maps_each_slot_and_clamps_edges() {
    let rect = Rect::from_min_size(egui::pos2(10., 0.), vec2(90., 20.));
    for i in 0..5 {
        assert_eq!(grid_star_at(rect, egui::pos2(19. + i as f32 * 18., 10.)), i + 1);
    }
    assert_eq!(grid_star_at(rect, egui::pos2(0., 10.)), 1);
    assert_eq!(grid_star_at(rect, egui::pos2(110., 10.)), 5);
}

#[test]
fn grid_star_click_does_not_activate_overlapping_tile() {
    use egui::{Context, Event, PointerButton, RawInput};
    let ctx = Context::default();
    let mut tile_rect = Rect::NOTHING;
    let mut tile_clicked = false;
    let mut star_clicked = false;
    for press in [None, Some(true), Some(false)] {
        let position = if tile_rect.is_positive() { tile_rect.center() } else { egui::pos2(60., 60.) };
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(300., 200.))), ..Default::default() };
        input.events.push(Event::PointerMoved(position));
        if let Some(pressed) = press {
            input.events.push(Event::PointerButton { pos: position, button: PointerButton::Primary, pressed, modifiers: Default::default() });
        }
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (rect, tile) = ui.allocate_exact_size(vec2(100., 100.), Sense::click_and_drag());
                tile_rect = rect;
                let stars = Rect::from_center_size(rect.center(), vec2(90., 20.));
                let rating_pointer = ui.input(|input| input.pointer.interact_pos()).is_some_and(|p| stars.contains(p));
                if tile.clicked() && !rating_pointer { tile_clicked = true; }
                if ui.interact(stars, ui.id().with("stars"), Sense::click()).clicked() { star_clicked = true; }
            });
        });
    }
    assert!(star_clicked);
    assert!(!tile_clicked);
}
