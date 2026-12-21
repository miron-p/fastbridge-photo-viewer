//! Only layout choices belong here. No paths, profile selections, adjustments or images.
use super::{
    Recipe, egui,
    panels::{GROUPS, Layout, Layouts},
};
pub(crate) const NAMES: &[&str] = &[
    "Essentials",
    "Full Editing",
    "Minimal",
    "Colour",
    "Retouching",
    "Detail",
    "Masking",
    "Before & After",
    "Soft Proofing",
];
const TOOLS: [&str; 12] = [
    "Edit",
    "Crop",
    "Straighten",
    "Corrections",
    "Masking",
    "History",
    "Presets",
    "Sync",
    "Loupe",
    "White balance",
    "Grid",
    "Compare",
];
const RANGES: [(&str, usize, usize); 7] = [
    ("Light", 0, 6),
    ("Color", 6, 10),
    ("Sharpening", 10, 14),
    ("Noise reduction", 14, 16),
    ("Lens", 16, 18),
    ("Chromatic aberration", 18, 20),
    ("Perspective", 20, 22),
];
// Keep labels, ranges, and the fields used for hidden-edit detection together.
struct Slider {
    label: &'static str,
    field: fn(&mut Recipe) -> &mut f32,
    read: fn(&Recipe) -> f32,
    min: f32,
    max: f32,
    step: f64,
}
macro_rules! setting {
    ($label:literal,$field:ident,$min:expr,$max:expr,$step:expr) => {
        Slider {
            label: $label,
            field: |r| &mut r.$field,
            read: |r| r.$field,
            min: $min,
            max: $max,
            step: $step,
        }
    };
}
const SLIDERS: [Slider; 22] = [
    setting!("Exposure", exposure, -5., 5., 0.05),
    setting!("Contrast", contrast, -100., 100., 1.),
    setting!("Highlights", highlights, -100., 100., 1.),
    setting!("Shadows", shadows, -100., 100., 1.),
    setting!("Whites", whites, -100., 100., 1.),
    setting!("Blacks", blacks, -100., 100., 1.),
    setting!("Temperature", temperature, -100., 100., 1.),
    setting!("Tint", tint, -100., 100., 1.),
    setting!("Vibrance", vibrance, -100., 100., 1.),
    setting!("Saturation", saturation, -100., 100., 1.),
    setting!("Amount", sharpening, 0., 150., 1.),
    setting!("Radius", radius, 0.5, 3., 0.1),
    setting!("Detail", detail, 0., 100., 1.),
    setting!("Masking", masking, 0., 100., 1.),
    setting!("Luminance", luminance, 0., 100., 1.),
    setting!("Color", chroma, 0., 100., 1.),
    setting!("Distortion", distortion, -100., 100., 1.),
    setting!("Vignette", vignette, -100., 100., 1.),
    setting!("Red shift", ca_red, -100., 100., 1.),
    setting!("Blue shift", ca_blue, -100., 100., 1.),
    setting!("Vertical", vertical, -100., 100., 1.),
    setting!("Horizontal", horizontal, -100., 100., 1.),
];

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
    layout: Layout,
    pub(super) width: u16,
    compact: bool,
    filmstrip: bool,
    filenames: bool,
    pub(super) histogram: bool,
    #[serde(default)]
    pub(super) scope: super::scope::Mode,
    #[serde(default)]
    pub(super) skin: bool,
    pub(super) solo: bool,
    pub(super) expanded: [bool; 12],
    order: [usize; 22],
    hidden: [bool; 22],
    pub(super) proof: bool,
    pub(super) compare: bool,
}
impl Default for View {
    fn default() -> Self {
        factory(0)
    }
}
fn factory(base: usize) -> View {
    let mut v = View {
        layout: Layout::default(),
        width: 318,
        compact: false,
        filmstrip: true,
        filenames: false,
        histogram: true,
        scope: Default::default(),
        skin: false,
        solo: true,
        expanded: [false; 12],
        order: std::array::from_fn(|i| i),
        hidden: [false; 22],
        proof: base == 8,
        compare: base == 7,
    };
    let priority: &[usize] = match base {
        1 => {
            v.width = 360;
            v.solo = false;
            &[0, 1]
        }
        2 => {
            v.compact = true;
            v.histogram = false;
            v.filmstrip = false;
            v.width = 285;
            v.layout.hidden[2..].fill(true);
            &[0]
        }
        3 => {
            v.solo = false;
            &[1, 4, 5, 6, 3]
        }
        4 => &[11, 7, 10],
        5 => &[7, 8, 2],
        6 => &[10, 11],
        7 => {
            v.filmstrip = false;
            &[0, 1]
        }
        8 => &[1, 0, 3],
        _ => &[0],
    };
    v.layout
        .panels
        .sort_by_key(|i| priority.iter().position(|k| k == i).unwrap_or(12));
    v.expanded[priority[0]] = true;
    if !v.solo {
        v.expanded[priority[1]] = true;
    }
    v
}
fn decode(base: usize, options: &str) -> Option<View> {
    if base >= NAMES.len() {
        return None;
    }
    if options.is_empty() {
        return Some(factory(base));
    }
    let v: View = serde_json::from_str(options).ok()?;
    let mut sorted = v.order;
    for (_, start, end) in RANGES {
        sorted[start..end].sort_unstable();
    }
    (v.layout.valid()
        && !v.layout.removed[5]
        && (285..=475).contains(&v.width)
        && sorted == std::array::from_fn(|i| i))
    .then_some(v)
}
pub(crate) fn valid(base: usize, options: &str) -> bool {
    decode(base, options).is_some()
}

