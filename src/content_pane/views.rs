//! Content 2 has its own view library, shared by its docked and detached forms.
//! Persist presentation only. Never capture the folder, filter or selection.
use crate::{desk, egui};
use serde::{Deserialize, Serialize};

const KEY: &str = "content2-views-v1";
const LIMIT: usize = 32;
const MODES: [Mode; 3] = [Mode::Grid, Mode::Details, Mode::Filmstrip];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) enum Mode {
    #[default]
    Grid,
    Details,
    Filmstrip,
}
impl Mode {
    fn title(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::Details => "Details",
            Self::Filmstrip => "Filmstrip",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    mode: Mode,
    edge: f32,
    reverse: bool,
    names: bool,
    badges: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            mode: Mode::Grid,
            edge: 110.,
            reverse: false,
            names: true,
            badges: true,
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    saved: Vec<(String, Layout)>,
    // A built-in can be the default with its own size and display options.
    initial: Layout,
    named: Option<String>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name == name.trim()
        && name.chars().count() <= 40
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        && !MODES.iter().any(|m| name.eq_ignore_ascii_case(m.title()))
}
impl Library {
    fn find(&self, name: &str) -> Option<Layout> {
        self.saved.iter().find(|(n, _)| n == name).map(|(_, l)| *l)
    }
    fn startup(&self) -> Layout {
        self.named
            .as_deref()
            .and_then(|n| self.find(n))
            .unwrap_or(self.initial)
    }
    fn check(&self) -> Result<(), String> {
        if self.saved.len() > LIMIT {
            return Err("Save up to 32 views. Delete a view to make room.".into());
        }
        let mut names = std::collections::HashSet::new();
        for (name, layout) in &self.saved {
            if !valid_name(name) || !names.insert(name.to_lowercase()) {
                return Err(
                    "Choose a unique view name of up to 40 characters without path separators."
                        .into(),
                );
            }
            if !(80.0..=225.).contains(&layout.edge) {
                return Err("Invalid thumbnail size.".into());
            }
        }
        if !(80.0..=225.).contains(&self.initial.edge)
            || self
                .named
                .as_deref()
                .is_some_and(|n| self.find(n).is_none())
        {
            return Err("Invalid default Content 2 view.".into());
        }
        Ok(())
    }
    fn load(db: &rusqlite::Connection) -> Result<Self, String> {
        let library: Self = desk::get(db, KEY)?;
        library.check()?;
        Ok(library)
    }
    fn replace(&self, db: &mut rusqlite::Connection, next: &Self) -> Result<(), String> {
        next.check()?;
        let tx = db.transaction().map_err(|e| e.to_string())?;
        if Self::load(&tx)? != *self {
            return Err("Views changed in another window. Reload views before saving.".into());
        }
        desk::put(&tx, KEY, next)?;
        tx.commit().map_err(|e| e.to_string())
    }
    fn delete(&mut self, name: &str) {
        self.saved.retain(|(n, _)| n != name);
        if self.named.as_deref() == Some(name) {
            self.named = None;
        }
    }
}

#[derive(Default)]
pub(super) struct Views {
    library: Option<Box<Library>>,
    current: Layout,
    selected: Option<String>,
    draft: String,
    confirm_delete: bool,
    error: Option<String>,
}
impl Views {
    pub(super) fn mode(&self) -> Mode {
        self.current.mode
    }
    pub(super) fn badges(&self) -> bool {
        self.current.badges
    }
    pub(super) fn names(&self) -> bool {
        self.current.names
    }

