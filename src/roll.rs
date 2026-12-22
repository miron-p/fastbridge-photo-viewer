//! One active decode, compact per-photo draft history, one transaction on Done.
use super::*;
use develop::{Editor, Recipe};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub struct Draft {
    pub stamp: develop::Stamp,
    pub(crate) photo_id: crate::metadata::PhotoId,
    pub recipe: Recipe,
    pub initial: Recipe,
    undo: Vec<Recipe>,
    redo: Vec<Recipe>,
    pins: Vec<[f32; 2]>,
}
#[derive(Default)]
pub struct Session {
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

// Keep the opening order even if Browse is sorting or navigating on another screen.
// The Sync group can be edited without changing either the strip or Browse.
#[derive(Default)]
pub(crate) struct Film {
    selection: Vec<PathBuf>,
    sync: BTreeSet<PathBuf>,
    all: bool,
    position: usize,
    last_selected: usize,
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

    fn locate(&mut self, paths: &[PathBuf], file: &Path) -> Option<usize> {
        let list = if self.all { paths } else { &self.selection };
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
impl Browser {
    pub fn edit_film(&mut self, ctx: &egui::Context) {
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        if e.named.branch.is_some()
            || e.single_paste.is_some()
            || e.output.visible()
            || e.finishing
            || e.state.framing.is_some()
        {
            return;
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
        let n = if film.all {
            self.paths.len()
        } else {
            film.selection.len()
        };
        let mut next = i;
        let mut selection = None;
        let mut toggle_scope = false;
        e.bars(ctx, i, n);
        let film = e.roll.film.take().unwrap();
        let paths = if film.all {
            &self.paths
        } else {
            &film.selection
        };
        let can_toggle = !film.selection.is_empty();
        let all = film.all;
        if !ctx.wants_keyboard_input()
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|s| s.focused && !s.pointer.any_down())
        {
            if ctx.input_mut(|s| s.consume_key(egui::Modifiers::NONE, egui::Key::PageUp)) {
                next = i.saturating_sub(1);
            } else if ctx.input_mut(|s| s.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)) {
                next = (i + 1).min(n - 1);
            }
        }
        self.nav.tiles.poll(ctx);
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
                            if e.roll.filenames {
                                paint.rect_filled(
                                    egui::Rect::from_min_max(
                                        r.left_bottom() - egui::vec2(0., 17.),
                                        r.right_bottom(),
                                    ),
                                    0.,
                                    C::from_black_alpha(185),
                                );
                                paint.text(
                                    r.center_bottom() - egui::vec2(0., 2.),
                                    egui::Align2::CENTER_BOTTOM,
                                    name(path),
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
                            let dirty = if j == i {
                                e.recipe != e.initial
                            } else {
                                e.roll
                                    .drafts
                                    .get(path)
                                    .is_some_and(|d| d.recipe != d.initial)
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
                                name(path)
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
                            .on_hover_text("Show all visible photos in Browse")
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
                    ui.add_enabled_ui(self.org.editable(), |ui| {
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
                                    m.stars = if m.stars == r { 0 } else { r };
                                }
                            }
                            ui.toggle_value(&mut m.reject, "Reject");
                        })
                    })
                    .response
                    .on_hover_text("Ratings and rejection save immediately");
                    if old != m {
                        self.org.save(&e.file, Some(m), true);
                    }
                    let changed = e
                        .roll
                        .drafts
                        .values()
                        .filter(|d| d.recipe != d.initial)
                        .count()
                        + usize::from(e.recipe != e.initial);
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
        let film = e.roll.film.insert(film);
        if let Some(p) = selection {
            film.toggle_sync(&e.file, p);
            e.others = film.others(&e.file);
            e.sync_count = e.others.len();
        }
        if toggle_scope {
            let list = if all { &film.selection } else { &self.paths };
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
        } else if let Some(p) = target {
            self.switch_to_file(ctx, p, all);
        }
    }
    pub(crate) fn switch_editor(&mut self, ctx: &egui::Context, next: usize) {
        if let Some(p) = self.paths.get(next) {
            let all = self
                .editor
                .as_ref()
                .and_then(|e| e.roll.film.as_ref())
                .is_none_or(|f| f.all || !f.selection.contains(p));
            self.switch_to_file(ctx, p.clone(), all);
        }
    }
    fn switch_to_file(&mut self, ctx: &egui::Context, p: PathBuf, all: bool) {
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        if e.named.branch.is_some()
            || e.output.visible()
            || e.finishing
            || e.exporting
            || e.state.framing.is_some()
            || e.single_paste.is_some()
            || e.sync.active()
            || p == e.file
        {
            return;
        }
        if self.studio.working_reserved(&p) {
            e.status = "Already open in another Develop window".into();
            return;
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
        let mut new = match Editor::new(
            p.clone(),
            ctx.clone(),
            rs,
            others,
            &self.desk.camera,
            &self.desk.output_defaults,
        ) {
            Ok(e) => e,
            Err(msg) => {
                e.status = msg;
                return;
            }
        };
        if develop::same_photo(e.photo_id, new.photo_id)
            || e.roll.drafts.iter().any(|(path, draft)| {
                path != &p && develop::same_photo(draft.photo_id, new.photo_id)
            })
        {
            e.status = "This photo is already open under another filename.".into();
            return;
        }
        if e.roll.drafts.get(&p).is_some_and(|d| {
            d.photo_id != new.photo_id || d.stamp != new.stamp || d.initial != new.initial
        }) {
            e.status = "File changed since editing. Cancel and reopen.".into();
            return;
        }
        let drafts = &mut e.roll.drafts;
        if e.recipe != e.initial
            || !e.state.undo.is_empty()
            || !e.state.redo.is_empty()
            || !e.roll.pins.is_empty()
        {
            drafts.insert(
                e.file.clone(),
                Draft {
                    recipe: std::mem::take(&mut e.recipe),
                    initial: std::mem::take(&mut e.initial),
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
    }
}

impl Editor {
    pub fn snapshot_controls(&mut self, ui: &mut egui::Ui) {
        self.named_controls(ui);
        ui.collapsing("Edit history", |ui| {
            for (i, r) in self.state.undo.iter().enumerate().rev() {
                if ui
                    .small_button(format!("Set step {} as Before", i + 1))
                    .clicked()
                {
                    self.named.set_before(format!("Step {}", i + 1), r.clone());
                }
                if ui
                    .button(format!(
                        "Step {}  ·  EV {:+.2}   Angle {:+.2}°",
                        i + 1,
                        r.exposure,
                        r.angle
                    ))
                    .clicked()
                {
                    self.recipe = r.clone();
                    self.before = false;
                }
            }
        });
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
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
}