fn row(
    ui: &mut egui::Ui,
    label: &str,
    off: &mut bool,
    order: &mut [usize],
    pos: usize,
    protected: bool,
) {
    let mut visible = !*off;
    ui.add_enabled_ui(!protected, |ui| {
        if ui.checkbox(&mut visible, label).changed() {
            *off = !visible;
        }
    });
    if ui
        .add_enabled(pos > 0, egui::Button::new("↑").small())
        .on_hover_text("Move up")
        .clicked()
    {
        order.swap(pos, pos - 1);
    }
    if ui
        .add_enabled(pos + 1 < order.len(), egui::Button::new("↓").small())
        .on_hover_text("Move down")
        .clicked()
    {
        order.swap(pos, pos + 1);
    }
}

pub(crate) fn configure(ui: &mut egui::Ui, base: usize, options: &mut String) {
    let mut v = decode(base, options).unwrap_or_default();
    let before = serde_json::to_string(&v).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut v.compact, "Compact");
        ui.checkbox(&mut v.histogram, "Show charts");
        if ui
            .checkbox(&mut v.solo, "Solo mode")
            .on_hover_text("Off keeps basic panels open alongside the active advanced tool")
            .changed()
            && v.solo
        {
            if let Some(first) = v.layout.panels.into_iter().find(|&i| v.expanded[i]) {
                v.expand(first);
            }
        }
        ui.checkbox(&mut v.filmstrip, "Filmstrip");
        ui.add_enabled(
            v.filmstrip,
            egui::Checkbox::new(&mut v.filenames, "Filenames"),
        );
        ui.checkbox(&mut v.compare, "Before / after loupe");
        ui.checkbox(&mut v.proof, "Pin proof controls");
    });
    if v.histogram {
        use super::scope::Mode;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut v.scope, Mode::Histogram, "Histogram");
            ui.selectable_value(&mut v.scope, Mode::Scope, "Scope");
            ui.selectable_value(&mut v.scope, Mode::Both, "Both");
            if v.scope != Mode::Histogram {
                ui.checkbox(&mut v.skin, "Skin hue reference");
            }
        });
    }
    ui.add(egui::Slider::new(&mut v.width, 285..=475).text("Panel width"));
    ui.menu_button("Use an earlier editor layout", |ui| {
        let mut old = Layouts::default();
        old.load();
        if ui.button("Last saved panel layout").clicked() {
            v.layout = old.current;
            ui.close_menu();
        }
        for (name, layout) in old.saved {
            if ui.button(name).clicked() {
                v.layout = layout;
                ui.close_menu();
            }
        }
        v.layout.removed[5] = false;
    });
    ui.collapsing("Edit panels", |ui| {
        ui.small("Tick to show. Open sets the starting panel.");
        ui.small("Masking and Corrections use their own tool view.");
        for (pos, id) in v.layout.panels.into_iter().enumerate() {
            ui.horizontal(|ui| {
                row(
                    ui,
                    GROUPS[id].1,
                    &mut v.layout.hidden[id],
                    &mut v.layout.panels,
                    pos,
                    false,
                );
                if v.layout.hidden[id] {
                    v.expanded[id] = false;
                } else if ui.checkbox(&mut v.expanded[id], "Open").changed() && v.expanded[id] {
                    v.expand(id);
                }
            });
        }
    });
    ui.collapsing("Tool strip", |ui| {
        for (pos, id) in v.layout.tools.into_iter().enumerate() {
            ui.horizontal(|ui| {
                row(
                    ui,
                    TOOLS[id],
                    &mut v.layout.removed[id],
                    &mut v.layout.tools,
                    pos,
                    id == 5,
                )
            });
        }
    });
    ui.collapsing("Adjustment sliders", |ui| {
        for (title, start, end) in RANGES {
            ui.strong(title);
            let order = v.order;
            for (pos, &id) in order[start..end].iter().enumerate() {
                ui.horizontal(|ui| {
                    row(
                        ui,
                        SLIDERS[id].label,
                        &mut v.hidden[id],
                        &mut v.order[start..end],
                        pos,
                        false,
                    )
                });
            }
        }
    });
    let after = serde_json::to_string(&v).unwrap_or_default();
    if after != before {
        *options = after;
    }
}
fn key(ctx: &egui::Context) -> egui::Id {
    egui::Id::new(("develop-view", ctx.viewport_id()))
}
pub(crate) fn apply(ctx: &egui::Context, base: usize, options: &str) {
    let id = key(ctx);
    ctx.data_mut(|d| d.insert_temp(id, decode(base, options).unwrap_or_default()));
    ctx.request_repaint();
}
/// Serialize a presentation-only snapshot. Never serialize the editor, tool
/// snapshots, source paths, adjustment values, or any of the legacy layout names.
pub(crate) fn capture(editor: &super::develop::Editor) -> String {
    let v = live_view(&editor.state, !editor.roll.hidden, editor.roll.filenames);
    serde_json::to_string(&v).unwrap_or_default()
}
fn live_view(state: &super::State, filmstrip: bool, filenames: bool) -> View {
    use super::panels::Group::Basic;
    let mut v = state.view.clone();
    v.layout = state.layout.current.clone();
    v.layout.removed[5] = false;
    v.compact = state.compact;
    v.filmstrip = filmstrip;
    v.filenames = filenames;
    if state.local_section().is_none() {
        v.compare = state.compare_loupe();
    }
    let active = state.current_group();
    for (i, (group, _)) in GROUPS.iter().enumerate() {
        let open =
            active == Some(*group) || (!v.solo && v.expanded[i] && matches!(group, Basic(_)));
        v.expanded[i] = open && !v.layout.hidden[i];
    }
    v
}
pub(super) fn consume(editor: &mut super::develop::Editor, ctx: &egui::Context) -> Option<f32> {
    if editor.state.framing.is_some() || ctx.input(|i| i.pointer.primary_down()) {
        return None;
    }
    let id = key(ctx);
    let view = ctx.data_mut(|d| d.remove_temp::<View>(id))?;
    let state = &mut editor.state;
    let width = view.width as f32;
    editor.roll.hidden = !view.filmstrip;
    editor.roll.filenames = view.filenames;
    install_layout(state, view);
    Some(width)
}
fn install_layout(state: &mut super::State, view: View) {
    state.compact = view.compact;
    state.layout.current = view.layout.clone();
    state.advanced_ui.eyes.clear();
    state.search.clear();
    state.changed_only = false;
    state.initialized = true;
    let mut opened = view
        .layout
        .panels
        .into_iter()
        .filter(|&i| view.expanded[i] && !view.layout.hidden[i]);
    let first = opened.next();
    let active = if view.solo {
        first
    } else {
        first
            .into_iter()
            .chain(opened)
            .find(|&i| matches!(GROUPS[i].0, super::panels::Group::Advanced(_)))
            .or(first)
    };
    // A view change is neither Done nor Cancel. Preserve the active tool,
    // component, draft and original snapshot until the user leaves that tool.
    if state.local_section().is_some() {
        let next = active.filter(|&i| i < 10).or_else(|| {
            view.layout
                .panels
                .into_iter()
                .find(|&i| i < 10 && !view.layout.hidden[i])
        });
        state.previous_global = next.map(|i| GROUPS[i].0);
    } else {
        state.ruler.clear();
        state.picker = false;
        state.sampler = false;
        state.loupe = view.compare;
        state.split_loupe = view.compare;
        state.show_group(active.map(|i| GROUPS[i].0));
        state.previous_global = None;
        state.jump = false;
    }
    state.view = view;
}
impl View {
    fn expand(&mut self, id: usize) {
        use super::panels::Group::Advanced;
        for (i, (group, _)) in GROUPS.iter().enumerate() {
            let conflict = matches!((*group, GROUPS[id].0), (Advanced(_), Advanced(_)));
            if i == id {
                self.expanded[i] = true;
            } else if self.solo || id >= 10 || i >= 10 || conflict {
                self.expanded[i] = false;
            }
        }
    }

