//! One active decode, compact per-photo draft history, one transaction on Done.
use super::*;
use develop::{Editor, Recipe};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[derive(Clone)]
pub struct Draft {
    pub stamp: develop::Stamp,
    pub(crate) photo_id: crate::metadata::PhotoId,
    pub recipe: Recipe,
    pub initial: Recipe,
    pub(crate) initial_display: Recipe,
    pub(crate) initial_exists: bool,
    undo: Vec<Recipe>,
    redo: Vec<Recipe>,
    pins: Vec<[f32; 2]>,
}
impl Draft {
    pub(crate) fn dirty(&self) -> bool { self.recipe != self.initial_display }
}
#[derive(Default)]
pub struct Session {
    pub(crate) pending_page: Option<egui::Key>,
    pub done: bool,
    pub close: bool,
    pub export: bool,
    pub filenames: bool,
    pub presets_open: bool,
    pub command: Option<usize>,
    pub drafts: BTreeMap<PathBuf, Draft>,
    pub(crate) draft_history: VecDeque<(PathBuf, usize)>,
    pub pins: Vec<[f32; 2]>,
    pub hidden: bool,
    pub(crate) film: Option<Film>,
}

impl Session {
    pub(crate) fn has_working_picks(&self) -> bool {
        self.film.as_ref().is_some_and(|film| film.picks.is_some())
    }
    // Filmstrip input runs before the canvas. Let the release frame finish
    // the stroke and its Undo entry before moving the recipe into a draft.
    pub(crate) fn page_key(&mut self, ctx: &egui::Context, mask_active: bool) -> Option<egui::Key> {
        if ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
            || ctx.input(|i| !i.focused || i.pointer.any_down())
        {
            self.pending_page = None;
            return None;
        }
        let key = self.pending_page.take().or_else(|| {
            ctx.input_mut(|input| {
                [egui::Key::PageUp, egui::Key::PageDown]
                    .into_iter()
                    .find(|key| input.consume_key(egui::Modifiers::NONE, *key))
            })
        })?;
        if mask_active {
            self.pending_page = Some(key);
            ctx.request_repaint();
            return None;
        }
        Some(key)
    }
}

// Keep the opening order even if Browse is sorting or navigating on another screen.
// The Sync group can be edited without changing either the strip or Browse.
#[derive(Default)]
pub(crate) struct Film {
    selection: Vec<PathBuf>,
    pinned: Option<Vec<PathBuf>>,
    ratings: Option<(u64, PathBuf, bool)>,
    sync: BTreeSet<PathBuf>,
    all: bool,
    position: usize,
    last_selected: usize,
    picks: Option<Vec<crate::working_set::Pick>>,
    isolated_master: bool,
}

impl Film {
    fn open(paths: &[PathBuf], file: &Path, others: &[PathBuf], hint: usize) -> Self {
        let mut film = Self {
            position: hint,
            ..Default::default()
        };
        if !others.is_empty() {
            film.sync.extend(others.iter().cloned());
            film.sync.insert(file.to_owned());
            film.selection = paths
                .iter()
                .filter(|p| film.sync.contains(*p))
                .cloned()
                .collect();
            if film.selection.len() < 2 || !film.selection.iter().any(|p| p == file) {
                film.selection = Vec::new();
            }
        }
        film.all = film.selection.is_empty();
        film
    }

    fn pin(&mut self, paths: &[PathBuf], file: &Path) {
        if self.pinned.is_some() {
            return;
        }
        let folder = if paths.iter().any(|p| p == file) {
            paths.to_vec()
        } else if self.selection.iter().any(|p| p == file) {
            self.selection.clone()
        } else {
            vec![file.to_owned()]
        };
        self.pinned = Some(folder);
    }
    fn folder<'a>(&'a self, paths: &'a [PathBuf]) -> &'a [PathBuf] {
        self.pinned.as_deref().unwrap_or(paths)
    }
    fn can_rate(&mut self, paths: &[PathBuf], file: &Path, generation: u64) -> bool {
        if self.all && self.pinned.is_none() {
            return true;
        }
        if let Some((g, p, available)) = &self.ratings
            && *g == generation
            && p == file
        {
            return *available;
        }
        // The metadata store follows Browse. Do not write an empty rating record
        // over another folder's metadata when the filmstrip stays behind.
        let available = paths.iter().any(|p| p == file);
        self.ratings = Some((generation, file.to_owned(), available));
        available
    }
    fn locate(&mut self, paths: &[PathBuf], file: &Path) -> Option<usize> {
        let list = if self.all {
            self.folder(paths)
        } else {
            &self.selection
        };
        if !list.get(self.position).is_some_and(|p| p == file) {
            self.position = list.iter().position(|p| p == file)?;
        }
        if !self.all {
            self.last_selected = self.position;
        }
        Some(self.position)
    }

    fn toggle_sync(&mut self, active: &Path, target: PathBuf) {
        self.sync.insert(active.to_owned());
        if target != active && !self.sync.remove(&target) {
            self.sync.insert(target);
        }
    }

