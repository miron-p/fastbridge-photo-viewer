//! One active decode, compact per-photo draft history, one transaction on Done.
use super::*;
use develop::{Editor, Recipe};
use std::collections::{BTreeMap, VecDeque};
pub struct Draft {
    pub stamp: develop::Stamp,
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
    pub snapshots: BTreeMap<String, Recipe>,
    pub title: String,
    pub loaded: bool,
    pub(crate) snapshot_error: Option<String>,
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
        if e.output.visible() || e.finishing || e.state.framing.is_some() {
            return;
        }
        let i = if self.paths.get(self.selected) == Some(&e.file) {
            self.selected
        } else {
            self.paths
                .iter()
                .position(|p| p == &e.file)
                .unwrap_or(self.selected)
        };
        let n = self.paths.len();
        if n == 0 {
            return;
        }
        let mut next = i;
        let mut selection = None;
        e.bars(ctx, i, n);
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
                            let path = &self.paths[j];
                            let (r, b) = ui.allocate_exact_size(
                                egui::vec2(114., height),
                                egui::Sense::click(),
                            );
                            let paint = ui.painter_at(r);
                            let selected = self.desk.multi.contains(path);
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
                    if ui.add_enabled(i > 0, egui::Button::new("◀")).clicked() {
                        next = i - 1;
                    }
                    ui.label(format!("{} / {}", i + 1, n));
                    if ui.add_enabled(i + 1 < n, egui::Button::new("▶")).clicked() {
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
                        ui.small(format!("{} selected", e.sync_count + 1));
                    }
                    e.compare_controls(ui);
                });
            });
        if let Some(p) = selection {
            self.desk.multi.insert(e.file.clone());
            if p != e.file && !self.desk.multi.remove(&p) {
                self.desk.multi.insert(p);
            }
            e.others = self
                .desk
                .multi
                .iter()
                .filter(|p| **p != e.file)
                .cloned()
                .collect();
            e.sync_count = e.others.len();
        }
        if next == i {
            return;
        }
        let p = self.paths[next].clone();
        let others = self
            .desk
            .multi
            .iter()
            .filter(|a| **a != p)
            .cloned()
            .collect();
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
        if e.roll.drafts.get(&p).is_some_and(|d| d.stamp != new.stamp) {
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
        new.show_grid = e.show_grid;
        new.alt_preview = e.alt_preview;
        new.clipping = e.clipping;
        new.state.inherit_panels(&mut e.state);
        self.editor = Some(new);
        ctx.request_repaint();
    }
}

impl Editor {
    pub fn snapshot_controls(&mut self, ui: &mut egui::Ui) {
        let key = format!("snapshot08/{:?}/{:?}", catalog::key(&self.file), self.stamp);
        if !self.roll.loaded {
            self.roll.loaded = true;
            let snapshots = desk::db()
                .and_then(|db| desk::get::<BTreeMap<String, Recipe>>(&db, &key))
                .and_then(|m| {
                    for r in m.values() {
                        r.check_ranges()?;
                    }
                    Ok(m)
                });
            match snapshots {
                Ok(m) => {
                    self.roll.snapshots = m;
                    self.roll.snapshot_error = None;
                }
                Err(e) => self.roll.snapshot_error = Some(e),
            }
        }
        ui.strong("Snapshots");
        if let Some(e) = &self.roll.snapshot_error {
            ui.label(format!("Cannot read snapshots. Originals retained. {e}"));
            return;
        }
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.roll.title)
                    .hint_text("Snapshot name")
                    .desired_width(140.)
                    .char_limit(64),
            );
            let name = self.roll.title.trim();
            if ui
                .add_enabled(
                    !name.is_empty()
                        && self.roll.snapshots.len() < 32
                        && !self.roll.snapshots.contains_key(name),
                    egui::Button::new("Save now"),
                )
                .on_hover_text("Saved independently of Done and Cancel")
                .clicked()
            {
                self.roll
                    .snapshots
                    .insert(name.to_owned(), self.recipe.clone());
                self.roll.title.clear();
                changed = true;
            }
        });
        let mut remove = None;
        for (k, v) in &self.roll.snapshots {
            ui.horizontal(|ui| {
                if ui.selectable_label(self.recipe == *v, k).clicked()
                    && let Ok(valid) = v.clone().validate()
                {
                    self.recipe = valid;
                    self.before = false;
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove snapshot")
                    .clicked()
                {
                    remove = Some(k.clone());
                }
            });
        }
        if let Some(k) = remove {
            self.roll.snapshots.remove(&k);
            changed = true;
        }
        if changed
            && let Err(e) = desk::db().and_then(|c| desk::put(&c, &key, &self.roll.snapshots))
        {
            self.status = e;
            self.roll.loaded = false;
        }
        ui.collapsing("Edit history", |ui| {
            for (i, r) in self.state.undo.iter().enumerate().rev() {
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
    fn retired_drafts_keep_edits_and_pins_when_history_is_evicted() {
        let mut roll = Session::default();
        for file in ["a", "b"] {
            roll.drafts.insert(
                file.into(),
                Draft {
                    stamp: (1, 1),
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
