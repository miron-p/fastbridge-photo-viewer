//! Optional browser panels. The loupe samples the existing preview texture.
//! Tag lists are built only while visible, once per catalog revision.
use super::*;
use egui::{Rect, Sense, Ui, Vec2, pos2, vec2};
use std::collections::BTreeMap;

#[derive(Default, Clone)]
struct Tags {
    revision: Option<(u64, usize)>,
    list: Arc<Vec<(String, usize)>>,
    draft: String,
}

#[derive(Default, Clone)]
struct CollectionPanel {
    library: Option<crate::collections::Library>,
    library_dirty: bool,
    draft: String,
    status: String,
    smart: bool,
    create_open: bool,
    create_source: u8,
    load_set: Option<Vec<crate::working_set::Pick>>,
    save_set: Option<String>,
    rename: Option<String>,
    delete: Option<String>,
    missing: Option<MissingScan>,
}

#[derive(Clone)]
struct MissingScan {
    name: String,
    result: Arc<std::sync::Mutex<Option<Vec<PathBuf>>>>,
}
fn scan_missing(name: String, paths: Vec<PathBuf>, ctx: egui::Context) -> MissingScan {
    let result = Arc::new(std::sync::Mutex::new(None));
    let target = result.clone();
    std::thread::spawn(move || {
        let missing = paths.into_iter().filter(|path| !path.is_file()).collect();
        if let Ok(mut slot) = target.lock() {
            *slot = Some(missing);
        }
        ctx.request_repaint();
    });
    MissingScan { name, result }
}

fn entries(m: &catalog::Mark, collections: bool) -> &[String] {
    if collections {
        &m.collections
    } else {
        &m.keywords
    }
}

fn index_tags<'a>(
    marks: impl Iterator<Item = &'a catalog::Mark>,
    collections: bool,
) -> Vec<(String, usize)> {
    let mut names = BTreeMap::new();
    for tag in marks.flat_map(|m| entries(m, collections)) {
        let row = names
            .entry(tag.to_lowercase())
            .or_insert_with(|| (tag.clone(), 0));
        row.1 += 1;
    }
    names.into_values().collect()
}

fn edit_tags(m: &mut catalog::Mark, collections: bool, names: &[String], add: bool) -> bool {
    let list = if collections {
        &mut m.collections
    } else {
        &mut m.keywords
    };
    let old = list.len();
    for name in names {
        let lower = name.to_lowercase();
        if add {
            if !list.iter().any(|t| t.to_lowercase() == lower) {
                list.push(name.clone())
            }
        } else {
            list.retain(|t| t.to_lowercase() != lower)
        }
    }
    old != list.len()
}