    fn others(&self, active: &Path) -> Vec<PathBuf> {
        self.sync
            .iter()
            .filter(|p| p.as_path() != active)
            .cloned()
            .collect()
    }
}
impl Session {
    // Limit only the history of inactive photos. Never evict unsaved edits or pins.
    fn trim_drafts(&mut self, previous: &Path, active: &Path, limit: usize) {
        self.draft_history.retain(|(file, _)| file != active);
        if let Some(d) = self.drafts.get(previous) {
            let bytes = develop::stack_bytes(&d.undo) + develop::stack_bytes(&d.redo);
            if bytes > 0 {
                self.draft_history.push_back((previous.to_owned(), bytes));
            }
        }
        let mut bytes: usize = self.draft_history.iter().map(|(_, n)| *n).sum();
        while bytes > limit {
            let Some((file, cost)) = self.draft_history.pop_front() else {
                break;
            };
            bytes -= cost;
            if let Some(d) = self.drafts.get_mut(&file) {
                d.undo = Vec::new();
                d.redo = Vec::new();
            }
        }
    }
}
#[derive(Debug, PartialEq)]
pub(crate) enum Switch {
    Ready,
    Deferred,
    Failed(String),
}
impl Editor {
    pub(crate) fn use_working_strip(
        &mut self,
        picks: &[crate::working_set::Pick],
        selected: Option<&(PathBuf, Option<String>)>,
    ) {
        let paths: Vec<_> = picks.iter().map(|p| p.path.clone()).collect();
        let hint = selected
            .and_then(|(path, id)| {
                picks.iter().position(|p| {
                    &p.path == path && &p.version.as_ref().map(|v| v.id.clone()) == id
                })
            })
            .or_else(|| {
                picks
                    .iter()
                    .position(|p| p.path == self.file && p.version.is_none())
            })
            .unwrap_or(0);
        let mut film = Film::open(&paths, &self.file, &[], hint);
        film.all = true;
        film.pinned = Some(paths);
        film.picks = Some(picks.to_vec());
        self.roll.film = Some(film);
    }
    pub(crate) fn pin_strip(&mut self, paths: &[PathBuf], hint: usize, pin: bool) {
        if self
            .roll
            .film
            .as_ref()
            .is_some_and(|film| film.picks.is_some() || film.isolated_master)
        {
            return;
        }
        if pin {
            self.roll
                .film
                .get_or_insert_with(|| Film::open(paths, &self.file, &self.others, hint))
                .pin(paths, &self.file);
        } else if let Some(film) = &mut self.roll.film
            && film.pinned.take().is_some()
        {
            film.ratings = None;
        }
    }
}
impl Browser {
    pub fn edit_film(&mut self, ctx: &egui::Context) {
        self.edit_film_controls(ctx);
        // Resolve after any filmstrip switch. Never paint the previous frame
        // or a Browser exposure simulation as the new document.
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        e.opening = None;
        if e.texture.is_some() || e.named.branch.is_some() || e.recipe != e.initial_display {
            return;
        }
        let full = egui::pos2(1., 1.);
        if self.paths.get(self.selected) == Some(&e.file)
            && self.ev == 0.
            && let Some(photo) = &self.photo
        {
            let size = egui::vec2(photo.img.width() as f32, photo.img.height() as f32);
            if let Some(frame) = &self.frame {
                e.opening = Some(develop::OpeningPreview {
                    id: frame.id,
                    size,
                    uv: frame.uv(),
                });
            } else if let Some(t) = &self.texture {
                e.opening = Some(develop::OpeningPreview {
                    id: t.id(),
                    size,
                    uv: full,
                });
            }
        }
        if e.opening.is_none()
            && let Some(Ok(tile)) = self.nav.tiles.get(&e.file)
        {
            e.opening = Some(develop::OpeningPreview {
                id: tile.id(),
                size: tile.size_vec2(),
                uv: full,
            });
        }
    }

