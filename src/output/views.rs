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
pub(crate) const BATCH: usize = 2;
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

// A schematic of the wide workspace. Painting never applies a view, looks
// up a linked recipe or opens a job. Keep the low-height variant legible.
fn sketch_panels(
    mut area: egui::Rect,
    p: &Options,
    flow: bool,
) -> (Option<egui::Rect>, egui::Rect, egui::Rect) {
    let library = (flow && p.show_library).then(|| {
        let mut list = area;
        list.max.x = area.left() + area.width() * 0.145;
        area.min.x = list.right() + 2.;
        list
    });
    let width = (area.width() - 2.) * p.inspector_width as f32 / 100.;
    let (mut settings, mut branches) = (area, area);
    if p.inspector_first {
        settings.max.x = area.left() + width;
        branches.min.x = settings.right() + 2.;
    } else {
        settings.min.x = area.right() - width;
        branches.max.x = settings.left() - 2.;
    }
    (library, branches, settings)
}

pub(crate) fn sketch(ui: &mut egui::Ui, base: usize, options: &str, rect: egui::Rect) {
    use egui::{Align2, FontId, Rect, pos2, vec2};
    let Some(p) = Options::parse(base, options) else {
        return;
    };
    if !rect.is_finite() || rect.width() < 160. || rect.height() < 76. || !ui.is_rect_visible(rect)
    {
        return;
    }
    let paint = ui.painter_at(rect);
    let visual = ui.visuals();
    let ink = visual.text_color();
    let panel = visual.widgets.inactive.bg_fill;
    let accent = visual.selection.stroke.color;
    let muted = visual.weak_text_color().gamma_multiply(0.55);
    paint.rect_filled(rect, 4., visual.extreme_bg_color);
    let mut body = rect.shrink(4.);
    let step = if p.compact { 5. } else { 7. };
    let section = |r: Rect, title: &str, selected: bool| {
        let brush = paint.with_clip_rect(r.intersect(paint.clip_rect()));
        brush.rect_filled(
            r,
            2.,
            if selected {
                visual.selection.bg_fill
            } else {
                panel
            },
        );
        if r.height() >= 10. {
            brush.text(
                r.center_top() + vec2(0., 1.),
                Align2::CENTER_TOP,
                title,
                FontId::proportional(9.),
                if selected { accent } else { ink },
            );
        }
        let mut y = r.top()
            + if r.height() >= 10. {
                15.
            } else {
                r.height() * 0.5
            };
        let mut long = true;
        while y < r.bottom() - 1. {
            let end = r.left() + r.width() * if long { 0.86 } else { 0.63 };
            brush.line_segment(
                [pos2(r.left() + 4., y), pos2(end, y)],
                (
                    1.5,
                    if selected {
                        accent.gamma_multiply(0.55)
                    } else {
                        muted
                    },
                ),
            );
            long = !long;
            y += step;
        }
    };
    if base == 4 {
        section(body, "Export history", false);
        return;
    }
    let mut header = |height: f32, title: &str, selected: bool| {
        let mut row = body;
        row.max.y = body.top() + height;
        section(row, title, selected);
        body.min.y = row.bottom() + 2.;
    };
    if base == 3 {
        header(if p.compact { 18. } else { 24. }, "Processing queue", true);
        if !p.show_history {
            body.max.y = body.min.y + 13.;
        }
        section(body, "Queue history", false);
        return;
    }
    if p.show_history {
        header(if p.compact { 12. } else { 16. }, "Queue history", false);
    }
    if p.show_library {
        header(if p.compact { 12. } else { 16. }, "Recipe toolbar", false);
    }
    let mut report = body;
    report.max.y = report.min.y
        + (body.height() * p.preview_height as f32 / 100.).clamp(11., body.height() - 15.);
    section(report, "Dry run", false);
    body.min.y = report.bottom() + 2.;
    if base == 2 {
        section(body, "Batch outputs", true);
        return;
    }
    let (library, branches, settings) = sketch_panels(body, &p, base == FLOW);
    if let Some(list) = library {
        section(
            list,
            if list.width() >= 40. {
                "Recipes"
            } else {
                "List"
            },
            false,
        );
    }
    section(settings, "Settings", true);
    if base != FLOW {
        section(branches, "Branches", false);
        return;
    }
    paint.rect_filled(branches, 2., panel);
    let chart = branches.shrink(3.);
    let point = |x: f32, y: f32| {
        pos2(
            chart.left() + chart.width() * x,
            chart.top() + chart.height() * y,
        )
    };
    let node = vec2(
        (chart.width() * 0.28).min(42.),
        (chart.height() * 0.22).min(8.),
    );
    let line = |a, b| paint.line_segment([a, b], (1., ink));
    line(point(0.5, 0.12), point(0.5, 0.42));
    line(point(0.23, 0.42), point(0.77, 0.42));
    for x in [0.23, 0.77] {
        line(point(x, 0.42), point(x, 0.87));
        paint.rect_filled(Rect::from_center_size(point(x, 0.87), node), 1., ink);
        if chart.height() > 26. {
            paint.rect_filled(Rect::from_center_size(point(x, 0.58), node), 1., accent);
        }
    }
    paint.rect_filled(Rect::from_center_size(point(0.5, 0.12), node), 1., accent);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sketch_preserves_inspector_proportion_and_branch_order() {
        for width in [210., 430.] {
            for base in [0, 1, FLOW] {
                let mut options = Options::factory(base);
                for first in [false, true] {
                    for size in [35, 65] {
                        options.inspector_first = first;
                        options.inspector_width = size;
                        let area = egui::Rect::from_min_size(
                            egui::pos2(4., 4.),
                            egui::vec2(width - 8., 16.),
                        );
                        let (list, branches, settings) =
                            sketch_panels(area, &options, base == FLOW);
                        assert_eq!(list.is_some(), base == FLOW);
                        assert!(area.contains_rect(settings) && area.contains_rect(branches));
                        assert!(!settings.intersects(branches));
                        assert_eq!(settings.right() < branches.left(), first);
                        let ratio = settings.width() / (settings.width() + branches.width());
                        assert!((ratio - size as f32 / 100.).abs() < 0.001);
                    }
                }
            }
        }
    }
    #[test]
    fn sketch_paints_without_allocating_widgets_or_resolving_recipes() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(210., 86.));
                let before = ui.cursor();
                for base in 0..NAMES.len() {
                    let mut options = Options::factory(base);
                    options.recipe = Some(u64::MAX);
                    options.show_history = true;
                    options.preview_height = 75;
                    sketch(ui, base, &serde_json::to_string(&options).unwrap(), rect);
                    sketch(ui, base, "{}", rect);
                }
                sketch(ui, NAMES.len(), "bad", rect);
                assert_eq!(ui.cursor(), before);
            });
        });
    }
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