impl Browser {
    pub(crate) fn collection_library_cached(
        ctx: &egui::Context,
    ) -> Option<Arc<crate::collections::Library>> {
        ctx.data(|d| d.get_temp(egui::Id::new("collection-scope-library")))
    }
    fn publish_collection_scopes(ctx: &egui::Context, state: &mut CollectionPanel) {
        if let Some(library) = &state.library {
            if state.library_dirty || Self::collection_library_cached(ctx).is_none() {
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new("collection-scope-library"),
                        Arc::new(library.clone()),
                    )
                });
                state.library_dirty = false;
            }
        }
    }

    pub(crate) fn tag_panel(&mut self, ui: &mut Ui, _collections: bool) {
        let key = egui::Id::new("tag-panel");
        let mut tags = ui.data_mut(|d| d.get_temp::<Tags>(key).unwrap_or_default());
        let paths = self.org.all.as_deref().unwrap_or(&self.paths);
        let revision = (self.org.tag_revision, paths.len());
        if tags.revision != Some(revision) {
            tags.revision = Some(revision);
            tags.list = Arc::new(index_tags(
                paths.iter().filter_map(|p| self.org.mark(p)),
                false,
            ));
        }
        let count = if self.desk.multi.is_empty() {
            usize::from(self.paths.get(self.selected).is_some())
        } else {
            self.desk.multi.len()
        };
        let mut action = keyword_library(ui, &tags.list, count, self.org.editable());
        ui.small(format!("{count} selected  ·  {} in folder", paths.len()));
        ui.add_enabled_ui(count > 0 && self.org.editable(), |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut tags.draft)
                        .hint_text("New keyword")
                        .desired_width((ui.available_width() - 45.).max(40.))
                        .char_limit(500),
                );
                if ui.button("Add").clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    let mut names = vec![];
                    catalog::add(&mut names, &tags.draft);
                    action = Some((names, true));
                    tags.draft.clear();
                }
            });
        });
        let filter = &self.org.filter.keyword;
        let mut show = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(filter.is_empty(), "All keywords")
                .clicked()
            {
                show = Some(String::new())
            }
            ui.weak("Check to assign · click to filter");
        });
        ui.separator();
        if tags.list.is_empty() {
            ui.weak(if self.org.ready {
                "No entries yet"
            } else {
                "Loading catalog…"
            });
        }
        egui::ScrollArea::vertical()
            .id_salt("tags")
            .auto_shrink([false, false])
            .show_rows(ui, 20., tags.list.len(), |ui, range| {
                for i in range {
                    let (name, n) = &tags.list[i];
                    let normalized = name.to_lowercase();
                    let has = |p: &Path| {
                        self.org.mark(p).is_some_and(|m| {
                            entries(m, false)
                                .iter()
                                .any(|t| t.to_lowercase() == normalized)
                        })
                    };
                    let (some, all) = if self.desk.multi.is_empty() {
                        let selected = self.paths.get(self.selected).is_some_and(|p| has(p));
                        (selected, selected)
                    } else {
                        (
                            self.desk.multi.iter().any(|p| has(p)),
                            self.desk.multi.iter().all(|p| has(p)),
                        )
                    };
                    ui.horizontal(|ui| {
                        let mut checked = all;
                        if ui
                            .add_enabled(
                                count > 0 && self.org.editable(),
                                egui::Checkbox::without_text(&mut checked)
                                    .indeterminate(some && !all),
                            )
                            .on_hover_text(format!("Change membership for {count} selected"))
                            .changed()
                        {
                            action = Some((vec![name.clone()], checked));
                        }
                        let value = normalized;
                        let active = filter == &value;
                        if ui
                            .add_sized(
                                [(ui.available_width() - 43.).max(24.), 20.],
                                egui::Button::new(name.as_str())
                                    .selected(active)
                                    .frame(active)
                                    .truncate(),
                            )
                            .on_hover_text(name)
                            .clicked()
                        {
                            show = Some(if active { String::new() } else { value });
                        }
                        ui.small(n.to_string());
                    });
                }
            });
        if let Some(value) = show {
            self.org.filter.keyword = value;
            self.org.dirty = true;
            ui.ctx().request_repaint();
        }
        if let Some((names, add)) = action {
            for p in self.selection() {
                let mut m = self.org.mark(&p).cloned().unwrap_or_default();
                if edit_tags(&mut m, false, &names, add) {
                    self.org.save(&p, Some(m), true)
                }
            }
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(key, tags));
    }

    fn collection_selection(&self) -> Vec<PathBuf> {
        let chosen: std::collections::HashSet<_> = self.selection().into_iter().collect();
        self.paths
            .iter()
            .filter(|path| chosen.contains(*path))
            .cloned()
            .collect()
    }

    pub(crate) fn collections_panel(&mut self, ui: &mut Ui) {
        let key = egui::Id::new("named-collections-v1");
        let mut state = ui
            .data_mut(|d| d.remove_temp::<CollectionPanel>(key))
            .unwrap_or_else(|| match crate::collections::load() {
                Ok(library) => CollectionPanel {
                    library: Some(library),
                    ..Default::default()
                },
                Err(error) => CollectionPanel {
                    status: error,
                    ..Default::default()
                },
            });
        ui.horizontal(|ui| {
            if ui
                .button("New...")
                .on_hover_text("Create a named collection")
                .clicked()
            {
                state.create_open = true;
                state.draft.clear();
                state.create_source = 0;
            }
            if ui
                .button("Smart...")
                .on_hover_text("Saved searches and smart rules")
                .clicked()
            {
                state.smart = true;
            }
            if ui
                .button("Folder")
                .on_hover_text("Return to the folder source")
                .clicked()
            {
                self.restore_folder_source();
            }
        });
        if let Some(library) = &mut state.library {
            let mut action: Option<(String, Vec<PathBuf>, bool)> = None;
            let mut open = None;
            egui::ScrollArea::vertical().id_salt("named-collections").max_height(280.).show(ui, |ui| {
                for (name, paths) in &library.items {
                    ui.horizontal(|ui| {
                        let active = self.path_source.as_ref().is_some_and(|source| source.label() == format!("Collection: {name}"));
                        let response = ui.add_sized([(ui.available_width() - 100.).max(35.), 20.], egui::Button::new(name).selected(active).truncate()).on_hover_text("Browse source files; named copies remain in the collection. Drop photos here to add.");
                        ui.label(library.snapshots.get(name).map_or(paths.len(), Vec::len).to_string());
                        if response.clicked() { open = Some((name.clone(), paths.clone())); }
                        if let Some(payload) = response.dnd_release_payload::<crate::working_set::DragPhotos>() {
                            action = Some((name.clone(), payload.0.clone(), true));
                        }
                        response.context_menu(|ui| {
                            if ui.button("Add selected").clicked() { action = Some((name.clone(), self.collection_selection(), true)); ui.close_menu(); }
                            if ui.button("Remove selected files and their copies").clicked() { action = Some((name.clone(), self.collection_selection(), false)); ui.close_menu(); }
                            if ui.button("Rename...").clicked() { state.rename = Some(name.clone()); state.draft = name.clone(); ui.close_menu(); }
                            if ui.button("Delete...").clicked() { state.delete = Some(name.clone()); ui.close_menu(); }
                        });
                        if ui.small_button("+").on_hover_text("Add selected photos").clicked() { action = Some((name.clone(), self.collection_selection(), true)); }
                        ui.menu_button("...", |ui| {
                            if ui.button("Add selected").clicked() { action = Some((name.clone(), self.collection_selection(), true)); ui.close_menu(); }
                            if ui.button("Remove selected files and their copies").clicked() { action = Some((name.clone(), self.collection_selection(), false)); ui.close_menu(); }
                            if ui.button("Add Working Set (including copies)").clicked() { state.save_set = Some(name.clone()); ui.close_menu(); }
                            if ui.button("Rename…").clicked() { state.rename = Some(name.clone()); state.draft = name.clone(); ui.close_menu(); }
                            if ui.button("Delete collection…").clicked() { state.delete = Some(name.clone()); ui.close_menu(); }
                            if ui.button("Add collection to Working Set").clicked() {
                                state.load_set = Some(library.ordered(name)); ui.close_menu();
                            }
                        });
                    });
                }
            });
            if let Some(name) = state.save_set.take() {
                let mut next = library.clone();
                match next
                    .add_snapshot(&name, self.working_set.picks())
                    .and_then(|n| next.save().map(|_| n))
                {
                    Ok(n) => {
                        *library = next;
                        state.library_dirty = true;
                        state.status = format!("{n} added · {name}");
                        if self
                            .path_source
                            .as_ref()
                            .is_some_and(|source| source.label() == format!("Collection: {name}"))
                        {
                            let paths = library.items[&name].clone();
                            state.missing =
                                Some(scan_missing(name.clone(), paths.clone(), ui.ctx().clone()));
                            self.open_path_source(format!("Collection: {name}"), paths);
                        }
                    }
                    Err(error) => state.status = error,
                }
            }
            if let Some((name, paths, add)) = action {
                let mut next = library.clone();
                let n = if add {
                    next.add(&name, &paths)
                } else {
                    next.remove(&name, &paths)
                };
                match next.save() {
                    Ok(()) => {
                        *library = next;
                        state.library_dirty = true;
                        state.status =
                            format!("{} {} · {}", n, if add { "added" } else { "removed" }, name);
                        if self
                            .path_source
                            .as_ref()
                            .is_some_and(|source| source.label() == format!("Collection: {name}"))
                        {
                            let paths = library.items[&name].clone();
                            state.missing =
                                Some(scan_missing(name.clone(), paths.clone(), ui.ctx().clone()));
                            self.open_path_source(format!("Collection: {name}"), paths);
                        }
                    }
                    Err(e) => state.status = e,
                }
            }
            if let Some(name) = state.rename.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Rename {name}:"));
                    ui.text_edit_singleline(&mut state.draft);
                    if ui.button("Rename").clicked() {
                        let mut next = library.clone();
                        match next.rename(&name, &state.draft).and_then(|_| next.save()) {
                            Ok(()) => {
                                let renamed = state.draft.trim().to_owned();
                                *library = next;
                                state.library_dirty = true;
                                if self.path_source.as_ref().is_some_and(|source| {
                                    source.label() == format!("Collection: {name}")
                                }) {
                                    let paths = library.items[&renamed].clone();
                                    state.missing = Some(scan_missing(
                                        renamed.clone(),
                                        paths.clone(),
                                        ui.ctx().clone(),
                                    ));
                                    self.open_path_source(format!("Collection: {renamed}"), paths);
                                }
                                state.rename = None;
                                state.draft.clear();
                                state.status = "Collection renamed.".into();
                            }
                            Err(e) => state.status = e,
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        state.rename = None;
                    }
                });
            }
            if let Some(name) = state.delete.clone() {
                ui.label(format!(
                    "Delete collection {name}? Original files are untouched."
                ));
                ui.horizontal(|ui| {
                    if ui.button("Delete collection").clicked() {
                        let mut next = library.clone();
                        next.delete(&name);
                        match next.save() {
                            Ok(()) => {
                                *library = next;
                                state.library_dirty = true;
                                state.delete = None;
                                state.status = "Collection deleted; originals unchanged.".into();
                                if self.path_source.as_ref().is_some_and(|source| {
                                    source.label() == format!("Collection: {name}")
                                }) {
                                    self.restore_folder_source();
                                    state.missing = None;
                                }
                            }
                            Err(e) => state.status = e,
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        state.delete = None;
                    }
                });
            }
            if let Some((name, paths)) = open {
                state.missing = Some(scan_missing(name.clone(), paths.clone(), ui.ctx().clone()));
                self.open_path_source(format!("Collection: {name}"), paths);
            }
            if let Some(scan) = &state.missing {
                if self
                    .path_source
                    .as_ref()
                    .is_some_and(|source| source.label() == format!("Collection: {}", scan.name))
                {
                    let missing = scan.result.lock().ok().and_then(|result| {
                        result
                            .as_ref()
                            .map(|paths| (paths.len(), paths.first().cloned()))
                    });
                    if let Some((count, first)) = missing {
                        if let Some(old) = first {
                            ui.label(format!("{} unavailable", count));
                            ui.small(format!("Missing: {}", old.display()));
                            if ui.button("Locate this file…").clicked() {
                                if let Some(replacement) = rfd::FileDialog::new().pick_file() {
                                    let mut next = library.clone();
                                    let items = next.items.get_mut(&scan.name).unwrap();
                                    if !decode::supported(&replacement) {
                                        state.status = "Choose a supported photograph.".into();
                                    } else if next.snapshots.get(&scan.name).is_some_and(|picks| {
                                        picks.iter().any(|p| p.path == old && p.version.is_some())
                                    }) {
                                        state.status = "This file has saved versions. Reconnect its original source to preserve copy identities.".into();
                                    } else if items.contains(&replacement) {
                                        state.status =
                                            "That file is already in this collection.".into();
                                    } else if let Some(item) = items.iter_mut().find(|p| **p == old)
                                    {
                                        *item = replacement.clone();
                                        if let Some(picks) = next.snapshots.get_mut(&scan.name) {
                                            for pick in picks.iter_mut().filter(|p| p.path == old) {
                                                pick.path = replacement.clone();
                                            }
                                        }
                                        match next.save() {
                                            Ok(()) => {
                                                *library = next;
                                                state.library_dirty = true;
                                                let paths = library.items[&scan.name].clone();
                                                let name = scan.name.clone();
                                                self.open_path_source(
                                                    format!("Collection: {name}"),
                                                    paths.clone(),
                                                );
                                                state.missing = Some(scan_missing(
                                                    name,
                                                    paths,
                                                    ui.ctx().clone(),
                                                ));
                                                state.status =
                                                    "Reference updated; originals were not moved."
                                                        .into();
                                            }
                                            Err(e) => state.status = e,
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        ui.small("Checking availability…");
                    }
                }
            }
        }
        if !state.status.is_empty() {
            ui.small(&state.status);
        }
        if state.library.is_none() && ui.button("Retry loading collections").clicked() {
            match crate::collections::load() {
                Ok(library) => {
                    state.library = Some(library);
                    state.library_dirty = true;
                    state.status.clear();
                }
                Err(error) => state.status = error,
            }
        }
        if let Some(picks) = state.load_set.take() {
            match self.working_set.add_picks(&picks) {
                Ok(n) => {
                    self.sync_working_source();
                    state.status = format!("{n} added to Working Set");
                }
                Err(error) => state.status = error,
            }
        }
        Self::publish_collection_scopes(ui.ctx(), &mut state);
        ui.data_mut(|d| d.insert_temp(key, state));
    }

    pub(crate) fn collection_smart_window(&mut self, ctx: &egui::Context) {
        let key = egui::Id::new("named-collections-v1");
        let Some(mut state) = ctx.data_mut(|d| d.remove_temp::<CollectionPanel>(key)) else {
            return;
        };
        if state.create_open {
            let mut open = true;
            egui::Window::new("New collection")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.text_edit_singleline(&mut state.draft);
                    let selected = self.collection_selection();
                    ui.radio_value(
                        &mut state.create_source,
                        0,
                        format!("Selected ({})", selected.len()),
                    );
                    ui.radio_value(
                        &mut state.create_source,
                        1,
                        format!(
                            "Working Set including copies ({})",
                            self.working_set.picks().len()
                        ),
                    );
                    ui.radio_value(&mut state.create_source, 2, "Empty");
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() {
                            if let Some(library) = &mut state.library {
                                let mut next = library.clone();
                                let created = match state.create_source {
                                    0 => next.create(&state.draft, &selected),
                                    1 => {
                                        next.create_snapshot(&state.draft, self.working_set.picks())
                                    }
                                    _ => next.create(&state.draft, &[]),
                                };
                                match created.and_then(|_| next.save()) {
                                    Ok(()) => {
                                        *library = next;
                                        state.library_dirty = true;
                                        state.draft.clear();
                                        state.status = "Collection created.".into();
                                        state.create_open = false;
                                    }
                                    Err(e) => state.status = e,
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            state.create_open = false;
                        }
                    });
                });
            state.create_open &= open;
        }
        if state.smart {
            let mut open = true;
            egui::Window::new("Smart collections and search")
                .open(&mut open)
                .resizable(true)
                .show(ctx, |ui| self.smart_ui(ui));
            state.smart = open;
        }
        Self::publish_collection_scopes(ctx, &mut state);
        ctx.data_mut(|d| d.insert_temp(key, state));
    }

    pub(crate) fn preview_loupe(&mut self, ui: &mut Ui) {
        let Some(p) = &self.photo else {
            ui.weak("Select a photo");
            return;
        };
        let floating = ui.ctx().viewport_id() != egui::ViewportId::ROOT;
        let Some(id) = (if floating {
            Some(
                self.extra
                    .panel_loupe
                    .get(ui.ctx(), &p.img, self.generation, self.ev)
                    .id(),
            )
        } else {
            self.frame
                .as_ref()
                .map(|f| f.id)
                .or_else(|| self.texture.as_ref().map(|t| t.id()))
        }) else {
            return;
        };
        let key = ui.id().with("preview-loupe");
        let (mut center, mut zoom) = ui.data_mut(|d| {
            d.get_temp::<(Vec2, f32)>(key)
                .unwrap_or((Vec2::splat(0.5), 2.))
        });
        ui.horizontal_wrapped(|ui| {
            ui.small("Preview");
            for z in [1., 2., 4.] {
                ui.selectable_value(&mut zoom, z, format!("{z}×"));
            }
        });
        let (area, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            Sense::click_and_drag(),
        );
        let size =
            vec2(p.img.width() as f32, p.img.height() as f32) * zoom / ui.ctx().pixels_per_point();
        let display = area.size().min(size);
        if response.dragged() {
            center -= response.drag_delta() / size;
        }
        if response.double_clicked() {
            center = Vec2::splat(0.5)
        }
        let half = display / size * 0.5;
        center = center.clamp(half, Vec2::splat(1.) - half);
        let extent = if floating {
            Vec2::splat(1.)
        } else {
            self.frame
                .as_ref()
                .map_or(pos2(1., 1.), gpu::Frame::uv)
                .to_vec2()
        };
        let uv = Rect::from_min_max(
            ((center - half) * extent).to_pos2(),
            ((center + half) * extent).to_pos2(),
        );
        ui.painter().rect_filled(area, 0., bg());
        ui.painter().image(
            id,
            Rect::from_center_size(area.center(), display),
            uv,
            C::WHITE,
        );
        let mut pan = (Vec2::splat(0.5) - center) * size;
        if crate::panning::bars(
            ui,
            response.id,
            area,
            size,
            &mut pan,
            (size - display) * 0.5,
        ) {
            center = Vec2::splat(0.5) - pan / size;
        }
        response
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text("Drag to pan · double-click to centre. Use Review for native pixels.");
        ui.data_mut(|d| d.insert_temp(key, (center, zoom)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn membership_changes_are_local_and_case_insensitive() {
        let mut m = catalog::Mark::default();
        assert!(edit_tags(&mut m, false, &["Trees".into()], true));
        assert!(!edit_tags(&mut m, false, &["trees".into()], true));
        assert!(edit_tags(&mut m, true, &["Print".into()], true));
        let mut other = catalog::Mark::default();
        edit_tags(&mut other, false, &["trees".into()], true);
        assert_eq!(
            index_tags([&m, &other].into_iter(), false),
            vec![("Trees".into(), 2)]
        );
        assert!(edit_tags(&mut m, false, &["trees".into()], false));
        assert!(m.keywords.is_empty());
        assert_eq!(m.collections, ["Print"]);
    }
}

// A controlled vocabulary separate from photo assignments. Moving a branch
// changes only the dictionary; applying to selected photos is always explicit.
type Vocabulary = BTreeMap<String, Vec<String>>;
#[derive(Default, Clone)]
struct Keywords {
    terms: Vocabulary,
    path: String,
    aliases: String,
    selected: String,
    move_to: Option<(String, String)>,
    status: String,
    include_aliases: bool,
    include_parents: bool,
}
fn add_path(terms: &mut Vocabulary, path: &str) -> Result<String, String> {
    let parts: Vec<_> = path.split('|').map(str::trim).collect();
    if path.len() > 500
        || parts
            .iter()
            .any(|v| v.is_empty() || v.chars().any(|c| c.is_control() || c == ','))
    {
        return Err("Use nonempty terms separated by |".into());
    }
    for i in 1..=parts.len() {
        terms.entry(parts[..i].join("|")).or_default();
    }
    Ok(parts.join("|"))
}
fn reparent(terms: &mut Vocabulary, from: &str, parent: &str) -> Result<(), String> {
    let prefix = format!("{from}|");
    if !terms.contains_key(from)
        || !terms.contains_key(parent)
        || parent == from
        || parent.starts_with(&prefix)
    {
        return Err("Choose a parent outside this branch.".into());
    }
    let dest = format!("{parent}|{}", from.rsplit('|').next().unwrap_or(from));
    if terms.contains_key(&dest) {
        return Err("A branch with that name exists.".into());
    }
    let moved = terms
        .keys()
        .filter(|k| k.as_str() == from || k.starts_with(&prefix))
        .cloned()
        .collect::<Vec<_>>();
    if moved
        .iter()
        .any(|k| dest.len() + k.len() - from.len() > 500)
    {
        return Err("Resulting path is too long.".into());
    }
    for k in moved {
        let aliases = terms.remove(&k).unwrap_or_default();
        terms.insert(format!("{dest}{}", &k[from.len()..]), aliases);
    }
    Ok(())
}
fn import_terms(old: &Vocabulary, path: &Path) -> Result<Vocabulary, String> {
    let mut data = String::new();
    use std::io::Read;
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(1_048_577)
        .read_to_string(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > 1_048_576 {
        return Err("Maximum import size is 1 MiB.".into());
    }
    let mut next = old.clone();
    for line in data
        .lines()
        .map(|line| line.trim_matches('\u{feff}'))
        .filter(|line| !line.trim().is_empty())
    {
        let (path, aliases) = line.split_once('\t').unwrap_or((line, ""));
        let key = add_path(&mut next, path)?;
        catalog::add(next.entry(key).or_default(), aliases)
    }
    Ok(next)
}
fn keyword_library(
    ui: &mut Ui,
    folder: &[(String, usize)],
    count: usize,
    enabled: bool,
) -> Option<(Vec<String>, bool)> {
    let key = egui::Id::new("grainstride_keyword_dictionary");
    if ui.button("Keyword hierarchy…").clicked() {
        let mut editor = Keywords::default();
        match desk::db().and_then(|db| desk::get::<Vocabulary>(&db, "hierarchy09")) {
            Ok(terms) => editor.terms = terms,
            Err(e) => editor.status = e,
        }
        for (term, _) in folder {
            let _ = add_path(&mut editor.terms, term);
        }
        ui.data_mut(|d| d.insert_temp(key, editor));
    }
    let mut editor = ui.data_mut(|d| d.remove_temp::<Keywords>(key))?;
    let mut open = true;
    let mut result = None;
    egui::Window::new("Keyword hierarchy").open(&mut open).default_width(430.).resizable(true).show(ui.ctx(),|ui|{
  ui.small("Use | for levels. Drag a term onto a parent to move a dictionary branch. Existing photo keywords stay intact.");
  ui.horizontal_wrapped(|ui|{
    if ui.button("Import text…").clicked()&&let Some(p)=rfd::FileDialog::new().add_filter("Keywords",&["txt"]).pick_file(){
      match import_terms(&editor.terms,&p){
       Ok(v)=>{editor.terms=v;editor.status="Imported into draft. Save the dictionary to keep changes.".into()}
       Err(e)=>editor.status=e,
      }
    }
    if ui.button("Export text…").clicked()&&let Some(p)=rfd::FileDialog::new().set_file_name("Keywords.txt").save_file(){
       use std::io::Write;
       let data=editor.terms.iter().map(|(k,a)|format!("{k}\t{}\n",a.join(", "))).collect::<String>();
       editor.status=std::fs::File::create_new(p).and_then(|mut f|f.write_all(data.as_bytes())).map(|_|"Saved path, tab and aliases per line.".to_string()).unwrap_or_else(|e|e.to_string())
    }
    if ui.button("Save dictionary").clicked(){
       editor.status=desk::db().and_then(|db|desk::put(&db,"hierarchy09",&editor.terms)).map(|_|"Dictionary saved.".into()).unwrap_or_else(|e|e)
    }
  });
  let rows=editor.terms.keys().collect::<Vec<_>>();
  egui::ScrollArea::vertical().max_height(240.).show_rows(ui,21.,rows.len(),|ui,range|{
    for i in range{
      let name=rows[i];
      let level=name.matches('|').count();
      ui.horizontal(|ui|{
        ui.add_space((level.min(14)*14) as f32);
        let response=ui.add(egui::Button::new(name.rsplit('|').next().unwrap_or(name)).sense(Sense::click_and_drag()).selected(editor.selected==*name).truncate());
        if response.clicked(){editor.selected=name.clone();editor.path=name.clone();editor.aliases=editor.terms[name].join(", ")}
        if response.drag_started(){response.dnd_set_drag_payload((key,name.clone()));}
        if let Some(data)=response.dnd_release_payload::<(egui::Id,String)>()&& data.0==key{editor.move_to=Some((data.1.clone(),name.clone()));}
        response.on_hover_text(name);
      });
    }
  });
  if let Some((from,to))=editor.move_to.clone(){
   ui.label(format!("Move {from} below {to}?"));
   ui.horizontal(|ui|{
     if ui.button("Move branch").clicked(){
      editor.status=reparent(&mut editor.terms,&from,&to).map(|_|"Branch moved in draft.".into()).unwrap_or_else(|e|e);
      editor.move_to=None;editor.selected.clear();editor.path.clear();editor.aliases.clear()
     }
     if ui.button("Cancel").clicked(){editor.move_to=None}
   });
  }
  ui.add(egui::TextEdit::singleline(&mut editor.path).hint_text("Places | Belgium | Brussels"));
  ui.add(egui::TextEdit::singleline(&mut editor.aliases).hint_text("Synonyms separated by commas"));
  if ui.button("Add path or update synonyms").clicked(){
    match add_path(&mut editor.terms,&editor.path){
      Ok(path)=>{
       let mut aliases=vec![];catalog::add(&mut aliases,&editor.aliases);
       editor.terms.insert(path.clone(),aliases);editor.selected=path;editor.status="Draft updated. Save the dictionary to keep changes.".into()
      },
      Err(e)=>editor.status=e,
    }
  }
  ui.checkbox(&mut editor.include_parents,"Also assign parent paths");
  ui.checkbox(&mut editor.include_aliases,"Also assign synonyms as individual keywords");
  if let Some(aliases)=editor.terms.get(&editor.selected){
   let mut names=vec![editor.selected.clone()];
   if editor.include_parents{names.extend(editor.selected.match_indices('|').map(|(i,_)|editor.selected[..i].to_owned()))}
   if editor.include_aliases{names.extend(aliases.iter().cloned())}
   ui.label(format!("{count} photos  •  {}",names.join(", ")));
   if ui.add_enabled(enabled&&count>0,egui::Button::new("Apply these keywords")).clicked(){result=Some((names,true));editor.status="Assignments queued in catalog.".into()}
  }
  ui.small(&editor.status);
 });
    if open {
        ui.data_mut(|d| d.insert_temp(key, editor))
    }
    result
}
#[test]
fn branch_moves_preserve_aliases_and_prevent_cycles() {
    let mut tree = Vocabulary::new();
    let key = add_path(&mut tree, "Places | Europe | Belgium").unwrap();
    tree.insert(key, vec!["Belgique".into()]);
    add_path(&mut tree, "Archive").unwrap();
    assert!(reparent(&mut tree, "Places", "Places|Europe").is_err());
    reparent(&mut tree, "Places|Europe", "Archive").unwrap();
    assert_eq!(tree["Archive|Europe|Belgium"], ["Belgique"]);
}