    fn edit_film_controls(&mut self, ctx: &egui::Context) {
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        if (e.named.branch.is_some() && e.roll.film.as_ref().is_none_or(|f| f.picks.is_none()))
            || e.single_paste.is_some()
            || e.output.visible()
            || e.finishing
            || e.state.framing.is_some()
        {
            e.roll.pending_page = None;
            return;
        }
        if e.named.branch.is_none() {
            if let Some(film) = &mut e.roll.film {
                if let Some(picks) = &film.picks {
                    if picks
                        .get(film.position)
                        .is_some_and(|p| p.version.is_some())
                    {
                        if let Some(index) = picks
                            .iter()
                            .position(|p| p.path == e.file && p.version.is_none())
                        {
                            film.position = index;
                            self.working_pick = Some((e.file.clone(), None));
                            e.status = "Version closed. Editing the master.".into();
                        } else {
                            // There is no master pick to represent this editor.
                            let mut master =
                                Film::open(std::slice::from_ref(&e.file), &e.file, &[], 0);
                            master.pinned = Some(vec![e.file.clone()]);
                            master.isolated_master = true;
                            e.roll.film = Some(master);
                            self.working_pick = None;
                            e.status =
                                "Version closed. Editing the master outside the Working Set picks."
                                    .into();
                        }
                    }
                }
            }
        }
        let film = e
            .roll
            .film
            .get_or_insert_with(|| Film::open(&self.paths, &e.file, &e.others, self.selected));
        let Some(i) = film.locate(&self.paths, &e.file).or_else(|| {
            if film.all && film.selection.contains(&e.file) {
                film.all = false;
                film.locate(&self.paths, &e.file)
            } else {
                None
            }
        }) else {
            e.bars(ctx, 0, 1);
            return;
        };
        let ratings = film.can_rate(&self.paths, &e.file, self.org.folder_generation());
        let n = if film.all {
            film.folder(&self.paths).len()
        } else {
            film.selection.len()
        };
        let mut next = i;
        let mut selection = None;
        let mut toggle_scope = false;
        e.bars(ctx, i, n);
        let film = e.roll.film.take().unwrap();
        let paths = if film.all {
            film.folder(&self.paths)
        } else {
            &film.selection
        };
        let can_toggle = !film.selection.is_empty();
        let all = film.all;
        match e.roll.page_key(ctx, e.state.advanced_ui.mask_drag_active()) {
            Some(egui::Key::PageUp) => next = i.saturating_sub(1),
            Some(egui::Key::PageDown) => next = (i + 1).min(n - 1),
            _ => {}
        }
        self.nav.tiles.poll(ctx);
        // The current image is more useful than the leftmost unseen tile.
        if e.texture.is_none()
            && !self.nav.tiles.busy()
            && self.nav.tiles.get(&e.file).is_none()
            && (self.photo.is_none() || self.paths.get(self.selected) != Some(&e.file))
        {
            self.nav
                .tiles
                .request(ctx, e.file.clone(), self.store.disk.clone());
        }
        egui::TopBottomPanel::bottom("develop-film")
            .frame(
                egui::Frame::NONE
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(6, 3)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 3.);
                if !e.roll.hidden {
                    let count = ((ui.available_width() / 118.) as usize).max(1);
                    let start = i.saturating_sub(count / 2).min(n.saturating_sub(count));
                    let height = if ctx.screen_rect().height() < 800. {
                        60.
                    } else {
                        82.
                    };
                    ui.horizontal(|ui| {
                        for j in start..(start + count).min(n) {
                            let path = &paths[j];
                            let (r, b) = ui.allocate_exact_size(
                                egui::vec2(114., height),
                                egui::Sense::click(),
                            );
                            let paint = ui.painter_at(r);
                            let selected = film.sync.contains(path);
                            paint.rect_filled(r, 0., if selected { raised() } else { panel() });
                            if let Some(tile) = self.nav.tiles.get(path) {
                                if let Ok(t) = tile {
                                    let size = t.size_vec2();
                                    let rect = egui::Rect::from_center_size(
                                        r.center(),
                                        size * (112. / size.x).min((height - 2.) / size.y),
                                    );
                                    paint.image(
                                        t.id(),
                                        rect,
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1., 1.),
                                        ),
                                        C::WHITE,
                                    );
                                } else {
                                    paint.text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "No preview",
                                        egui::FontId::proportional(11.),
                                        muted(),
                                    );
                                }
                            } else if !self.nav.tiles.busy() {
                                self.nav
                                    .tiles
                                    .request(ctx, path.clone(), self.store.disk.clone());
                            }
                            if e.roll.filenames
                                || film.picks.as_ref().is_some_and(|p| p[j].version.is_some())
                            {
                                paint.rect_filled(
                                    egui::Rect::from_min_max(
                                        r.left_bottom() - egui::vec2(0., 17.),
                                        r.right_bottom(),
                                    ),
                                    0.,
                                    C::from_black_alpha(185),
                                );
                                paint.with_clip_rect(r).text(
                                    r.center_bottom() - egui::vec2(0., 2.),
                                    egui::Align2::CENTER_BOTTOM,
                                    film.picks
                                        .as_ref()
                                        .and_then(|p| p[j].version.as_ref())
                                        .map_or_else(
                                            || name(path),
                                            |v| format!("{} · {}", v.label, name(path)),
                                        ),
                                    egui::FontId::proportional(11.),
                                    C::WHITE,
                                );
                            }
                            if i == j || selected {
                                paint.rect_stroke(
                                    r,
                                    0.,
                                    (2., if i == j { fg() } else { accent() }),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let is_copy =
                                film.picks.as_ref().is_some_and(|p| p[j].version.is_some());
                            let dirty = if j == i {
                                if e.named.branch.is_some() {
                                    !e.copy_unchanged()
                                } else {
                                    e.recipe != e.initial_display
                                }
                            } else if is_copy {
                                false
                            } else if path == &e.file && e.named.branch.is_some() {
                                e.master_for_pick().0 != e.initial_display
                            } else {
                                e.roll
                                    .drafts
                                    .get(path)
                                    .is_some_and(|d| d.dirty())
                            };
                            if dirty {
                                paint.circle_filled(
                                    r.right_top() + egui::vec2(-9., 9.),
                                    4.,
                                    accent(),
                                );
                            }
                            let b = b.on_hover_text(format!(
                                "{} · Ctrl-click to select for Sync",
                                film.picks
                                    .as_ref()
                                    .and_then(|p| p[j].version.as_ref())
                                    .map_or_else(
                                        || name(path),
                                        |v| format!("{} · {}", v.label, name(path))
                                    )
                            ));
                            if b.clicked() {
                                if ctx.input(|s| s.modifiers.command) {
                                    selection = Some(path.clone());
                                } else {
                                    next = j;
                                }
                            }
                            b.context_menu(|ui| {
                                if ui
                                    .add_enabled(j != i, egui::Button::new("Edit this photo"))
                                    .clicked()
                                {
                                    next = j;
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        j != i,
                                        egui::Button::new(if selected {
                                            "Remove from Sync"
                                        } else {
                                            "Select for Sync"
                                        }),
                                    )
                                    .clicked()
                                {
                                    selection = Some(path.clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                ui.checkbox(&mut e.roll.filenames, "Show filenames");
                                if ui.button("Hide filmstrip").clicked() {
                                    e.roll.hidden = true;
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    e.zoom_controls(ui);
                    ui.separator();
                    if ui
                        .button(if e.roll.hidden {
                            "Show filmstrip"
                        } else {
                            "Hide"
                        })
                        .on_hover_text("Toggle filmstrip")
                        .clicked()
                    {
                        e.roll.hidden = !e.roll.hidden;
                    }
                    if can_toggle {
                        toggle_scope = ui
                            .selectable_label(!all, "Selection")
                            .on_hover_text("Show the original Browse selection")
                            .clicked()
                            && all;
                        toggle_scope |= ui
                            .selectable_label(all, "All")
                            .on_hover_text(if film.pinned.is_some() {
                                "Show all photos in the pinned strip"
                            } else {
                                "Show all visible photos in Browse"
                            })
                            .clicked()
                            && !all;
                    }
                    if ui
                        .add_enabled(i > 0, egui::Button::new("◀"))
                        .on_hover_text("Previous photo (Page Up)")
                        .clicked()
                    {
                        next = i - 1;
                    }
                    ui.label(format!("{} / {}", i + 1, n));
                    if ui
                        .add_enabled(i + 1 < n, egui::Button::new("▶"))
                        .on_hover_text("Next photo (Page Down)")
                        .clicked()
                    {
                        next = i + 1;
                    }
                    let mut m = self.org.mark(&e.file).cloned().unwrap_or_default();
                    let old = m.clone();
                    ui.add_enabled_ui(ratings && self.org.editable(), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.;
                            for r in 1..=5 {
                                if ui
                                    .add(
                                        egui::Button::new(if r <= m.stars { "★" } else { "☆" })
                                            .frame(false),
                                    )
                                    .on_hover_text(format!("{r} stars · click again to clear"))
                                    .clicked()
                                {
                                    m.set_stars(if m.stars == r { 0 } else { r });
                                }
                            }
                            if ui.selectable_label(m.reject, "Reject").clicked() {
                                m.set_reject(!m.reject);
                            }
                        })
                    })
                    .response
                    .on_hover_text(if ratings {
                        "Ratings and rejection save immediately"
                    } else {
                        "Return to this folder in Browse to change ratings"
                    });
                    if old != m {
                        self.org.save(&e.file, Some(m), true);
                    }
                    let changed = e
                        .roll
                        .drafts
                        .values()
                        .filter(|d| d.dirty())
                        .count()
                        + usize::from(e.recipe != e.initial_display);
                    if changed > 0 {
                        ui.small(format!("{changed} unsaved"))
                            .on_hover_text("Done saves all drafts. Cancel discards them.");
                    }
                    if e.sync_count > 0 {
                        ui.small(format!("Sync · {}", e.sync_count + 1));
                    }
                    e.compare_controls(ui);
                });
            });
        let target = (next != i).then(|| paths[next].clone());
        let target_pick = (next != i)
            .then(|| film.picks.as_ref().and_then(|p| p.get(next)).cloned())
            .flatten();
        let film = e.roll.film.insert(film);
        if let Some(p) = selection {
            film.toggle_sync(&e.file, p);
            e.others = film.others(&e.file);
            e.sync_count = e.others.len();
        }
        if toggle_scope {
            let list = if all {
                &film.selection
            } else {
                film.folder(&self.paths)
            };
            if list.contains(&e.file) {
                film.all = !all;
            } else if let Some(p) = list
                .get(if all {
                    film.last_selected
                } else {
                    self.selected
                })
                .cloned()
            {
                self.switch_to_file(ctx, p, !all);
            }
        } else if let Some(pick) = target_pick {
            if self.switch_to_working_pick(ctx, &pick) == Switch::Ready {
                if let Some(film) = self.editor.as_mut().and_then(|e| e.roll.film.as_mut()) {
                    film.position = next;
                }
                if let Some(index) = self.paths.iter().position(|path| path == &pick.path) {
                    self.select(index);
                    self.working_pick = Some((
                        pick.path.clone(),
                        pick.version.as_ref().map(|v| v.id.clone()),
                    ));
                }
            }
        } else if let Some(p) = target {
            self.switch_to_file(ctx, p, all);
        }
    }
    pub(crate) fn switch_editor(&mut self, ctx: &egui::Context, next: usize) -> Switch {
        if let Some(p) = self.paths.get(next) {
            if self
                .editor
                .as_ref()
                .and_then(|e| e.roll.film.as_ref())
                .is_some_and(|f| f.isolated_master)
            {
                let why = "Reopen a Working Set pick to follow Browse.".to_owned();
                if let Some(e) = &mut self.editor {
                    e.status = why.clone();
                }
                return Switch::Failed(why);
            }
            let pick_mode = self
                .editor
                .as_ref()
                .and_then(|e| e.roll.film.as_ref())
                .and_then(|f| f.picks.as_ref());
            if let Some(picks) = pick_mode {
                let requested = self.working_pick.as_ref().filter(|(path, _)| path == p);
                let candidates: Vec<_> = picks
                    .iter()
                    .enumerate()
                    .filter(|(_, pick)| &pick.path == p)
                    .collect();
                let found = if let Some((_, id)) = requested {
                    candidates
                        .iter()
                        .find(|(_, pick)| &pick.version.as_ref().map(|v| v.id.clone()) == id)
                        .copied()
                } else {
                    candidates
                        .iter()
                        .find(|(_, pick)| pick.version.is_none())
                        .copied()
                        .or_else(|| (candidates.len() == 1).then(|| candidates[0]))
                };
                let Some((index, pick)) = found.map(|(i, p)| (i, p.clone())) else {
                    let why = "Select a specific visible Working Set pick before following Browse."
                        .to_owned();
                    if let Some(e) = &mut self.editor {
                        e.status = why.clone();
                    }
                    return Switch::Failed(why);
                };
                if self
                    .editor
                    .as_ref()
                    .and_then(|e| e.roll.film.as_ref())
                    .is_some_and(|f| f.position == index)
                {
                    return Switch::Ready;
                }
                let result = self.switch_to_working_pick(ctx, &pick);
                if result == Switch::Ready {
                    if let Some(film) = self.editor.as_mut().and_then(|e| e.roll.film.as_mut()) {
                        film.position = index;
                    }
                    self.working_pick = Some((
                        pick.path.clone(),
                        pick.version.as_ref().map(|v| v.id.clone()),
                    ));
                }
                return result;
            }
            let all = self
                .editor
                .as_ref()
                .and_then(|e| e.roll.film.as_ref())
                .is_none_or(|f| f.all || !f.selection.contains(p));
            return self.switch_to_file(ctx, p.clone(), all);
        }
        Switch::Deferred
    }
    // Build and validate the next document before touching the current editor or its drafts.
    pub(crate) fn switch_to_working_pick(
        &mut self,
        ctx: &egui::Context,
        pick: &crate::working_set::Pick,
    ) -> Switch {
        let Some(e) = self.editor.as_mut() else {
            return Switch::Deferred;
        };
        if e.state.advanced_ui.mask_drag_active()
            || e.output.visible()
            || e.finishing
            || e.exporting
            || e.state.framing.is_some()
            || e.single_paste.is_some()
            || e.sync.active()
        {
            return Switch::Deferred;
        }
        if e.named.branch.is_some() && !e.copy_unchanged() {
            e.status =
                "Save or cancel this version before selecting another Working Set pick.".into();
            return Switch::Failed(e.status.clone());
        }
        if self
            .paste_plan
            .as_deref()
            .is_some_and(|b| b.writing() && b.includes_path(&pick.path))
            || self.studio.working_reserved(&pick.path)
        {
            e.status = "This photo is busy in another operation or Develop window.".into();
            return Switch::Failed(e.status.clone());
        }
        let same = e.file == pick.path;
        let rs = self
            .engine
            .as_ref()
            .filter(|_| !self.cpu && self.desk.camera.gpu)
            .map(|g| (g.rs.clone(), g.sensor.clone()));
        let others = e
            .roll
            .film
            .as_ref()
            .map(|f| f.others(&pick.path))
            .unwrap_or_default();
        let mut new = match Editor::open_document(
            pick.path.clone(),
            ctx.clone(),
            rs,
            others,
            &self.desk.camera,
            &self.desk.output_defaults,
            None,
            if same { None } else { Some(e) },
        ) {
            Ok(new) => new,
            Err(why) => {
                e.status = why.clone();
                return Switch::Failed(why);
            }
        };
        if self
            .paste_plan
            .as_deref()
            .is_some_and(|b| b.writing() && b.includes_file(new.photo_id))
        {
            e.status = "Browse is updating this photo. Try again when the batch finishes.".into();
            return Switch::Deferred;
        }
        if same {
            if new.photo_id != e.photo_id || new.stamp != e.stamp || new.initial != e.initial || new.initial_exists != e.initial_exists {
                e.status =
                    "Photo or master settings changed. Reopen before switching picks.".into();
                return Switch::Failed(e.status.clone());
            }
            let (recipe, undo, redo, proof) = e.master_for_pick();
            new.recipe = recipe;
            new.initial_display = e.initial_display.clone();
            new.state.undo = undo;
            new.state.redo = redo;
            new.state.proof = proof;
            new.roll.pins = e.roll.pins.clone();
        } else if let Some(d) = e.roll.drafts.get(&pick.path) {
            new.recipe = d.recipe.clone();
            new.initial_display = d.initial_display.clone();
            new.state.undo = d.undo.clone();
            new.state.redo = d.redo.clone();
            new.roll.pins = d.pins.clone();
        }
        if let Some(version) = &pick.version {
            if let Err(why) = new.open_identified_copy(&version.id, version.digest) {
                e.status = format!("Could not open copy “{}”: {why}", version.label);
                return Switch::Failed(e.status.clone());
            }
        }
        // From here no fallible operation may discard the old state.
        if e.named.branch.is_some() {
            e.finish_branch(false);
        }
        if e.recipe != e.initial_display
            || !e.state.undo.is_empty()
            || !e.state.redo.is_empty()
            || !e.roll.pins.is_empty()
        {
            e.roll.drafts.insert(
                e.file.clone(),
                Draft {
                    stamp: e.stamp,
                    photo_id: e.photo_id,
                    recipe: std::mem::take(&mut e.recipe),
                    initial: std::mem::take(&mut e.initial),
                    initial_display: std::mem::take(&mut e.initial_display),
                    initial_exists: e.initial_exists,
                    undo: std::mem::take(&mut e.state.undo),
                    redo: std::mem::take(&mut e.state.redo),
                    pins: std::mem::take(&mut e.roll.pins),
                },
            );
        }
        e.roll.drafts.remove(&pick.path);
        new.roll.drafts = std::mem::take(&mut e.roll.drafts);
        new.roll.draft_history = std::mem::take(&mut e.roll.draft_history);
        new.roll.trim_drafts(&e.file, &pick.path, 16 << 20);
        new.roll.hidden = e.roll.hidden;
        new.roll.filenames = e.roll.filenames;
        new.roll.film = e.roll.film.take();
        new.show_grid = e.show_grid;
        new.alt_preview = e.alt_preview;
        new.clipping = e.clipping;
        new.copied = e.copied.take();
        new.named.reference = e.named.reference.take();
        new.named.target = e.named.target;
        let proof = new.state.proof.clone();
        new.state.inherit_panels(&mut e.state);
        new.state.proof = proof;
        self.editor = Some(new);
        ctx.request_repaint();
        Switch::Ready
    }

    fn switch_to_file(&mut self, ctx: &egui::Context, p: PathBuf, all: bool) -> Switch {
        let Some(e) = self.editor.as_mut() else {
            return Switch::Deferred;
        };
        if p == e.file {
            return Switch::Ready;
        }
        if e.state.advanced_ui.mask_drag_active() {
            // A linked window retries the current Browse selection on the
            // next pass, after the canvas handles release or loss of focus.
            if ctx.input(|i| !i.focused || !i.pointer.primary_down()) {
                ctx.request_repaint();
            }
            return Switch::Deferred;
        }
        if e.named.branch.is_some()
            || e.output.visible()
            || e.finishing
            || e.exporting
            || e.state.framing.is_some()
            || e.single_paste.is_some()
            || e.sync.active()
        {
            return Switch::Deferred;
        }
        let batch = self.paste_plan.as_deref().filter(|batch| batch.writing());
        if batch.is_some_and(|batch| batch.includes_path(&p)) {
            e.status = "Browse is updating this photo. Try again when the batch finishes.".into();
            return Switch::Deferred;
        }
        if self.studio.working_reserved(&p) {
            e.status = "Already open in another Develop window".into();
            return Switch::Failed(e.status.clone());
        }
        let others = e
            .roll
            .film
            .get_or_insert_with(|| Film::open(&self.paths, &e.file, &e.others, self.selected))
            .others(&p);
        let rs = self
            .engine
            .as_ref()
            .filter(|_| !self.cpu && self.desk.camera.gpu)
            .map(|g| (g.rs.clone(), g.sensor.clone()));
        let mut new = match Editor::open_document(
            p.clone(),
            ctx.clone(),
            rs,
            others,
            &self.desk.camera,
            &self.desk.output_defaults,
            None,
            Some(e),
        ) {
            Ok(e) => e,
            Err(msg) => {
                e.status = msg.clone();
                return Switch::Failed(msg);
            }
        };
        // A second path may refer to a target through a hard link.
        if batch.is_some_and(|batch| batch.includes_file(new.photo_id)) {
            e.status = "Browse is updating this photo. Try again when the batch finishes.".into();
            return Switch::Deferred;
        }
        let drafts = &mut e.roll.drafts;
        if e.recipe != e.initial_display
            || !e.state.undo.is_empty()
            || !e.state.redo.is_empty()
            || !e.roll.pins.is_empty()
        {
            drafts.insert(
                e.file.clone(),
                Draft {
                    recipe: std::mem::take(&mut e.recipe),
                    initial: std::mem::take(&mut e.initial),
                    initial_display: std::mem::take(&mut e.initial_display),
                    initial_exists: e.initial_exists,
                    stamp: e.stamp,
                    photo_id: e.photo_id,
                    undo: std::mem::take(&mut e.state.undo),
                    redo: std::mem::take(&mut e.state.redo),
                    pins: std::mem::take(&mut e.roll.pins),
                },
            );
        }
        if let Some(d) = drafts.remove(&p) {
            new.recipe = d.recipe;
            new.initial_display = d.initial_display;
            new.state.undo = d.undo;
            new.state.redo = d.redo;
            new.roll.pins = d.pins;
        }
        new.roll.drafts = std::mem::take(drafts);
        new.roll.draft_history = std::mem::take(&mut e.roll.draft_history);
        new.roll.trim_drafts(&e.file, &p, 16 << 20);
        new.roll.hidden = e.roll.hidden;
        new.roll.filenames = e.roll.filenames;
        new.roll.film = e.roll.film.take();
        new.roll.film.as_mut().unwrap().all = all;
        new.show_grid = e.show_grid;
        new.alt_preview = e.alt_preview;
        new.clipping = e.clipping;
        new.copied = e.copied.take();
        new.named.reference = e.named.reference.take();
        new.named.target = e.named.target;
        new.state.inherit_panels(&mut e.state);
        if self.studio.develop_views_linked() {
            new.state.link_view(&e.state);
        }
        self.editor = Some(new);
        ctx.request_repaint();
        Switch::Ready
    }
}

impl Editor {
    pub fn snapshot_controls(&mut self, ui: &mut egui::Ui) {
        self.named_controls(ui);
        ui.separator();
        let original = Recipe::default();
        let mut choice = None;
        let mut row = |ui: &mut egui::Ui, title: String, r: &Recipe, selected: bool, jump: Option<(bool, usize)>| {
            let response = ui
                .selectable_label(selected, &title)
                .on_hover_text("Click to restore. Right-click to compare.");
            #[cfg(test)]
            if let Some((redo, steps)) = jump {
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("history-test-row", redo, steps)), response.rect));
            }
            if response.clicked() {
                choice = Some((title.clone(), r.clone(), false, jump));
            }
            response.context_menu(|ui| {
                if ui.button("Use as Before").clicked() {
                    choice = Some((title, r.clone(), true, None));
                    ui.close_menu();
                }
            });
        };
        egui::CollapsingHeader::new("History")
            .default_open(true)
            .show(ui, |ui| {
                for (i, r) in self.state.redo.iter().enumerate() {
                    let prev = self.state.redo.get(i + 1).unwrap_or(&self.recipe);
                    row(ui, format!("Redo · {}", history_title(prev, r)), r, false, Some((true, self.state.redo.len() - i)));
                }
                let previous = self.state.undo.last().unwrap_or(&original);
                let current = if self.state.undo.is_empty() && self.recipe == original {
                    "Current · Original".to_owned()
                } else {
                    format!("Current · {}", history_title(previous, &self.recipe))
                };
                row(ui, current, &self.recipe, true, None);
                for (i, r) in self.state.undo.iter().enumerate().rev() {
                    let prev = i
                        .checked_sub(1)
                        .map(|j| &self.state.undo[j])
                        .unwrap_or(&original);
                    let title = if i == 0 && *r == original { "Original".to_owned() } else { format!("{}  ·  {}", i + 1, history_title(prev, r)) };
                    row(ui, title, r, false, Some((false, self.state.undo.len() - i)));
                }
                if self.recipe != original && !self.state.undo.iter().any(|r| *r == original) {
                    row(ui, "Original".into(), &original, false, None);
                }
            });
        if !self.versions.is_empty() {
            ui.collapsing("Saved edits", |ui| {
                for (i, r) in self.versions.iter().enumerate().rev() {
                    row(
                        ui,
                        format!("Version {}  ·  {:+.2} EV", i + 1, r.exposure),
                        r,
                        false,
                        None,
                    );
                }
            });
        }
        if let Some((name, r, compare, jump)) = choice {
            if compare {
                self.named.set_before(name, r);
            } else if let Some(jump) = jump {
                self.state.history_jump = Some(jump);
            } else {
                self.recipe = r;
                self.before = false;
            }
        }
    }
}