    fn load(&mut self) {
        match desk::db().and_then(|db| Library::load(&db)) {
            Ok(library) => {
                self.current = library.startup();
                self.selected = library.named.clone();
                self.library = Some(Box::new(library));
                self.error = None;
            }
            Err(message) => {
                self.library = Some(Box::default());
                self.error = Some(message);
            }
        }
        self.confirm_delete = false;
    }
    fn save(&mut self, next: Library, selected: Option<String>) {
        let Some(old) = &self.library else { return };
        match desk::db().and_then(|mut db| old.replace(&mut db, &next)) {
            Ok(()) => {
                self.library = Some(Box::new(next));
                self.selected = selected;
                self.error = None;
                self.draft.clear();
                self.confirm_delete = false;
            }
            Err(message) => self.error = Some(message),
        }
    }
    fn menu(&mut self, ui: &mut egui::Ui) {
        ui.set_width(218.);
        let Some(library) = self.library.as_deref() else {
            return;
        };
        let modified = self
            .selected
            .as_deref()
            .and_then(|n| library.find(n))
            .is_some_and(|l| l != self.current);
        ui.strong("Content 2 views");
        if !library.saved.is_empty() {
            egui::ScrollArea::vertical()
                .max_height(122.)
                .show(ui, |ui| {
                    for (n, layout) in &library.saved {
                        let mut title = n.to_owned();
                        if library.named.as_ref() == Some(n) {
                            title.push_str(" · default");
                        }
                        let active = self.selected.as_ref() == Some(n);
                        if active && modified {
                            title.push_str(" *");
                        }
                        if ui
                            .add(
                                egui::Button::new(title.as_str())
                                    .selected(active)
                                    .truncate(),
                            )
                            .on_hover_text(title.as_str())
                            .clicked()
                        {
                            self.current = *layout;
                            self.selected = Some(n.clone());
                            self.confirm_delete = false;
                            ui.close_menu();
                        }
                    }
                });
        }
        ui.checkbox(&mut self.current.names, "Show filenames");
        ui.checkbox(&mut self.current.badges, "Show badges");
        if ui.button("Reset to built-in layout").clicked() {
            self.current = Layout {
                mode: self.current.mode,
                ..Default::default()
            };
            self.selected = None;
            self.confirm_delete = false;
            ui.close_menu();
            return;
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut self.draft)
                .hint_text("New view name")
                .char_limit(40)
                .desired_width(206.),
        );
        if ui
            .add_enabled(
                !self.draft.trim().is_empty(),
                egui::Button::new("Save as new view"),
            )
            .clicked()
        {
            let name = self.draft.trim().to_owned();
            let mut next = library.clone();
            next.saved.push((name.clone(), self.current));
            self.save(next, Some(name));
            return;
        }
        if let Some(name) = self.selected.clone() {
            if ui.button("Update selected view").clicked() {
                let mut next = library.clone();
                if let Some((_, layout)) = next.saved.iter_mut().find(|(n, _)| n == &name) {
                    *layout = self.current;
                    self.save(next, Some(name));
                }
                return;
            }
            if self.confirm_delete {
                ui.add(egui::Label::new(format!("Delete “{name}”?")).truncate());
                if ui.button("Confirm delete").clicked() {
                    let mut next = library.clone();
                    next.delete(&name);
                    self.save(next, None);
                    return;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_delete = false;
                }
            } else if ui.button("Delete selected view…").clicked() {
                self.confirm_delete = true;
            }
        }
        let changed = self
            .selected
            .as_deref()
            .and_then(|n| library.find(n))
            .is_some_and(|l| l != self.current);
        if ui
            .add_enabled(!changed, egui::Button::new("Set as default"))
            .on_disabled_hover_text("Update the selected view or save a new one first.")
            .clicked()
        {
            let mut next = library.clone();
            next.named = self.selected.clone();
            if next.named.is_none() {
                next.initial = self.current;
            }
            self.save(next, self.selected.clone());
            return;
        }
        let title = library
            .named
            .as_deref()
            .unwrap_or(library.initial.mode.title());
        ui.add(egui::Label::new(format!("Default · {title}")).truncate());
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Reload views").clicked() {
                self.load();
            }
        }
    }
    pub(super) fn bar(&mut self, ui: &mut egui::Ui, edge: &mut f32, reverse: &mut bool) {
        if self.library.is_none() {
            self.load();
        } else {
            if edge.is_finite() {
                self.current.edge = edge.clamp(80., 225.);
            }
            self.current.reverse = *reverse;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for mode in MODES {
                ui.selectable_value(&mut self.current.mode, mode, mode.title());
            }
            let menu = ui.menu_button(
                if self.error.is_some() {
                    "Views !"
                } else {
                    "Views…"
                },
                |ui| self.menu(ui),
            );
            if menu.inner.is_none() {
                self.confirm_delete = false;
            }
            if let Some(n) = &self.selected {
                menu.response.on_hover_text(n.as_str());
            }
        });
        *edge = self.current.edge;
        *reverse = self.current.reverse;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_saved_views_update_and_default_without_capturing_content() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)",
            [],
        )
        .unwrap();
        desk::put(&db, "prefs", &"other window").unwrap();
        let original = Library::load(&db).unwrap();
        let mut library = original.clone();
        library.saved.push((
            "Culling".into(),
            Layout {
                mode: Mode::Filmstrip,
                edge: 180.,
                reverse: true,
                names: false,
                badges: true,
            },
        ));
        library.saved.push((
            "Sorting".into(),
            Layout {
                mode: Mode::Details,
                ..Default::default()
            },
        ));
        library.named = Some("Culling".into());
        original.replace(&mut db, &library).unwrap();
        let loaded = Library::load(&db).unwrap();
        assert_eq!(loaded.startup(), library.saved[0].1);
        assert!(original.replace(&mut db, &original).is_err());
        library.saved[0].1.badges = false;
        loaded.replace(&mut db, &library).unwrap();
        let updated = Library::load(&db).unwrap();
        assert!(!updated.startup().badges);
        library.delete("Culling");
        updated.replace(&mut db, &library).unwrap();
        let reopened = Library::load(&db).unwrap();
        assert_eq!(reopened.startup(), Layout::default());
        assert_eq!(reopened.find("Sorting").unwrap().mode, Mode::Details);
        assert_eq!(desk::get::<String>(&db, "prefs").unwrap(), "other window");
        let data = serde_json::to_string(&reopened).unwrap();
        for field in ["folder", "search", "selection", "path"] {
            assert!(!data.contains(field));
        }
    }

    #[test]
    fn invalid_or_duplicate_names_bad_sizes_and_stale_defaults_are_rejected() {
        for name in [
            "",
            "grid",
            " DETAILS",
            "Filmstrip",
            "a\nb",
            "folder/photo",
            "C:\\photos",
        ] {
            assert!(!valid_name(name));
        }
        let mut library = Library::default();
        library.saved.push(("Proof".into(), Layout::default()));
        library.saved.push(("proof".into(), Layout::default()));
        assert!(library.check().is_err());
        library.saved.pop();
        for bad in [79., 226., f32::NAN, f32::INFINITY] {
            library.saved[0].1.edge = bad;
            assert!(library.check().is_err());
        }
        library.saved.clear();
        library.named = Some("Missing".into());
        assert!(library.check().is_err());
        let mut data = serde_json::to_value(Layout::default()).unwrap();
        data["search"] = "private".into();
        assert!(serde_json::from_value::<Layout>(data).is_err());
    }
}
