//! Workflow presentation preferences. Exported views contain no image paths,
//! branch contents, caption text, destination directories or client names.
use super::*;
pub(crate) const NAMES: &[&str] = &[
    "Essentials",
    "Recipe Builder",
    "Batch Processing",
    "Queue",
    "History",
    "Flowchart",
];
pub(crate) const FLOW: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Options {
    compact: bool,
    inspector_first: bool,
    inspector_width: u8,
    show_library: bool,
    show_history: bool,
    preview_height: u8,
    recipe: Option<u64>,
}
impl Options {
    fn factory(base: usize) -> Self {
        Self {
            compact: base == 2,
            inspector_first: false,
            inspector_width: match base {
                1 => 60,
                FLOW => 35,
                _ => 50,
            },
            show_library: true,
            show_history: base == 3,
            preview_height: if base == 2 { 62 } else { 28 },
            recipe: None,
        }
    }
    fn parse(base: usize, value: &str) -> Option<Self> {
        if base >= NAMES.len() {
            return None;
        }
        if value.trim().is_empty() || value.trim() == "{}" {
            return Some(Self::factory(base));
        }
        let prefs: Self = serde_json::from_str(value).ok()?;
        ((35..=65).contains(&prefs.inspector_width) && (15..=75).contains(&prefs.preview_height))
            .then_some(prefs)
    }
}
pub(crate) fn validate(base: usize, options: &str) -> bool {
    Options::parse(base, options).is_some()
}
pub(super) struct View {
    pub(super) base: usize,
    options: Options,
    pending_recipe: Option<String>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            base: 0,
            options: Options::factory(0),
            pending_recipe: None,
        }
    }
}
impl View {
    pub(super) fn compact(&self) -> bool {
        self.options.compact
    }
    pub(super) fn inspector_first(&self) -> bool {
        self.options.inspector_first
    }
    pub(super) fn inspector_width(&self) -> f32 {
        self.options.inspector_width as f32 / 100.
    }
    pub(super) fn library(&self) -> bool {
        self.options.show_library
    }
    pub(super) fn history(&self) -> bool {
        self.options.show_history
    }
    pub(super) fn preview_height(&self) -> f32 {
        self.options.preview_height as f32 / 100.
    }
    pub(super) fn take_recipe(&mut self) -> Option<String> {
        self.pending_recipe.take()
    }
    pub(super) fn pending(&self) -> Option<&str> {
        self.pending_recipe.as_deref()
    }
}

// Only resolve names inside the active local profile. No path or label is serialized.
fn reference(name: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut state = std::collections::hash_map::DefaultHasher::new();
    crate::catalog::location().hash(&mut state);
    name.hash(&mut state);
    state.finish()
}
fn resolve(key: u64, names: Vec<String>) -> Option<String> {
    let mut matching = names.into_iter().filter(|name| reference(name) == key);
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

pub(crate) fn configure(ui: &mut egui::Ui, base: usize, options: &mut String) {
    let mut p = Options::parse(base, options).unwrap_or_else(|| Options::factory(base));
    let original = p.clone();
    ui.checkbox(&mut p.compact, "Compact spacing");
    if base < 3 || base == FLOW {
        ui.checkbox(&mut p.show_library, "Show recipe toolbar");
        if base != 2 {
            ui.checkbox(&mut p.inspector_first, "Settings before branches");
            ui.add(egui::Slider::new(&mut p.inspector_width, 35..=65).text("Settings width %"));
        }
        ui.add(egui::Slider::new(&mut p.preview_height, 15..=75).text("Dry run height %"));
        ui.small("Optional local recipe. No photos, destinations or recipe contents are stored in the view.");
        egui::ComboBox::from_id_salt("workflow-view-recipe")
            .selected_text(if p.recipe.is_some() {
                "Linked recipe"
            } else {
                "Keep current recipe"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut p.recipe, None, "Keep current recipe");
                let id = ui.id().with("workflow-options-cache");
                let names = ui
                    .ctx()
                    .data(|d| d.get_temp::<Result<Vec<String>>>(id))
                    .unwrap_or_else(|| {
                        let result = Dialog::workflow_names();
                        ui.ctx().data_mut(|d| d.insert_temp(id, result.clone()));
                        result
                    });
                match names {
                    Ok(names) => {
                        if names.is_empty() {
                            ui.weak("Save a recipe in Workflow to link it.");
                        }
                        for name in names {
                            ui.selectable_value(&mut p.recipe, Some(reference(&name)), name);
                        }
                    }
                    Err(e) => {
                        ui.label(e);
                    }
                }
                if ui.button("Refresh list").clicked() {
                    ui.ctx().data_mut(|d| d.remove::<Result<Vec<String>>>(id));
                }
            });
    }
    if base != 4 {
        ui.checkbox(&mut p.show_history, "Expand queue history");
    }
    if p != original {
        *options = serde_json::to_string(&p).unwrap_or_default();
    }
}
pub(crate) fn capture(dialog: &super::Dialog) -> String {
    serde_json::to_string(&dialog.view.options).unwrap_or_default()
}
pub(crate) fn apply(dialog: &mut super::Dialog, base: usize, options: &str) {
    let Some(prefs) = Options::parse(base, options) else {
        dialog.notice = "Invalid Workflow view. The current view is unchanged.".into();
        return;
    };
    let pending_recipe = prefs
        .recipe
        .filter(|_| base < 3 || base == FLOW)
        .and_then(|key| {
            let name = Dialog::workflow_names()
                .ok()
                .and_then(|names| resolve(key, names));
            if name.is_none() {
                dialog.notice =
                    "Linked recipe not found in this profile. Choose a saved recipe.".into();
            }
            name
        });
    dialog.view = View {
        base,
        options: prefs,
        pending_recipe,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn options_do_not_contain_recipe_contents() {
        let name = "Private client wedding";
        let mut o = Options::factory(1);
        o.recipe = Some(reference(name));
        let encoded = serde_json::to_string(&o).unwrap();
        assert!(!encoded.contains(name));
        assert_eq!(Options::parse(1, &encoded), Some(o));
        assert_eq!(
            resolve(reference(name), vec![name.into()]),
            Some(name.into())
        );
        assert!(resolve(reference(name), vec!["Other".into()]).is_none());
    }
    #[test]
    fn invalid_settings_do_not_touch_workflow() {
        let mut dialog = Dialog::default();
        for i in 0..NAMES.len() {
            apply(&mut dialog, i, "");
            assert_eq!(dialog.view.base, i);
            assert!(dialog.running.is_none() && dialog.queue.is_empty() && dialog.studio.is_none());
        }
        apply(&mut dialog, 0, r#"{"photos":["private.jpg"]}"#);
        assert_eq!(dialog.view.base, FLOW);
        assert!(!validate(NAMES.len(), ""));
        let mut p = Options::factory(0);
        p.preview_height = 99;
        assert!(!validate(0, &serde_json::to_string(&p).unwrap()));
    }
}