fn history_title(a: &Recipe, b: &Recipe) -> String {
    let changes = [
        a.exposure != b.exposure, a.contrast != b.contrast, a.highlights != b.highlights,
        a.shadows != b.shadows, a.whites != b.whites, a.blacks != b.blacks,
        a.temperature != b.temperature, a.tint != b.tint, a.vibrance != b.vibrance,
        a.saturation != b.saturation, a.sharpening != b.sharpening, a.radius != b.radius,
        a.detail != b.detail, a.masking != b.masking, a.luminance != b.luminance,
        a.chroma != b.chroma, a.distortion != b.distortion, a.vignette != b.vignette,
        a.ca_red != b.ca_red, a.ca_blue != b.ca_blue, a.vertical != b.vertical,
        a.horizontal != b.horizontal, a.crop != b.crop || a.turns != b.turns || a.angle != b.angle,
        a.advanced != b.advanced, a.finish_process != b.finish_process,
        a.soft_tone != b.soft_tone || a.display_chroma != b.display_chroma || a.recover != b.recover
            || a.camera_colour != b.camera_colour || a.calibration != b.calibration
            || a.refined_detail != b.refined_detail || a.process18 != b.process18,
    ].into_iter().filter(|v| *v).count();
    if changes > 1 { return "Multiple adjustments".into(); }
    if a.exposure != b.exposure {
        return format!("Exposure {:+.2} EV", b.exposure);
    }
    for (name, x, y) in [
        ("Contrast", a.contrast, b.contrast),
        ("Highlights", a.highlights, b.highlights),
        ("Shadows", a.shadows, b.shadows),
        ("Whites", a.whites, b.whites),
        ("Blacks", a.blacks, b.blacks),
        ("Temperature", a.temperature, b.temperature),
        ("Tint", a.tint, b.tint),
        ("Vibrance", a.vibrance, b.vibrance),
        ("Saturation", a.saturation, b.saturation),
        ("Sharpening", a.sharpening, b.sharpening),
        ("Sharpening detail", a.detail, b.detail),
        ("Sharpening mask", a.masking, b.masking),
        ("Luminance noise reduction", a.luminance, b.luminance),
        ("Color noise reduction", a.chroma, b.chroma),
        ("Lens distortion", a.distortion, b.distortion),
        ("Lens vignette", a.vignette, b.vignette),
        ("Red shift", a.ca_red, b.ca_red),
        ("Blue shift", a.ca_blue, b.ca_blue),
        ("Vertical perspective", a.vertical, b.vertical),
        ("Horizontal perspective", a.horizontal, b.horizontal),
    ] {
        if x != y {
            return format!("{name} {y:+.0}");
        }
    }
    if a.radius != b.radius {
        return format!("Sharpening radius {:.1}", b.radius);
    }
    if a.crop != b.crop || a.turns != b.turns || a.angle != b.angle {
        return "Crop and rotate".into();
    }
    if a.advanced != b.advanced {
        return b.advanced.history_change(&a.advanced).into();
    }
    if a.finish_process != b.finish_process { return "Vignette processing".into(); }
    "Adjustments".into()
}

