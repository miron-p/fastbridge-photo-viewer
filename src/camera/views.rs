//! Only layout choices belong here. No paths, profile selections, adjustments or images.
use super::{
    Recipe, egui,
    panels::{GROUPS, Layout, Layouts},
};
pub(crate) const NAMES: &[&str] = &[
    "Standard",
    "Wide · Multiple panels",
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
        layout: Layout {
            rail: matches!(base, 0 | 1),
            ..Layout::default()
        },
        width: 318,
        compact: false,
        filmstrip: true,
        filenames: false,
        histogram: true,
        scope: Default::default(),
        skin: false,
        solo: base != 0,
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
    if !v.solo && let Some(&next) = priority.get(1) {
        v.expanded[next] = true;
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

// Use the same opening rules as the live editor, including solo mode and
// the single advanced tool that can be active alongside basic panels.
fn initial_group(view: &View) -> Option<usize> {
    let mut opened = view
        .layout
        .panels
        .into_iter()
        .filter(|&i| view.expanded[i] && !view.layout.hidden[i]);
    let first = opened.next();
    if view.solo {
        first
    } else {
        first
            .into_iter()
            .chain(opened)
            .find(|&i| matches!(GROUPS[i].0, super::panels::Group::Advanced(_)))
            .or(first)
    }
}

fn sketch_rows(v: &View) -> impl Iterator<Item = (usize, bool)> + '_ {
    let active = initial_group(v);
    let local = active.is_some_and(|id| id >= 10);
    v.layout.panels.into_iter().filter_map(move |id| {
        if v.layout.hidden[id] || (local && active != Some(id)) {
            return None;
        }
        let open = active == Some(id) || (!v.solo && v.expanded[id] && id < 10);
        Some((id, open))
    })
}

/// Illustrate the draft layout without opening an editor or sampling any image.
pub(crate) fn sketch(ui: &mut egui::Ui, base: usize, options: &str, rect: egui::Rect) {
    use super::scope::Mode;
    use egui::{Align2, FontId, Rect, StrokeKind, pos2, vec2};
    let Some(v) = decode(base, options) else {
        return;
    };
    if rect.width() < 140. || rect.height() < 64. || !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter_at(rect);
    let theme = ui.visuals();
    let ink = theme.text_color();
    let muted = theme.weak_text_color();
    let accent = theme.selection.stroke.color;
    let panel = theme.panel_fill;
    let canvas = theme.extreme_bg_color;
    let frame = rect.shrink(2.);
    let film = if v.filmstrip {
        (frame.height() * 0.16).max(14.)
    } else {
        0.
    };
    let bottom = frame.bottom() - film;
    let top = frame.top();
    let rail = frame.right() - if v.layout.rail { 9. } else { 0. };
    let right = (frame.width() * v.width as f32 / 1050.).max(60.);
    let left = rail - right;
    let controls = Rect::from_min_max(pos2(left, top), pos2(rail, bottom));
    let stage = Rect::from_min_max(frame.min, pos2(left - 2., bottom));
    p.rect_filled(rect, 3., panel);
    p.rect_filled(stage, 1., canvas);
    let h = (stage.height() - 10.).min((stage.width() - 10.) / 1.5);
    let photo = Rect::from_center_size(stage.center(), vec2(h * 1.5, h));
    p.rect_filled(photo, 1., accent.gamma_multiply(0.26));
    let pos = |u: f32, w: f32| photo.min + photo.size() * vec2(u, w);
    p.circle_filled(pos(0.72, 0.27), h * 0.085, accent);
    for (x, y, width, tint) in [(0.69, 0.48, 0.31, muted), (0.38, 0.32, 0.38, accent)] {
        p.add(egui::Shape::convex_polygon(
            vec![pos(x - width, 1.), pos(x, y), pos(x + width, 1.)],
            tint.gamma_multiply(0.6),
            egui::Stroke::NONE,
        ));
    }
    if v.compare {
        // Develop compares the same patch in a split 100% loupe.
        let lens = Rect::from_center_size(photo.center(), egui::Vec2::splat(h * 0.68));
        p.rect_filled(lens, 1., panel);
        for (x, colour) in [(0., muted), (0.5, accent)] {
            let at = |u: f32, y: f32| lens.min + lens.size() * vec2(x + u, y);
            p.add(egui::Shape::convex_polygon(
                vec![at(0., 1.), at(0.5, 1.), at(0.5, 0.24), at(0., 0.65)],
                colour,
                egui::Stroke::NONE,
            ));
        }
        p.vline(lens.center().x, lens.y_range(), (1., ink));
        p.rect_stroke(lens, 1., (1., ink), StrokeKind::Inside);
    }
    if v.filmstrip {
        let step = film * 1.2;
        for n in 0..(frame.width() / step) as usize {
            let tile = Rect::from_min_size(
                pos2(frame.left() + n as f32 * step, bottom + 2.),
                vec2(step - 2., film - if v.filenames { 6. } else { 3. }),
            );
            p.rect_filled(
                tile,
                1.,
                if n == 1 {
                    accent
                } else {
                    muted.gamma_multiply(0.5)
                },
            );
            if v.filenames {
                p.hline(tile.x_range(), frame.bottom() - 1., (1., muted));
            }
        }
    }
    let tool = match initial_group(&v) {
        Some(10) => 4,
        Some(11) => 3,
        _ => 0,
    };
    for (i, id) in v
        .layout
        .tools
        .into_iter()
        .filter(|&id| v.layout.rail && !v.layout.removed[id])
        .enumerate()
    {
        let y = top + 3. + i as f32 * (controls.height() / 12.).min(8.);
        p.circle_filled(
            pos2(rail + 5., y),
            2.,
            if id == tool { accent } else { muted },
        );
    }
    let mut y = top;
    let chart_height = (controls.height() * 0.22).clamp(13., 23.);
    if v.histogram && v.scope != Mode::Scope {
        for (n, t) in [
            0.35, 0.6, 0.88, 0.7, 0.45, 0.56, 0.38, 0.25, 0.54, 0.66, 0.34, 0.2,
        ]
        .into_iter()
        .enumerate()
        {
            let step = right / 12.;
            let x = left + (n as f32 + 0.5) * step;
            p.vline(
                x,
                y + chart_height * (1. - t)..=y + chart_height,
                (step - 1., accent),
            );
        }
        y += chart_height + 2.;
    }
    if v.histogram && v.scope != Mode::Histogram {
        let c = pos2(controls.center().x, y + chart_height * 0.5);
        let r = chart_height * 0.46;
        p.circle_stroke(c, r, (1., muted));
        if v.skin {
            p.line_segment([c, c + vec2(-0.5, -0.86) * r], (1., muted));
        }
        p.line_segment(
            [c + vec2(-0.64, 0.36) * r, c + vec2(0.65, -0.58) * r],
            (2., accent),
        );
        y += chart_height + 2.;
    }
    let q = ui.painter_at(controls.intersect(rect));
    if v.proof {
        q.text(
            pos2(left, y),
            Align2::LEFT_TOP,
            "Proof",
            FontId::proportional(10.),
            accent,
        );
        y += 12.;
    }
    let pitch = if v.compact { 10. } else { 12. };
    for (id, open) in sketch_rows(&v) {
        if y + pitch > bottom {
            break;
        }
        let tint = if open { accent } else { muted };
        q.text(
            pos2(left, y),
            Align2::LEFT_TOP,
            if open { "-" } else { "+" },
            FontId::proportional(10.),
            tint,
        );
        q.text(
            pos2(left + 10., y),
            Align2::LEFT_TOP,
            GROUPS[id].1,
            FontId::proportional(10.),
            ink,
        );
        y += pitch;
        if open {
            let range = match id {
                0 => 0..6,
                1 => 6..10,
                7 => 10..16,
                8 => 16..20,
                9 => 20..22,
                _ => 0..0,
            };
            let count = if range.is_empty() {
                3
            } else {
                v.hidden[range]
                    .iter()
                    .filter(|&&hidden| !hidden)
                    .count()
                    .min(3)
            };
            for k in 0..count {
                if y + 4. > bottom {
                    break;
                }
                q.hline(left + 10. ..=rail - 4., y + 2., (1., muted));
                q.circle_filled(
                    pos2(left + right * [0.55, 0.38, 0.69][k], y + 2.),
                    1.6,
                    accent,
                );
                y += if v.compact { 4. } else { 5. };
            }
        }
    }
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
        .add_enabled(pos > 0, egui::Button::new("Up").small())
        .on_hover_text("Move up")
        .clicked()
    {
        order.swap(pos, pos - 1);
    }
    if ui
        .add_enabled(pos + 1 < order.len(), egui::Button::new("Down").small())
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
    ui.checkbox(&mut v.layout.rail, "Show vertical tool strip");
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
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Presentation { expanded: [bool; 12], solo: bool }
type Presentations = std::collections::BTreeMap<String, Presentation>;
const PRESENTATIONS_KEY: &str = "develop-panel-expansion-v1";
#[derive(Clone, Default)]
struct PendingView { view: View, key: String }

fn load_expansion(db: &rusqlite::Connection, key: &str, view: &mut View) -> Result<bool, String> {
    let saved = super::desk::get::<Presentations>(db, PRESENTATIONS_KEY)?;
    if let Some(p) = saved.get(key) {
        view.expanded = p.expanded;
        view.expanded[10..].fill(false);
        view.solo = p.solo;
        Ok(true)
    } else { Ok(false) }
}

fn write_expansion(db: &rusqlite::Connection, key: &str, view: &View) -> Result<(), String> {
    let mut saved = super::desk::get::<Presentations>(db, PRESENTATIONS_KEY)?;
    let mut expanded = view.expanded;
    expanded[10..].fill(false);
    saved.insert(key.to_owned(), Presentation { expanded, solo: view.solo });
    super::desk::put(db, PRESENTATIONS_KEY, &saved)
}

pub(crate) fn apply(ctx: &egui::Context, base: usize, options: &str, name: &str) {
    let mut view = decode(base, options).unwrap_or_default();
    let view_key = format!("{base}:{name}:{options}");
    if let Ok(db) = super::desk::db() {
        let _ = load_expansion(&db, &view_key, &mut view);
    }
    let id = key(ctx);
    ctx.data_mut(|d| d.insert_temp(id, PendingView { view, key: view_key }));
    ctx.request_repaint();
}

pub(super) fn load_standalone_expansion(state: &mut super::State) {
    if !state.view_key.is_empty() { return; }
    state.view_key = "0:Standard:".into();
    let loaded = super::desk::db().and_then(|db| load_expansion(&db, &state.view_key, &mut state.view));
    if matches!(loaded, Ok(true)) {
        let active = initial_group(&state.view);
        state.show_group(active.map(|i| GROUPS[i].0));
        state.jump = false;
        state.initialized = true;
    }
}

pub(super) fn save_expansion(state: &super::State) {
    if state.view_key.is_empty() || !state.search.is_empty() || state.changed_only { return; }
    if let Ok(db) = super::desk::db() {
        let _ = write_expansion(&db, &state.view_key, &state.view);
    }
}
/// Serialize a presentation-only snapshot. Never serialize the editor, tool
/// snapshots, source paths, adjustment values, or any of the legacy layout names.
pub(crate) fn capture(editor: &super::develop::Editor) -> String {
    let v = live_view(&editor.state, !editor.roll.hidden, editor.roll.filenames);
    serde_json::to_string(&v).unwrap_or_default()
}
fn live_view(state: &super::State, filmstrip: bool, filenames: bool) -> View {
    let mut v = state.view.clone();
    v.layout = state.layout.current.clone();
    v.layout.removed[5] = false;
    v.compact = state.compact;
    v.filmstrip = filmstrip;
    v.filenames = filenames;
    if state.local_section().is_none() {
        v.compare = state.compare_loupe();
    }
    v
}
pub(super) fn consume(editor: &mut super::develop::Editor, ctx: &egui::Context) -> Option<f32> {
    if editor.state.framing.is_some() || ctx.input(|i| i.pointer.primary_down()) {
        return None;
    }
    let id = key(ctx);
    let pending = ctx.data_mut(|d| d.remove_temp::<PendingView>(id))?;
    let view = pending.view;
    let state = &mut editor.state;
    let width = view.width as f32;
    editor.roll.hidden = !view.filmstrip;
    state.filmstrip_before_resize = None;
    state.fit_filmstrip(ctx.screen_rect().height() < 520., &mut editor.roll.hidden);
    editor.roll.filenames = view.filenames;
    install_layout(state, view);
    state.view_key = pending.key;
    Some(width)
}
fn install_layout(state: &mut super::State, view: View) {
    state.compact = view.compact;
    state.layout.current = view.layout.clone();
    state.advanced_ui.eyes.clear();
    state.search.clear();
    state.changed_only = false;
    state.initialized = true;
    let active = initial_group(&view);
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
        for (i, (group, _)) in GROUPS.iter().enumerate() {
            let _ = group;
            if i == id {
                self.expanded[i] = true;
            } else if self.solo || id >= 10 || i >= 10 {
                self.expanded[i] = false;
            }
        }
    }

    // A second viewport borrows the document. Stage only numeric values here
    // so repainting a magnified view never clones the brush and mask history.
    pub(super) fn shared_sliders(&self, ui: &mut egui::Ui, recipe: &Recipe) -> Option<Recipe> {
        let mut next = None;
        for (label, start, end) in RANGES {
            egui::CollapsingHeader::new(label)
                .default_open(start < 10)
                .show(ui, |ui| {
                    for &index in &self.order[start..end] {
                        let item = &SLIDERS[index];
                        let saved = (item.read)(recipe);
                        let mut value = saved;
                        super::slider(
                            ui, item.label, &mut value, item.min, item.max, item.step, true,
                        );
                        if value != saved {
                            *(item.field)(next.get_or_insert_with(|| recipe.clone())) = value;
                        }
                    }
                });
        }
        next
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
    fn essentials_defaults_to_vertical_and_preserves_saved_horizontal_layouts() {
        let mut v = decode(0, "").unwrap();
        assert!(v.layout.rail);
        assert!(!factory(2).layout.rail);
        v.layout.rail = false;
        let saved = serde_json::to_string(&v).unwrap();
        assert!(!decode(0, &saved).unwrap().layout.rail);
    }
    #[test]
    fn sketch_matches_initial_panel_selection() {
        assert_eq!(sketch_rows(&factory(6)).collect::<Vec<_>>(), [(10, true)]);
        assert_eq!(sketch_rows(&factory(4)).collect::<Vec<_>>(), [(11, true)]);
        let mut v = factory(1);
        v.layout.panels.swap(0, 1);
        v.layout.hidden[2] = true;
        assert_eq!(
            sketch_rows(&v).take(3).collect::<Vec<_>>(),
            [(1, true), (0, true), (3, false)]
        );
        v.solo = true;
        assert_eq!(
            sketch_rows(&v).take(2).collect::<Vec<_>>(),
            [(1, true), (0, false)]
        );
        v.layout.hidden[1] = true;
        assert_eq!(initial_group(&v), Some(0));
    }

    #[test]
    fn sketch_clips_paint_and_leaves_editor_and_ui_untouched() {
        use egui::{Rect, pos2, vec2};
        let ctx = egui::Context::default();
        for (size, theme) in [
            (vec2(210., 86.), egui::Visuals::light()),
            (vec2(430., 135.), egui::Visuals::dark()),
        ] {
            ctx.set_visuals(theme);
            let area = Rect::from_min_size(pos2(32., 32.), size);
            let count = |options: &str| {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let cursor = ui.cursor();
                            sketch(ui, 0, options, area);
                            assert_eq!(cursor, ui.cursor());
                        });
                });
                let id = key(&ctx);
                assert!(ctx.data_mut(|d| d.get_temp::<View>(id)).is_none());
                output
                    .shapes
                    .iter()
                    .filter(|s| area.contains_rect(s.clip_rect))
                    .count()
            };
            let mut v = factory(2);
            let shapes = |v: &View| count(&serde_json::to_string(v).unwrap());
            let minimal = shapes(&v);
            assert!(minimal > 5);
            assert_eq!(count("invalid"), 0);
            v.filmstrip = true;
            let with_strip = shapes(&v);
            assert!(with_strip > minimal);
            v.compare = true;
            let with_loupe = shapes(&v);
            assert!(with_loupe > with_strip);
            v.histogram = true;
            v.scope = super::super::scope::Mode::Both;
            assert!(shapes(&v) > with_loupe);
        }
    }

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
        assert!(v.expanded[3] && v.expanded[4]);
        v.expand(10);
        assert!(v.expanded[10]);
        assert_eq!(v.expanded.iter().filter(|&&b| b).count(), 1);
        v.solo = true;
        v.expand(0);
        v.expand(1);
        assert!(!v.expanded[0] && v.expanded[1] && !v.expanded[10]);
    }
    #[test]
    fn saved_expansion_is_isolated_per_view_and_keeps_empty_state() {
        let mut saved = Presentations::new();
        let mut first = factory(0);
        first.expanded[..10].fill(false);
        for i in [0, 1, 2, 3] { first.expanded[i] = true; }
        saved.insert("0:Standard:".into(), Presentation { expanded: first.expanded, solo: false });
        saved.insert("1:Custom:options".into(), Presentation { expanded: [false; 12], solo: false });
        let restored: Presentations = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(restored["0:Standard:"].expanded[..10], [true, true, true, true, false, false, false, false, false, false]);
        assert_eq!(restored["1:Custom:options"].expanded, [false; 12]);
        assert!(!restored.contains_key("1:Custom:changed options"));
    }

    #[test]
    fn expansion_database_roundtrip_preserves_views_and_excludes_local_tools() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE browser04 (k TEXT PRIMARY KEY, v TEXT)", []).unwrap();
        let mut four = factory(0);
        four.expanded = [false; 12];
        for i in [0, 1, 2, 3, 10, 11] { four.expanded[i] = true; }
        four.solo = false;
        write_expansion(&db, "standard", &four).unwrap();
        let mut empty = factory(1);
        empty.expanded = [false; 12];
        empty.solo = false;
        write_expansion(&db, "custom", &empty).unwrap();
        let mut restored = factory(0);
        assert!(load_expansion(&db, "standard", &mut restored).unwrap());
        let mut fresh = super::super::State::default();
        install_layout(&mut fresh, restored);
        assert_eq!(fresh.view.expanded, [true, true, true, true, false, false, false, false, false, false, false, false]);
        assert!(fresh.local_section().is_none());
        let mut restored = factory(1);
        assert!(load_expansion(&db, "custom", &mut restored).unwrap());
        let mut fresh = super::super::State::default();
        install_layout(&mut fresh, restored);
        assert_eq!(fresh.view.expanded, [false; 12]);
        assert!(fresh.current_group().is_none());
        assert!(fresh.local_section().is_none());
        assert!(!load_expansion(&db, "unrelated", &mut fresh.view).unwrap());
    }

    #[test]
    fn applying_a_view_is_queued_once_per_editor_context() {
        let first = egui::Context::default();
        let other = egui::Context::default();
        apply(&first, 7, "", "test compare");
        apply(&other, 8, "", "test proof");
        let consume = |ctx: &egui::Context| {
            let id = key(ctx);
            ctx.data_mut(|d| d.remove_temp::<PendingView>(id)).map(|p| p.view)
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