    pub(super) fn sliders(
        &self,
        ui: &mut egui::Ui,
        recipe: &mut Recipe,
        range: std::ops::Range<usize>,
        compact: bool,
        show_all: bool,
    ) {
        for &id in &self.order[range] {
            if self.hidden[id] && !show_all {
                continue;
            }
            let item = &SLIDERS[id];
            super::slider(
                ui,
                item.label,
                (item.field)(recipe),
                item.min,
                item.max,
                item.step,
                compact,
            );
            match id {
                16 => {
                    ui.small("Move right for barrel distortion, left for pincushion.");
                }
                17 => {
                    ui.small("Positive values lighten the corners.");
                }
                _ => {}
            }
        }
    }
    pub(super) fn changed_hidden(&self, r: &Recipe) -> bool {
        if !self.hidden.contains(&true) {
            return false;
        }
        let defaults = Recipe::default();
        SLIDERS
            .iter()
            .enumerate()
            .any(|(i, item)| self.hidden[i] && (item.read)(r) != (item.read)(&defaults))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_views_are_layout_only() {
        for base in 0..NAMES.len() {
            let v = factory(base);
            let s = serde_json::to_string(&v).unwrap();
            assert!(valid(base, &s));
            let mut json = serde_json::to_value(v).unwrap();
            json["layout"]["path"] = "private".into();
            assert!(!valid(base, &json.to_string()));
        }
        assert!(!valid(NAMES.len(), ""));
        assert!(!factory(0).layout.hidden.contains(&true));
        assert!(!factory(0).layout.removed.contains(&true));
    }
    #[test]
    fn imported_control_order_cannot_cross_groups() {
        let mut v = factory(0);
        v.order.swap(0, 5);
        assert!(valid(0, &serde_json::to_string(&v).unwrap()));
        v.order.swap(0, 6);
        assert!(!valid(0, &serde_json::to_string(&v).unwrap()));
    }
    #[test]
    fn concealed_non_default_sliders_are_detected() {
        let mut v = factory(2);
        v.hidden.fill(true);
        let mut r = Recipe::default();
        assert!(!v.changed_hidden(&r));
        r.radius += 0.1;
        assert!(v.changed_hidden(&r));
        v.hidden[11] = false;
        assert!(!v.changed_hidden(&r));
    }
    #[test]
    fn solo_and_local_tools_collapse_competing_editors() {
        let mut v = factory(1);
        v.expand(3);
        assert!(v.expanded[0] && v.expanded[1] && v.expanded[3]);
        v.expand(4);
        assert!(!v.expanded[3] && v.expanded[4]);
        v.expand(10);
        assert!(v.expanded[10]);
        assert_eq!(v.expanded.iter().filter(|&&b| b).count(), 1);
        v.solo = true;
        v.expand(0);
        v.expand(1);
        assert!(!v.expanded[0] && v.expanded[1] && !v.expanded[10]);
    }
    #[test]
    fn applying_a_view_is_queued_once_per_editor_context() {
        let first = egui::Context::default();
        let other = egui::Context::default();
        apply(&first, 7, "");
        apply(&other, 8, "");
        let consume = |ctx: &egui::Context| {
            let id = key(ctx);
            ctx.data_mut(|d| d.remove_temp::<View>(id))
        };
        assert!(consume(&first).unwrap().compare);
        assert!(consume(&other).unwrap().proof);
        assert!(consume(&first).is_none());
    }
    #[test]
    fn capture_keeps_live_layout_and_omits_edits() {
        let mut state = super::super::State::default();
        install_layout(&mut state, factory(1));
        state.view.width = 404;
        state.compact = true;
        state.layout.current.panels.swap(0, 5);
        state.layout.current.removed[5] = true;
        state.view.hidden[2] = true;
        state.view.order.swap(0, 3);
        state.search = "private search".into();
        state.undo.push(Recipe {
            exposure: 2.4,
            ..Default::default()
        });
        let s = serde_json::to_string(&live_view(&state, false, true)).unwrap();
        assert!(!s.contains("private search") && !s.contains("exposure"));
        let v = decode(1, &s).unwrap();
        assert_eq!(v.width, 404);
        assert!(v.compact && !v.filmstrip && v.filenames);
        assert!(v.hidden[2] && !v.layout.removed[5]);
        assert_eq!(v.order[0], 3);
        assert_eq!(v.layout.panels, state.layout.current.panels);
    }
    #[test]
    fn layout_change_keeps_local_session_until_explicit_exit() {
        for (factory_id, section) in [(6, 4), (4, 5)] {
            let mut state = super::super::State::default();
            install_layout(&mut state, factory(factory_id));
            state.local_snapshot = Some(crate::advanced::LocalSnapshot::new(
                section,
                &Default::default(),
            ));
            install_layout(&mut state, factory(5));
            assert_eq!(state.local_section(), Some(section));
            assert!(state.local_snapshot.is_some());
            state.activate_tool(9);
            assert!(state.local_section().is_none());
            assert!(matches!(
                state.current_group(),
                Some(super::super::panels::Group::Basic(4))
            ));
        }
    }
    #[test]
    fn scope_is_opt_in_and_old_views_default_to_histogram() {
        use super::super::scope::Mode;
        for i in 0..NAMES.len() {
            assert!(factory(i).scope == Mode::Histogram);
        }
        let mut v = factory(0);
        v.scope = Mode::Both;
        v.skin = true;
        let mut encoded = serde_json::to_value(v).unwrap();
        let restored = decode(0, &encoded.to_string()).unwrap();
        assert!(restored.scope == Mode::Both && restored.skin);
        encoded["scope"] = "unexpected".into();
        assert!(!valid(0, &encoded.to_string()));
        encoded.as_object_mut().unwrap().remove("scope");
        encoded.as_object_mut().unwrap().remove("skin");
        let old = decode(0, &encoded.to_string()).unwrap();
        assert!(old.scope == Mode::Histogram && !old.skin);
    }
}