#[cfg(test)]
mod history_tests {
    use super::*;
    #[test]
    fn working_pick_detection_controls_named_copy_filmstrip_fallback() {
        let mut session = Session::default();
        assert!(!session.has_working_picks());
        session.film = Some(Film::default());
        assert!(!session.has_working_picks());
        session.film.as_mut().unwrap().picks = Some(vec![crate::working_set::Pick { path: "test.nef".into(), version: None }]);
        assert!(session.has_working_picks());
    }
    #[test]
    #[ignore = "requires an isolated GRAINSTRIDE_DATA_HOME"]
    fn clicking_history_rows_moves_undo_and_redo() {
        use egui::{Event, Modifiers, PointerButton, Pos2, Rect, vec2};
        let home = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("isolated profile"));
        std::fs::create_dir_all(&home).unwrap();
        let photo = home.join("history-ui.png");
        image::RgbImage::new(8, 8).save(&photo).unwrap();
        let ctx = egui::Context::default();
        let mut editor = Editor::new(photo, ctx.clone(), None, vec![], &Default::default(), &Default::default()).unwrap();
        for exposure in [1., 2., 3.] {
            editor.state.record(editor.recipe.clone(), false);
            editor.recipe.exposure = exposure;
        }
        let mut frame = |events: Vec<Event>| {
            let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700., 700.))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| { editor.snapshot_controls(ui); });
            });
            if editor.state.history_jump.is_some() {
                assert!(editor.state.apply_history_jump(&mut editor.recipe, false));
            }
        };
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() };
        frame(vec![]);
        let at = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("history-test-row", false, 2usize)))).unwrap().center();
        frame(vec![Event::PointerMoved(at), button(at, true)]);
        frame(vec![button(at, false)]);
        frame(vec![]);
        let at = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("history-test-row", true, 2usize)))).unwrap().center();
        frame(vec![Event::PointerMoved(at), button(at, true)]);
        frame(vec![button(at, false)]);
        drop(frame);
        assert_eq!(editor.recipe.exposure, 3.);
        assert!(editor.state.redo.is_empty());
    }
    #[test]
    fn history_describes_the_last_change() {
        let mut a = Recipe::default();
        a.contrast = 14.;
        let mut b = a.clone();
        b.exposure = 0.75;
        assert_eq!(history_title(&a, &b), "Exposure +0.75 EV");
        a = b.clone();
        b.angle = 3.;
        assert_eq!(history_title(&a, &b), "Crop and rotate");
        a = b.clone();
        b.vignette = -25.;
        assert_eq!(history_title(&a, &b), "Lens vignette -25");
        a = b.clone();
        b.vertical = 18.;
        assert_eq!(history_title(&a, &b), "Vertical perspective +18");
        a = b.clone();
        b.radius = 1.7;
        assert_eq!(history_title(&a, &b), "Sharpening radius 1.7");
        a = b.clone();
        b.chroma = 15.;
        assert_eq!(history_title(&a, &b), "Color noise reduction +15");
        a = b.clone();
        b.vignette = 5.;
        b.contrast = 20.;
        assert_eq!(history_title(&a, &b), "Multiple adjustments");
    }
    #[test]
    fn descriptive_history_does_not_change_undo_or_redo() {
        let mut state = crate::camera::State::default();
        let original = Recipe::default();
        let mut edited = original.clone();
        state.record(original.clone(), false);
        edited.vignette = -20.;
        assert_eq!(history_title(&original, &edited), "Lens vignette -20");
        state.step(&mut edited, false);
        assert_eq!(edited, original);
        state.step(&mut edited, true);
        assert_eq!(edited.vignette, -20.);
    }
    #[test]
    fn history_jumps_preserve_order_redo_and_branching() {
        let mut state = crate::camera::State::default();
        let mut r = Recipe::default();
        for exposure in [1., 2., 3.] {
            state.record(r.clone(), false);
            r.exposure = exposure;
        }
        assert!(state.jump_history(&mut r, false, 2));
        assert_eq!(r.exposure, 1.);
        assert_eq!(state.redo.iter().map(|r| r.exposure).collect::<Vec<_>>(), [3., 2.]);
        assert!(!state.jump_history(&mut r, true, 3));
        assert_eq!(r.exposure, 1.);
        assert!(state.jump_history(&mut r, true, 2));
        assert_eq!(r.exposure, 3.);
        assert!(state.jump_history(&mut r, false, 2));
        state.record(r.clone(), false);
        r.exposure = 1.5;
        assert!(state.redo.is_empty());
        assert!(state.jump_history(&mut r, false, 1));
        assert_eq!(r.exposure, 1.);
    }
    #[test]
    fn history_jumps_survive_filmstrip_draft_storage() {
        let mut state = crate::camera::State::default();
        let mut recipe = Recipe::default();
        for exposure in [1., 2., 3.] {
            state.record(recipe.clone(), false);
            recipe.exposure = exposure;
        }
        assert!(state.jump_history(&mut recipe, false, 2));
        let draft = Draft { stamp: (1, 1), photo_id: (1, 1, 1, 1),
            initial: Recipe::default(), initial_display: Recipe::default(), initial_exists: false,
            recipe: recipe.clone(), undo: std::mem::take(&mut state.undo), redo: std::mem::take(&mut state.redo), pins: vec![] };
        let mut other = Recipe { exposure: -1., ..Default::default() };
        state.record(other.clone(), false);
        other.exposure = -2.;
        assert_eq!(other.exposure, -2.);
        state.undo = draft.undo;
        state.redo = draft.redo;
        recipe = draft.recipe;
        assert!(state.jump_history(&mut recipe, true, 2));
        assert_eq!(recipe.exposure, 3.);
        assert_eq!(other.exposure, -2.);
    }
    #[test]
    fn pinned_strip_survives_folder_changes_without_overwriting_other_metadata() {
        let paths = ["first/a", "first/b", "first/c"].map(PathBuf::from);
        let other = ["other/c", "other/b"].map(PathBuf::from);
        let mut f = Film::open(&paths, &paths[1], &[], 1);
        assert!(f.pinned.is_none());
        f.pin(&paths, &paths[1]);
        f.pin(&other, &paths[1]);
        let i = f.locate(&other, &paths[1]).unwrap();
        assert_eq!(f.folder(&other)[i + 1], paths[2]);
        assert!(f.can_rate(&paths, &paths[1], 7));
        assert!(!f.can_rate(&other, &paths[1], 8));
        assert!(f.can_rate(&paths, &paths[1], 9));
        f.pinned = None;
        assert_eq!(f.folder(&other), other);
        f.pin(&other, &paths[1]);
        assert_eq!(f.folder(&other), &paths[1..2]);
    }
    #[test]
    fn selection_is_in_browse_order_and_independent_of_sync_and_folder_changes() {
        let paths = ["z", "b", "c", "a", "m"].map(PathBuf::from);
        let others = [paths[3].clone(), paths[0].clone()];
        let mut film = Film::open(&paths, &paths[2], &others, 2);
        assert!(!film.all);
        assert_eq!(film.locate(&paths, &paths[2]), Some(1));
        assert_eq!(film.selection[0], paths[0]);
        assert_eq!(film.selection[2], paths[3]);
        film.toggle_sync(&paths[2], paths[3].clone());
        assert_eq!(film.others(&paths[2]), vec![paths[0].clone()]);
        assert_eq!(film.locate(&[], &paths[3]), Some(2));
        film.all = true;
        assert_eq!(film.locate(&paths, &paths[3]), Some(3));
        assert_eq!(film.locate(&paths, &paths[1]), Some(1));
        assert_eq!(film.selection[film.last_selected], paths[3]);
        film.all = false;
        assert_eq!(film.locate(&paths, &paths[1]), None);
        assert_eq!(film.locate(&paths, &paths[0]), Some(0));
    }

    #[test]
    fn single_photo_keeps_folder_navigation_even_after_selecting_for_sync() {
        let paths = ["a", "b"].map(PathBuf::from);
        let mut film = Film::open(&paths, &paths[0], &[], 0);
        film.toggle_sync(&paths[0], paths[1].clone());
        assert!(film.all && film.selection.is_empty());
        assert_eq!(film.locate(&paths, &paths[1]), Some(1));
        assert_eq!(film.others(&paths[1]), vec![paths[0].clone()]);
        assert_eq!(film.locate(&[], &paths[1]), None);
    }
    #[test]
    fn retired_drafts_keep_edits_and_pins_when_history_is_evicted() {
        let mut roll = Session::default();
        for file in ["a", "b"] {
            roll.drafts.insert(
                file.into(),
                Draft {
                    stamp: (1, 1),
                    photo_id: (1, 1, 1, 1),
                    recipe: Recipe {
                        exposure: 2.,
                        ..Default::default()
                    },
                    initial: Recipe::default(),
                    initial_display: Recipe::default(),
                    initial_exists: false,
                    undo: vec![Recipe::default()],
                    redo: vec![],
                    pins: vec![[0.5, 0.5]],
                },
            );
            roll.trim_drafts(Path::new(file), Path::new("active"), size_of::<Recipe>());
        }
        let a = &roll.drafts[Path::new("a")];
        assert_eq!(a.undo.capacity(), 0);
        assert_eq!(a.recipe.exposure, 2.);
        assert_eq!(a.pins, [[0.5, 0.5]]);
        assert_eq!(roll.drafts[Path::new("b")].undo.len(), 1);
    }
    #[test]
    fn reset_against_camera_defaults_remains_a_dirty_draft() {
        let draft = Draft {
            stamp: (1, 1), photo_id: (1, 1, 1, 1),
            recipe: Recipe::default(), initial: Recipe::default(), initial_exists: false,
            initial_display: Recipe { exposure: 1., ..Default::default() },
            undo: vec![], redo: vec![], pins: vec![],
        };
        assert_eq!(draft.recipe, draft.initial);
        assert!(draft.dirty());
    }
}

#[test]
fn full_source_film_keeps_active_position_with_subset() {
    let paths = ["a.nef", "b.nef", "c.nef"].map(PathBuf::from);
    let mut film = Film::open(&paths, &paths[1], &[paths[2].clone()], 1);
    assert!(!film.all);
    film.all = true;
    assert_eq!(film.locate(&paths, &paths[1]), Some(1));
    assert_eq!(film.folder(&paths), &paths);
}
