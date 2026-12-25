use super::*;

// Basic indices also drive the selective recipe merge. Advanced section IDs
// are retained for existing keyboard tools and the editor smoke tests.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Group {
    Basic(usize),
    Advanced(usize),
}
use Group::{Advanced, Basic};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Layout {
    #[serde(default)]
    pub(super) rail: bool,
    pub(super) panels: [usize; 12],
    pub(super) tools: [usize; 12],
    pub(super) hidden: [bool; 12],
    pub(super) removed: [bool; 12],
}
impl Default for Layout {
    fn default() -> Self {
        let all = std::array::from_fn(|i| i);
        Self {
            rail: true,
            panels: all,
            tools: [0, 1, 3, 4, 5, 6, 7, 8, 9, 2, 10, 11],
            hidden: [false; 12],
            removed: [false; 12],
        }
    }
}
impl Layout {
    pub(super) fn valid(&self) -> bool {
        [self.panels, self.tools].into_iter().all(|mut a| {
            a.sort_unstable();
            a == std::array::from_fn(|i| i)
        })
    }
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Layouts {
    pub(super) current: Layout,
    pub(super) saved: std::collections::BTreeMap<String, Layout>,
    name: String,
    #[serde(skip)]
    window_open: bool,
    #[serde(skip)]
    loaded: bool,
    #[serde(skip)]
    msg: String,
}
impl Layouts {
    const KEY: &'static str = "develop_panels1";
    pub(super) fn load(&mut self) {
        if self.loaded {
            return;
        }
        if let Ok(v) = desk::db().and_then(|db| desk::get::<Self>(&db, Self::KEY))
            && v.current.valid()
            && v.saved.values().all(Layout::valid)
        {
            *self = v;
        }
        self.loaded = true;
    }
    pub(super) fn visible_tools(&self) -> Vec<usize> {
        self.current
            .tools
            .into_iter()
            .filter(|&i| !self.current.removed[i])
            .collect()
    }
    fn window(&mut self, ctx: &egui::Context) {
        if !self.window_open { return; }
        let mut open = self.window_open;
        egui::Window::new("Panel layouts")
            .id(egui::Id::new("develop-panel-layouts"))
            .open(&mut open)
            .default_width(340.)
            .max_height((ctx.screen_rect().height() - 40.).max(100.))
            .vscroll(true)
            .show(ctx, |ui| self.controls(ui));
        self.window_open = open;
    }
    fn controls(&mut self, ui: &mut Ui) {
        let mut persist = false;
        {
            let mut del = None;
            for (name, l) in &self.saved {
                ui.horizontal(|ui| {
                    if ui.button(name).clicked() {
                        self.name = name.clone();
                        self.current = l.clone();
                        persist = true;
                    }
                    if ui.small_button("×").clicked() {
                        del = Some(name.clone());
                    }
                });
            }
            if let Some(key) = del {
                self.saved.remove(&key);
                persist = true;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .char_limit(48)
                    .hint_text("Workspace name"),
            );
            if !self.name.trim().is_empty()
                && (self.saved.len() < 32 || self.saved.contains_key(&self.name))
                && ui.button("Save / replace layout").clicked()
            {
                self.saved.insert(self.name.clone(), self.current.clone());
                persist = true;
            }
            if ui.button("Restore default layout").clicked() {
                self.current = Default::default();
                persist = true;
            }
            for tools in [false, true] {
                let section = ui.collapsing(if tools { "Tool strip" } else { "Edit panels" }, |ui| {
                    let (order, off, labels) = if tools {
                        (
                            &mut self.current.tools,
                            &mut self.current.removed,
                            [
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
                            ],
                        )
                    } else {
                        (
                            &mut self.current.panels,
                            &mut self.current.hidden,
                            GROUPS.map(|(_, n)| n),
                        )
                    };
                    for (pos, id) in (*order).into_iter().enumerate() {
                        ui.horizontal(|ui| {
                            let mut on = !off[id];
                            if ui.checkbox(&mut on, labels[id]).changed() {
                                off[id] = !on;
                                persist = true;
                            }
                            if pos > 0 && ui.small_button("Up").clicked() {
                                order.swap(pos, pos - 1);
                                persist = true;
                            }
                            if pos < 11 && ui.small_button("Down").clicked() {
                                order.swap(pos, pos + 1);
                                persist = true;
                            }
                        });
                    }
                });
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(
                    egui::Id::new(("layout-section", tools)),
                    (section.header_response.rect, section.body_returned.is_some()),
                ));
                #[cfg(not(test))]
                let _ = section;
            }
            if !self.msg.is_empty() {
                ui.small(&self.msg);
            }
        }
        if persist {
            self.save();
        }
    }
    fn save(&mut self) {
        self.msg = desk::db()
            .and_then(|db| desk::put(&db, Self::KEY, self))
            .err()
            .unwrap_or_default();
    }
}
#[test]
fn layout_window_opens_only_on_click_and_sections_expand_inline() {
    let ctx = egui::Context::default();
    let mut state = State::default();
    let frame = |state: &mut State, events: Vec<egui::Event>| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 600.))),
            events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| state.panel_menu(ui, true));
            state.layout.window(ctx);
        });
    };
    frame(&mut state, vec![]);
    let button = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("panel-layout-button"))).unwrap().center();
    frame(&mut state, vec![egui::Event::PointerMoved(button)]);
    assert!(!state.layout.window_open);
    let click = |pos, pressed| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
    };
    frame(&mut state, vec![click(button, true)]);
    frame(&mut state, vec![click(button, false)]);
    assert!(state.layout.window_open);
    frame(&mut state, vec![]);
    let id = egui::Id::new(("layout-section", false));
    let (header, expanded) = ctx.data(|d| d.get_temp::<(Rect, bool)>(id)).unwrap();
    assert!(!expanded);
    let pos = header.center();
    frame(&mut state, vec![egui::Event::PointerMoved(pos), click(pos, true)]);
    frame(&mut state, vec![click(pos, false)]);
    frame(&mut state, vec![]);
    assert!(ctx.data(|d| d.get_temp::<(Rect, bool)>(id)).unwrap().1);
    assert!(state.layout.window_open);
    let saved = serde_json::to_value(&state.layout).unwrap();
    assert!(saved.get("window_open").is_none());
}

#[test]
fn expansion_supports_multiple_global_panels_and_empty_state() {
    let mut state = State::default();
    state.initialized = true;
    for i in [1, 2, 3] { state.set_panel_expanded(i, true); }
    assert_eq!(state.view.expanded[..10], [true, true, true, true, false, false, false, false, false, false]);
    state.set_all_panels(false);
    assert_eq!(state.view.expanded[..10], [false; 10]);
    assert!(state.current_group().is_none());
    state.set_all_panels(true);
    assert_eq!(state.view.expanded[..10], [true; 10]);
    assert!(!state.view.solo);
    assert!(!state.view.expanded[10] && !state.view.expanded[11]);
    state.view.solo = true;
    state.set_panel_expanded(2, true);
    assert_eq!(state.view.expanded[..10].iter().filter(|&&b| b).count(), 1);
    assert!(state.view.expanded[2]);
}

#[test]
fn returning_from_local_tool_keeps_all_panels_collapsed() {
    let mut state = State::default();
    state.show_group(Some(Basic(0)));
    state.set_all_panels(false);
    state.activate_tool(10);
    assert_eq!(state.local_section(), Some(4));
    state.activate_tool(9);
    assert!(state.current_group().is_none());
    assert_eq!(state.view.expanded[..10], [false; 10]);
}

#[test]
fn laptop_strip_can_reopen_and_restores_view_on_resize() {
    let mut state = State::default();
    let mut hidden = false;
    state.fit_filmstrip(true, &mut hidden);
    assert!(hidden);
    hidden = false;
    state.fit_filmstrip(true, &mut hidden);
    assert!(!hidden);
    state.fit_filmstrip(false, &mut hidden);
    assert!(!hidden);
    for saved in [true, false] {
        hidden = saved;
        state.fit_filmstrip(true, &mut hidden);
        assert!(hidden);
        state.fit_filmstrip(false, &mut hidden);
        assert_eq!(hidden, saved);
    }
}

#[test]
fn existing_develop_layout_keeps_tool_order_without_duplicate_toolbar() {
    let mut layout = Layout::default();
    layout.tools.swap(1, 4);
    let mut old = serde_json::to_value(&layout).unwrap();
    old.as_object_mut().unwrap().remove("rail");
    let restored: Layout = serde_json::from_value(old).unwrap();
    assert!(!restored.rail);
    assert_eq!(restored.tools, layout.tools);
    layout.rail = true;
    let custom: Layout = serde_json::from_value(serde_json::to_value(&layout).unwrap()).unwrap();
    assert!(custom.rail);
}

#[test]
fn bad_orders_rejected() {
    let mut l = Layouts::default();
    assert_eq!(&l.visible_tools()[..6], &[0, 1, 3, 4, 5, 6]);
    l.current.tools.swap(0, 4);
    l.current.removed[0] = true;
    assert_eq!(l.visible_tools()[0], 5);
    assert!(!l.visible_tools().contains(&0));
    assert!(l.current.valid());
    l.current.panels[1] = 100;
    assert!(!l.current.valid());
}
pub(super) const GROUPS: [(Group, &str); 12] = [
    (Basic(0), "Light"),
    (Basic(1), "Color"),
    (Advanced(3), "Effects"),
    (Advanced(0), "Curve"),
    (Advanced(1), "Color Mixer"),
    (Advanced(2), "Color Grading"),
    (Advanced(7), "Split Toning"),
    (Basic(4), "Detail"),
    (Basic(3), "Optics"),
    (Basic(2), "Geometry"),
    (Advanced(4), "Masking"),
    (Advanced(5), "Corrections"),
];

const TERMS: [&str; 12] = [
    "light exposure contrast shadows whites blacks highlights recovery clipping brightness",
    "color colour saturation vibrance temperature tint white balance wb kelvin",
    "effects grain size roughness texture clarity dehaze vignette midpoint feather highlights",
    "curve curves tone rgb red green blue points",
    "color colour mixer hsl hue saturation luminance point color colour sample swatch",
    "color colour grading shadows midtones highlights wheels",
    "split toning balance hue",
    "detail sharpening sharpness radius noise reduction chroma luminance denoise",
    "optics lens profile lensfun distortion vignette aberration",
    "geometry perspective angle rotate straighten horizontal vertical",
    "mask masking portrait eyes iris brush radial gradient lasso wand foreground sky selection range",
    "corrections repair heal clone dust spots remove defringe opacity feather source",
];
fn matches_tool(index: usize, query: &str) -> bool {
    query
        .split_whitespace()
        .all(|word| TERMS[index].contains(word))
}
fn profile_link(ui: &mut Ui) -> egui::Response {
    ui.button("Camera defaults and lens profiles…")
        .on_hover_text("Open the profile controls below. Camera defaults are separate from the Optics reset.")
}
#[test]
fn find_panels_by_effect() {
    for (i, (_, label)) in GROUPS.iter().enumerate() {
        assert!(matches_tool(i, &label.to_lowercase()))
    }
    assert!(matches_tool(10, "iris brush"));
    assert!(!matches_tool(8, "tone curve"));
    assert!(matches_tool(3, "tone curve"));
    assert!(matches_tool(2, "grain roughness"));
    assert!(matches_tool(2, "vignette midpoint"));
    assert!(matches_tool(2, "vignette highlights"));
    assert!(matches_tool(11, "repair opacity"));
    assert!(matches_tool(11, "clone source"));
    assert!(matches_tool(8, "lens profile"));
    assert!(matches_tool(8, "lensfun"));
}
#[test]
fn optics_profile_link_is_clickable() {
    use egui::{Event, Modifiers, PointerButton};
    let ctx = egui::Context::default();
    let mut at = egui::Pos2::ZERO;
    let mut clicked = false;
    for pressed in [None, Some(true), Some(false)] {
        let mut events = vec![Event::PointerMoved(at)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() });
        }
        let _ = ctx.run(egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 300.))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = profile_link(ui);
                at = response.rect.center();
                clicked |= response.clicked();
            });
        });
    }
    assert!(clicked);
}
impl State {
    // Hide only once when entering a short viewport. Users can still
    // reopen the strip, and enlarging restores the view's preference.
    pub(super) fn fit_filmstrip(&mut self, short: bool, hidden: &mut bool) {
        if short {
            if self.filmstrip_before_resize.is_none() {
                self.filmstrip_before_resize = Some(*hidden);
                *hidden = true;
            }
        } else if let Some(previous) = self.filmstrip_before_resize.take() {
            *hidden = previous;
        }
    }

    pub(super) fn current_group(&self) -> Option<Group> {
        match self.tab {
            0 => self.basic.map(Basic),
            3 => Some(Advanced(match self.advanced_ui.section() {
                6 => 5,
                i => i,
            })),
            _ => None,
        }
    }

    pub(super) fn local_section(&self) -> Option<usize> {
        match self.current_group() {
            Some(Advanced(i @ (4 | 5))) => Some(i),
            _ => None,
        }
    }
    fn clear_active_tool(&mut self) {
        self.search.clear();
        self.changed_only = false;
        self.ruler.clear();
        self.picker = false;
        self.sampler = false;
        self.loupe = false;
    }
    pub(super) fn activate_tool(&mut self, action: usize) {
        self.clear_active_tool();
        let local = self.local_section();
        match action {
            10 => self.show_group(Some(Advanced(4))),
            11 => self.show_group(Some(Advanced(5))),
            _ => {
                let previous = if local.is_some() {
                    self.previous_global.filter(|g| GROUPS.iter().position(|(item, _)| item == g)
                        .is_some_and(|i| i < 10 && self.view.expanded[i] && !self.layout.current.hidden[i]))
                        .or_else(|| self.layout.current.panels.iter().copied()
                            .find(|&i| i < 10 && self.view.expanded[i] && !self.layout.current.hidden[i])
                            .map(|i| GROUPS[i].0))
                } else { Some(self.previous_global.unwrap_or(Basic(0))) };
                self.show_group(previous);
                if local.is_some() {
                    self.jump = false;
                    self.loupe = self.view.compare;
                    self.split_loupe = self.view.compare;
                }
            }
        }
    }
    pub(super) fn show_group(&mut self, group: Option<Group>) {
        if let Some(global) = self.current_group()
            && self.local_section().is_none()
        {
            self.previous_global = Some(global);
        }
        self.advanced_ui.stop();
        match group {
            Some(Advanced(i)) => {
                self.tab = 3;
                self.advanced_ui.open(i);
            }
            other => {
                self.tab = 0;
                self.basic = if let Some(Basic(i)) = other {
                    Some(i)
                } else {
                    None
                };
            }
        }
        self.jump = true;
    }

    fn set_panel_expanded(&mut self, index: usize, open: bool) {
        if index >= 10 { return; }
        if open && self.view.solo { self.view.expanded[..10].fill(false); }
        self.view.expanded[index] = open;
        let next = if open {
            Some(GROUPS[index].0)
        } else {
            self.current_group().filter(|g| GROUPS.iter().position(|(item, _)| item == g)
                .is_some_and(|i| i < 10 && self.view.expanded[i] && !self.layout.current.hidden[i]))
                .or_else(|| self.layout.current.panels.iter().copied()
                    .find(|&i| i < 10 && self.view.expanded[i] && !self.layout.current.hidden[i])
                    .map(|i| GROUPS[i].0))
        };
        if self.current_group() != next { self.show_group(next); }
        self.jump = false;
        views::save_expansion(self);
    }
    fn set_all_panels(&mut self, open: bool) {
        if open { self.view.solo = false; }
        for i in 0..10 { self.view.expanded[i] = open && !self.layout.current.hidden[i]; }
        let next = if open {
            self.layout.current.panels.iter().copied().find(|&i| i < 10 && self.view.expanded[i]).map(|i| GROUPS[i].0)
        } else { None };
        self.show_group(next);
        self.jump = false;
        self.initialized = true;
        views::save_expansion(self);
    }
    fn panel_bulk_actions(&mut self, ui: &mut Ui) {
        if ui.button("Expand all").clicked() { self.set_all_panels(true); ui.close_menu(); }
        if ui.button("Collapse all").clicked() { self.set_all_panels(false); ui.close_menu(); }
        if ui.checkbox(&mut self.view.solo, "Solo mode").changed() {
            if self.view.solo {
                let selected = self.current_group().and_then(|g| GROUPS.iter().position(|(item, _)| *item == g)).filter(|&i| i < 10)
                    .or_else(|| (0..10).find(|&i| self.view.expanded[i]));
                self.view.expanded[..10].fill(false);
                if let Some(i) = selected { self.view.expanded[i] = true; }
            }
            views::save_expansion(self);
        }
    }
    fn panel_menu(&mut self, ui: &mut Ui, bulk: bool) {
        let layout_button = ui.button("Panel layouts…");
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("panel-layout-button"), layout_button.rect));
        if layout_button.clicked() {
            self.layout.window_open = true;
            ui.close_menu();
        }
        ui.checkbox(&mut self.view.histogram, "Show histogram / scope");
        ui.checkbox(&mut self.compact, "Compact sliders")
            .on_hover_text("Short windows use compact sliders automatically");
        if bulk { self.panel_bulk_actions(ui); }
        ui.collapsing("Open panel", |ui| {
            for (group, name) in GROUPS {
                if ui.selectable_label(self.current_group() == Some(group), name).clicked() {
                    if let Some(i) = GROUPS.iter().position(|(g, _)| *g == group).filter(|&i| i < 10)
                        && self.search.is_empty() && !self.changed_only {
                        self.set_panel_expanded(i, true);
                    } else {
                        self.show_group(Some(group));
                    }
                    ui.close_menu();
                }
            }
        });
    }
}

impl develop::Editor {
    fn white_balance(&mut self, ui: &mut Ui, raw: bool) {
        let matrix = self
            .state
            .charts
            .white(&self.file)
            .filter(|_| self.state.kelvin.is_none());
        let table = self.state.camera_table(&self.file);
        let reference = self
            .state
            .kelvin
            .or(self.state.as_shot.as_ref().map(|v| v.kelvin));
        let preset = |label, kelvin, legacy, tint| {
            let values = if let Some(matrix) = matrix {
                matrix.profile.adjustment(kelvin, tint)
            } else if let Some(table) = table {
                table.adjustment(kelvin)
            } else {
                Some((
                    reference.map_or(legacy, |base| super::calibrate::relative(base, kelvin)),
                    tint,
                ))
            };
            (label, values)
        };
        let options = [
            ("As Shot", Some((0., 0.))),
            preset("Daylight", 5500., 4., 1.),
            preset("Cloudy", 6500., 12., 2.),
            preset("Shade", 7500., 22., 3.),
            preset("Tungsten", 2850., -30., 1.),
            table.and_then(|t| t.fluorescent).map_or_else(
                || preset("Fluorescent", 4000., -12., 16.),
                |pair| ("Fluorescent", Some(pair)),
            ),
        ];
        ui.horizontal_wrapped(|ui| {
            ui.label("White balance").on_hover_text(if raw {
                "Relative to camera white balance"
            } else {
                "Relative to source white balance"
            });
            let r = &mut self.recipe;
            let name = options
                .iter()
                .find(|(_, value)| *value == Some((r.temperature, r.tint)))
                .map_or("Custom", |p| p.0);
            egui::ComboBox::from_id_salt("camera_wb")
                .width(94.)
                .selected_text(name)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(false,"Auto").clicked()
                        && let Some(src)=self.original.as_ref() {
                        if let Some((temp,tint))=crate::auto::photo_balance(src){
                            r.temperature=temp;
                            r.tint=tint;
                        } else {self.status="No usable colors for auto white balance".into();}
                    }
                    for (label, value) in options {
                        let Some((t,g))=value else{
                            ui.add_enabled(false,egui::Button::new(label)).on_disabled_hover_text("Outside camera gain range. Use manual calibration for the relative scale.");
                            continue;
                        };
                        if ui.selectable_label(name == label, label).clicked() {
                            r.temperature = t;
                            r.tint = g;
                        }
                    }
                });
            if super::chrome::icon(ui, 0, "White balance picker   W", self.state.picker, true, 23.) {
                self.toggle_picker();
            }
        });
    }

    fn white_balance_tools(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new(if self.state.kelvin.is_some() || self.state.sampler || !self.roll.pins.is_empty() { "White balance tools *" } else { "White balance tools" }).id_salt("white-balance-tools")
            .default_open(self.state.kelvin.is_some() || self.state.sampler || !self.roll.pins.is_empty())
            .show(ui, |ui| {
                self.calibrate(ui);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.state.sampler, "Sampler")
                        .on_hover_text("Place up to nine color pins")
                        .clicked()
                    {
                        self.state.toggle_sampler();
                    }
                    if !self.roll.pins.is_empty() && ui.small_button("Clear pins").clicked() {
                        self.roll.pins.clear();
                        self.save_pins();
                    }
                });
                if self.state.sampler {
                    self.pin_panel(ui);
                }
            });
    }

    fn profile_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("Profile");
            egui::ComboBox::from_id_salt("camera_profile")
                .width((ui.available_width() - 36.).max(115.))
                .selected_text(if self.recipe.camera_colour { "Camera Color" } else { "Standard" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.recipe.camera_colour, false, "Standard");
                    ui.selectable_value(&mut self.recipe.camera_colour, true, "Camera Color")
                        .on_hover_text("Reload RAW with camera calibration and a photographic contrast curve. Use Camera defaults to remember this for your model.");
                });
            self.recipe_menu(ui);
        });
    }

    fn group_list(&mut self, ui: &mut Ui, raw: bool) {
        // Defer switching until after layout so opening a section above the
        // old one cannot move a second button beneath the pointer mid-frame.
        if !self.state.changed_only
            && self.state.search.is_empty()
            && (self.state.view.changed_hidden(&self.recipe)
                || GROUPS.iter().enumerate().any(|(i, &(group, _))| {
                    self.state.layout.current.hidden[i]
                        && self.state.current_group() != Some(group)
                        && match group {
                            Basic(id) => reset_group(self.recipe.clone(), id) != self.recipe,
                            Advanced(id) => crate::advanced::modified(&self.recipe.advanced, id),
                        }
                }))
            && ui
                .button(Text::new("Show hidden adjustments").color(crate::accent()))
                .clicked()
        {
            self.state.changed_only = true;
        }
        let mut switch = None;
        let mut pointer_activation = false;
        let query = self.state.search.trim().to_lowercase();
        let mut visible = 0;
        let mut profile_jump = false;
        for index in self.state.layout.current.panels {
            let (group, label) = GROUPS[index];
            let active = self.state.current_group() == Some(group);
            let open = if index < 10 {
                (self.state.view.expanded[index] && !self.state.layout.current.hidden[index]) || active
            } else { active };
            if (matches!(group, Advanced(4 | 5)) && query.is_empty() && !self.state.changed_only)
                || !matches_tool(index, &query)
                || (self.state.layout.current.hidden[index]
                    && !open
                    && query.is_empty()
                    && !self.state.changed_only)
            {
                continue;
            }
            let modified = match group {
                Basic(i) => reset_group(self.recipe.clone(), i) != self.recipe,
                Advanced(i) => crate::advanced::modified(&self.recipe.advanced, i),
            };
            if self.state.changed_only && !modified && !open {
                continue;
            }
            visible += 1;
            ui.separator();
            let short = self.state.compact || ui.ctx().screen_rect().height() < 810.;
            let (row, _) = ui.allocate_exact_size(
                vec2(
                    ui.available_width(),
                    ui.spacing()
                        .interact_size
                        .y
                        .max(if short { 25. } else { 29. }),
                ),
                Sense::hover(),
            );
            let (eye_rect, r) = row.split_left_right_at_x(row.left() + 24.);
            let eye = ui.interact(eye_rect, ui.id().with(("panel-eye", index)), Sense::click());
            let target = match group {
                Basic(i) => eyes::Target::Basic(i),
                Advanced(i) => eyes::Target::Advanced(i),
            };
            if self
                .state
                .advanced_ui
                .eyes
                .paint(ui, eye_rect, eye, target, modified, true)
            {
                match group {
                    Basic(i) => self.recipe = reset_group(self.recipe.clone(), i),
                    Advanced(i) => crate::advanced::reset(&mut self.recipe.advanced, i),
                }
            }
            let header = ui.interact(r, ui.id().with(("panel-heading", index)), Sense::click());
            header.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    header.enabled(),
                    open,
                    label,
                )
            });
            let c = if modified {
                crate::accent()
            } else {
                crate::fg()
            };
            let origin = r.left_center() + vec2(9., 0.);
            let offsets = if open {
                [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
            } else {
                [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
            };
            ui.painter().add(egui::Shape::line(
                offsets.map(|v| origin + v).to_vec(),
                (1.6, c),
            ));
            ui.painter().text(
                r.left_center() + vec2(22., 0.),
                egui::Align2::LEFT_CENTER,
                label,
                egui::TextStyle::Button.resolve(ui.style()),
                c,
            );
            if modified {
                ui.painter()
                    .circle_filled(r.right_center() - vec2(8., 0.), 3., c);
            }
            if header.hovered() {
                ui.painter().hline(
                    header.rect.x_range(),
                    header.rect.bottom(),
                    (1., crate::accent()),
                );
            }
            if header.clicked() {
                if index < 10 && self.state.search.is_empty() && !self.state.changed_only {
                    self.state.set_panel_expanded(index, !open);
                } else {
                    switch = Some((!open).then_some(group));
                }
            }
            let header = header.on_hover_text("Right-click for reset and panel options");
            header.context_menu(|ui| {
                if ui
                    .add_enabled(modified, egui::Button::new(format!("Reset {label}")))
                    .clicked()
                {
                    match group {
                        Basic(i) => self.recipe = reset_group(self.recipe.clone(), i),
                        Advanced(i) => crate::advanced::reset(&mut self.recipe.advanced, i),
                    }
                    ui.close_menu();
                }
                ui.separator();
                self.state.panel_menu(ui, true);
            });
            if open {
                if active && std::mem::take(&mut self.state.jump) {
                    header.scroll_to_me(Some(Align::Min));
                }
                let panel = ui.push_id(label, |ui| match group {
                    Basic(i) => {
                        if i == 0 && raw && (self.recipe.recover || !self.state.search.is_empty()) {
                            ui.checkbox(&mut self.recipe.recover, "Recover RAW highlights")
                                .on_hover_text("Reload the RAW file to blend partially clipped channels. Fully clipped detail cannot be restored.");
                        }
                        if i == 0 && (self.state.channels || !self.state.search.is_empty()) {
                            ui.checkbox(&mut self.state.channels, "Show clipped RGB channels")
                                .on_hover_text("Output clipping in channel colours. White means all three channels clip. Black means none.");
                        }
                        if i == 1 {
                            self.white_balance(ui, raw);
                        }
                        adjustments(ui, &mut self.recipe, i, &mut self.state);
                        if i == 1 { self.white_balance_tools(ui); }
                        if i == 4 {
                            egui::CollapsingHeader::new(if !self.recipe.process18 { "Processing options *" } else { "Processing options" }).id_salt("detail-processing")
                                .default_open(!self.recipe.process18)
                                .show(ui, |ui| {
                                    ui.checkbox(&mut self.recipe.process18, "1.8 detail and highlight processing")
                                        .on_hover_text("Use shadow-aware denoising and halo control. With RAW recovery, estimate clipped colours and compress bright tones on CPU.");
                                });
                        }
                        if i == 3 {
                            profile_jump = profile_link(ui).clicked();
                        }
                    }
                    Advanced(i) => {
                        let saved = (!active).then(|| self.state.advanced_ui.display_section(i));
                        crate::advanced::ui(ui, &mut self.recipe, &mut self.state.advanced_ui, &self.hist, &self.file);
                        if let Some(saved) = saved { self.state.advanced_ui.restore_display_section(saved); }
                    }
                });
                if !active && matches!(group, Advanced(_))
                    && panel.response.contains_pointer() && ui.input(|input| input.pointer.any_pressed()) {
                    switch = Some(Some(group));
                    pointer_activation = true;
                }
            }
        }
        if visible == 0 {
            ui.weak("No matching panels");
        }
        if let Some(next) = switch {
            self.state.show_group(next);
            if pointer_activation { self.state.jump = false; }
            ui.ctx().request_repaint();
        }
        ui.separator();
        self.state.profiles.ui(ui, &self.file, &mut self.recipe, profile_jump);
        if ui.button("Reset all adjustments").clicked() {
            self.recipe = Recipe::default();
            self.state.fit();
            self.before = false;
        }
    }

    pub(super) fn edit_panel(&mut self, ui: &mut Ui, ready: bool, raw: bool, automatic: &mut bool) {
        self.state.layout.window(ui.ctx());
        if !self.state.initialized {
            self.state.initialized = true;
            self.state.basic = Some(if self.show_detail {
                4
            } else if self.show_optics {
                3
            } else {
                0
            });
            self.state.jump = self.state.tab == 3 || self.show_detail || self.show_optics;
        }
        if self.state.tab == 2 && self.sync_count == 0 {
            self.state.tab = 0;
        }
        ui.spacing_mut().item_spacing = vec2(5., 3.);
        super::reserve_scrollbar(ui);
        let height = ui.available_height();
        let short = height < 550. || (ui.spacing().interact_size.y >= 30. && height < 690.);
        // Keep the working scope and tool switcher independent of both scroll areas.
        let popup = self.state.view.histogram && height < 375.;
        if !popup {
            self.charts(ui);
        } else if height >= 315. && self.state.view.scope != super::scope::Mode::Scope {
            self.clipping_buttons(ui);
        }
        let local = self.state.local_section();
        let mut activate = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = 4.;
            let rail = self.state.layout.current.rail;
            let compact_tools = !rail && popup && ui.available_width() < 310.;
            if self.state.layout.current.rail {
                ui.strong(match (local, self.state.tab) {
                    (Some(4), _) => "Masking",
                    (Some(_), _) => "Corrections",
                    (_, 1) => "History",
                    (_, 2) => "Sync",
                    _ => "Edit",
                });
            }
            for (id, title, active) in [
                (
                    9,
                    "Edit · Global adjustments",
                    local.is_none() && !self.state.picker && matches!(self.state.tab, 0 | 3),
                ),
                (2, "Crop and straighten   C", false),
                (
                    11,
                    "Corrections · Patch, Heal and Clone   Q",
                    local == Some(5),
                ),
                (
                    10,
                    "Masking · Brush, gradients and ranges   Shift+W",
                    local == Some(4),
                ),
                (0, "White balance picker   W", self.state.picker),
                (16, "History and snapshots", self.state.tab == 1),
            ] {
                if rail || (compact_tools && id == 16) {
                    continue;
                }
                if super::chrome::icon(ui, id, title, active, ready, 32.) {
                    activate = Some(id);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("…", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((ui.ctx().screen_rect().height() - 80.).max(100.))
                        .show(ui, |ui| {
                    if compact_tools
                        && ui
                            .add_enabled(ready, egui::Button::new("History and snapshots"))
                            .clicked()
                    {
                        activate = Some(16);
                        ui.close_menu();
                    }
                    if self.sync_count > 0
                        && ui
                            .add_enabled(ready, egui::Button::new("Sync edits…"))
                            .clicked()
                    {
                        activate = Some(13);
                        ui.close_menu();
                    }
                    if !self.recipe.soft_tone
                        && ui
                            .add_enabled(ready, egui::Button::new("Update legacy tone response"))
                            .on_hover_text(
                                "Switch to the new tone response. Undo to restore this version.",
                            )
                            .clicked()
                    {
                        self.recipe.soft_tone = true;
                        ui.close_menu();
                    }
                    ui.set_min_width(182.);
                    if ui
                        .checkbox(&mut self.state.layout.current.rail, "Vertical tool strip")
                        .on_hover_text(
                            "Move tools between the row below the histogram and the right edge",
                        )
                        .changed()
                    {
                        self.state.layout.save();
                        ui.close_menu();
                    }
                    if ui.button("Find tool   Ctrl+F").clicked() {
                        self.state.activate_tool(9);
                        self.state.find_tool = true;
                        ui.close_menu();
                    }
                    if raw && self.state.filmstrip_before_resize.is_some() {
                        ui.collapsing("Profile", |ui| {
                            ui.add_enabled_ui(ready, |ui| {
                                ui.selectable_value(
                                    &mut self.recipe.camera_colour,
                                    false,
                                    "Standard",
                                );
                                ui.selectable_value(
                                    &mut self.recipe.camera_colour,
                                    true,
                                    "Camera Color",
                                );
                            });
                        });
                    }
                    self.state.panel_bulk_actions(ui);
                    ui.collapsing("Panels", |ui| self.state.panel_menu(ui, false));
                    ui.collapsing("Preview", |ui| {
                        ui.set_min_width(230.);
                        ui.label(format!(
                            "{}    {} × {}",
                            decode::extension(&self.file).to_uppercase(),
                            self.dimensions[0],
                            self.dimensions[1]
                        ));
                        ui.add_enabled(
                            self.gpu_available && !self.exporting,
                            egui::Checkbox::new(&mut self.gpu, "GPU preview"),
                        );
                        ui.checkbox(&mut self.state.channels, "Show clipped RGB channels");
                        if raw {
                            ui.add_enabled(
                                ready,
                                egui::Checkbox::new(
                                    &mut self.recipe.recover,
                                    "Recover RAW highlights",
                                ),
                            );
                        }
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
            ui.small("Preview");
            let mut mode = self.state.preview;
            let normal = Diagnostic::Normal;
            let focus = Diagnostic::Focus(self.state.focus_strength);
            for (v, label, hint) in [
                (normal, "RGB", "Normal preview"),
                (Diagnostic::Red, "R", "Red channel"),
                (Diagnostic::Green, "G", "Green channel"),
                (Diagnostic::Blue, "B", "Blue channel"),
                (Diagnostic::Gray, "Y", "Brightness"),
                (
                    focus,
                    "Focus",
                    "Shift+F • Green marks fine contrast. Check at 100%. Noise can also register.",
                ),
            ] {
                if ui
                    .selectable_label(mode == v && !self.state.channels, label)
                    .on_hover_text(hint)
                    .clicked()
                {
                    mode = v;
                    self.state.channels = false;
                }
            }
            self.state.preview = mode;
        });
                    });
                    self.state.quick.menu(ui);
                    if !self.state.view.proof && self.state.proof.nested_ui(ui) {
                        self.invalidate_display();
                    }
                    ui.separator();
                    for (id, label) in [
                        (0, "White balance   W"),
                        (1, "Straighten   A"),
                        (3, "Loupe   L"),
                        (5, "Grid   G"),
                        (4, "Compare"),
                        (14, "Floating presets"),
                    ] {
                        if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                            self.roll.command = Some(id);
                            ui.close_menu();
                        }
                    }
                        });
                })
                .response
                .on_hover_text("More tools and panel settings");
                if popup {
                    self.scope_menu(ui);
                }
                if rail && local.is_none() && matches!(self.state.tab, 0 | 3) {
                    let presets = !raw || self.state.filmstrip_before_resize.is_some();
                    ui.add_enabled_ui(ready, |ui| self.quick_edits(ui, automatic, presets));
                }
            });
        });
        if let Some(id) = activate {
            self.before = false;
            match id {
                2 => {
                    self.state.framing = Some(crate::crop::Workspace::new(
                        crate::crop::Mode::Crop,
                        self.recipe.clone(),
                    ))
                }
                0 => self.roll.command = Some(0),
                13 | 16 => {
                    if local.is_some() {
                        self.state.activate_tool(9);
                    }
                    self.state.clear_active_tool();
                    self.state.tab = if id == 13 { 2 } else { 1 };
                }
                _ => self.state.activate_tool(id),
            }
        }
        if self.state.picker {
            let opts = self
                .state
                .precision
                .get_or_insert_with(crate::precision::Options::load);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                ui.spacing_mut().button_padding.x = 3.;
                ui.strong("WB");
                egui::ComboBox::from_id_salt("picker patch")
                    .width(59.)
                    .selected_text(format!("{}×{}", opts.sample, opts.sample))
                    .show_ui(ui, |ui| {
                        for size in [1, 3, 5, 11] {
                            ui.selectable_value(&mut opts.sample, size, format!("{size}×{size}"));
                        }
                    })
                    .response
                    .on_hover_text("Average this many source pixels");
                let mut dismiss = !opts.stay;
                if ui
                    .checkbox(&mut dismiss, "Auto dismiss")
                    .on_hover_text("Leave the picker after a successful sample")
                    .changed()
                {
                    opts.stay = !dismiss;
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Exit white balance picker · Esc")
                    .clicked()
                {
                    self.state.picker = false;
                }
            });
            ui.horizontal_wrapped(|ui| {
                opts.menu(ui, &mut self.status);
                if let Some([r, g, b]) = self.state.wb_hover {
                    let pct = |v: u8| v as f32 * 100. / 255.;
                    ui.small(format!(
                        "R {:.1}  G {:.1}  B {:.1} %",
                        pct(r),
                        pct(g),
                        pct(b)
                    ));
                } else {
                    ui.small("Drag to sample · Release to apply");
                }
            });
        }
        if let Some(section) = self.state.local_section() {
            if ready
                && self
                    .state
                    .local_snapshot
                    .as_ref()
                    .is_none_or(|s| s.section != section)
            {
                self.state.local_snapshot = Some(crate::advanced::LocalSnapshot::new(
                    section,
                    &self.recipe.advanced,
                ));
            }
            let scope = self.state.advanced_ui.scope(&self.recipe.advanced);
            let modified = crate::advanced::modified(&self.recipe.advanced, section);
            ui.horizontal(|ui| {
                if section == 5
                    && !modified
                    && self
                        .state
                        .local_snapshot
                        .as_ref()
                        .is_none_or(|snap| !snap.had_corrections())
                {
                    return;
                }
                if section == 4 && !modified && !self.state.advanced_ui.creating_mask() {
                    if self
                        .state
                        .local_snapshot
                        .as_ref()
                        .is_some_and(|s| s.has_masks())
                        && ui
                            .add_enabled(ready, egui::Button::new("Undo mask changes"))
                            .on_hover_text("Restore masks from when this tool opened")
                            .clicked()
                        && let Some(previous) = self.state.local_snapshot.take()
                    {
                        previous.restore(&mut self.recipe.advanced);
                        self.state.activate_tool(9);
                    }
                    return;
                }
                if self.state.advanced_ui.eyes.button(
                    ui,
                    eyes::Target::Advanced(section),
                    modified,
                    true,
                ) {
                    self.state.advanced_ui.stop();
                    crate::advanced::reset(&mut self.recipe.advanced, section);
                }
                if section == 4 {
                    if self.state.advanced_ui.creating_mask() {
                        if ui
                            .button("Back")
                            .on_hover_text("Return to the active mask (Esc)")
                            .clicked()
                        {
                            self.state.advanced_ui.dismiss_mask_picker();
                        }
                        ui.add(egui::Label::new(Text::new(&scope).strong()).truncate())
                            .on_hover_text(&scope);
                        return;
                    }
                }
                if section == 4
                    && ui
                        .small_button("Layers")
                        .on_hover_text("Show the list and active tool")
                        .clicked()
                {
                    self.state.jump = true;
                }
                if ui
                    .small_button("Keep")
                    .on_hover_text("Keep local adjustments and return to global editing")
                    .clicked()
                {
                    self.state.local_snapshot = None;
                    self.state.activate_tool(9);
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Revert").small())
                    .on_hover_text("Revert this tool's edits since it opened")
                    .clicked()
                    && let Some(previous) = self.state.local_snapshot.take()
                {
                    previous.restore(&mut self.recipe.advanced);
                    self.state.activate_tool(9);
                }
                if section != 4 {
                    ui.add(
                        egui::Label::new(Text::new(&scope).strong().color(crate::accent()))
                            .truncate(),
                    )
                    .on_hover_text(scope);
                }
            });
            if self.state.local_section().is_none() {
                return;
            }
            let mut list = egui::ScrollArea::vertical()
                .id_salt((
                    "local-adjustments",
                    section,
                    self.state.advanced_ui.creating_mask(),
                ))
                .animated(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .auto_shrink([false, false]);
            if std::mem::take(&mut self.state.jump) {
                list = list.vertical_scroll_offset(0.);
            }
            list.show(ui, |ui| {
                ui.add_enabled_ui(ready, |ui| {
                    crate::advanced::ui(
                        ui,
                        &mut self.recipe,
                        &mut self.state.advanced_ui,
                        &self.hist,
                        &self.file,
                    );
                });
            });
            return;
        }
        self.state.local_snapshot = None;
        if self.state.view.proof {
            ui.horizontal_wrapped(|ui| {
                if self.state.proof.ui(ui) {
                    self.invalidate_display();
                }
                ui.small("Printer ICC · preview only");
            });
        }
        if !short {
            self.edit_header(ui, ready, raw, automatic);
        }
        let tab = if self.state.tab == 3 {
            0
        } else {
            self.state.tab
        };
        egui::ScrollArea::vertical()
            .id_salt(("camera_tab", tab, short))
            .animated(!short)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if short {
                    self.edit_header(ui, ready, raw, automatic);
                }
                ui.add_enabled_ui(ready, |ui| match self.state.tab {
                    1 => self.history_panel(ui),
                    2 => self.sync_panel(ui),
                    _ => self.group_list(ui, raw),
                });
            });
    }
    fn quick_edits(&mut self, ui: &mut Ui, automatic: &mut bool, presets: bool) {
        ui.spacing_mut().button_padding.x = 5.;
        ui.spacing_mut().item_spacing.x = 4.;
        if presets {
            self.recipe_menu(ui);
        }
        let size = vec2(53., ui.spacing().interact_size.y.max(25.));
        if ui
            .add(
                egui::Button::new("B&W")
                    .min_size(size)
                    .selected(self.recipe.saturation == -100.),
            )
            .on_hover_text("Toggle full desaturation")
            .clicked()
        {
            let sat = &mut self.recipe.saturation;
            if *sat == -100. {
                *sat = self.state.color_restore.take().unwrap_or_default();
            } else {
                self.state.color_restore = Some(*sat);
                *sat = -100.;
            }
        }
        if ui
            .add(egui::Button::new("Auto").min_size(size))
            .on_hover_text("Estimate tonal adjustments from image statistics")
            .clicked()
        {
            *automatic = true;
        }
    }

    fn edit_header(&mut self, ui: &mut Ui, ready: bool, raw: bool, automatic: &mut bool) {
        if self.named.branch.is_some() && !self.roll.has_working_picks() {
            super::chrome::before_reference_menu(ui, &mut self.named);
        }
        if matches!(self.state.tab, 0 | 3) {
            let profile = raw && self.state.filmstrip_before_resize.is_none();
            if !self.state.layout.current.rail {
                ui.horizontal(|ui| {
                    ui.strong("Edit");
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(ready, |ui| self.quick_edits(ui, automatic, !profile));
                    });
                });
            }
            if profile {
                ui.add_enabled_ui(ready, |ui| self.profile_row(ui));
            }
        }
        if self.state.loupe {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.state.split_loupe, "100% Before | After");
                if self.state.split_loupe {
                    return;
                }
                egui::ComboBox::from_id_salt("camera_loupe")
                    .width(58.)
                    .selected_text(format!("{}%", 100u32 << self.state.power))
                    .show_ui(ui, |ui| {
                        for n in 0..=2 {
                            ui.selectable_value(
                                &mut self.state.power,
                                n,
                                format!("{}%", 100u32 << n),
                            );
                        }
                    });
            });
        }
        if self.state.ruler.active {
            let opts = self
                .state
                .precision
                .get_or_insert_with(crate::precision::Options::load);
            ui.horizontal_wrapped(|ui| {
                opts.menu(ui, &mut self.status);
                ui.small(if opts.fine {
                    "Drag endpoints · Enter applies"
                } else {
                    "Hold either point to magnify"
                });
            });
        }
        if self.sync_count > 0 && self.sync.active() {
            ui.colored_label(
                crate::accent(),
                format!(
                    "Sync on Done   ·   {} of {} selected",
                    self.sync.approved(),
                    self.sync_count
                ),
            );
        }
        if matches!(self.state.preview, Diagnostic::Focus(_)) {
            ui.add(egui::Slider::new(&mut self.state.focus_strength, 0..=100).text("Sensitivity"));
            self.state.preview = Diagnostic::Focus(self.state.focus_strength);
        }
        if matches!(self.state.tab, 0 | 3)
            && (self.state.find_tool
                || !self.state.search.is_empty()
                || self.state.changed_only
                || ui.data(|d| {
                    d.get_temp::<bool>(ui.id().with("show-find"))
                        .unwrap_or_default()
                }))
        {
            let open = ui.id().with("show-find");
            ui.data_mut(|d| d.insert_temp(open, true));
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.state.search)
                        .desired_width((ui.available_width() - 108.).max(60.))
                        .hint_text("Find tool  Ctrl+F"),
                );
                if std::mem::take(&mut self.state.find_tool) {
                    field.request_focus();
                    field.scroll_to_me(Some(Align::Center));
                }
                if field.changed() {
                    self.state.show_group(None);
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let q = self.state.search.trim().to_lowercase();
                    if !q.is_empty()
                        && let Some(i) = (0..GROUPS.len()).find(|&i| matches_tool(i, &q))
                    {
                        self.state.changed_only = false;
                        self.state.search.clear();
                        ui.data_mut(|d| d.insert_temp(open, false));
                        self.state.show_group(Some(GROUPS[i].0));
                    }
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Clear filters")
                    .clicked()
                {
                    self.state.search.clear();
                    self.state.changed_only = false;
                    ui.data_mut(|d| d.insert_temp(open, false));
                }
                if ui
                    .toggle_value(&mut self.state.changed_only, "Changed")
                    .on_hover_text("Show panels with changes")
                    .changed()
                {
                    self.state.show_group(None);
                }
            });
        }
    }
}

#[cfg(test)]
mod laptop {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput};
    fn run(
        ctx: &egui::Context,
        size: Vec2,
        touch: bool,
        events: Vec<Event>,
        mut draw: impl FnMut(&mut Ui),
    ) -> egui::FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::SidePanel::right("edit-test")
                    .exact_width(285.)
                    .frame(egui::Frame::NONE.inner_margin(10.))
                    .show(ctx, |ui| {
                        if touch {
                            ui.spacing_mut().interact_size.y = 34.;
                            ui.spacing_mut().scroll.bar_width = 16.;
                            ui.spacing_mut().button_padding.y = 6.;
                        }
                        ui.spacing_mut().item_spacing = vec2(5., 3.);
                        reserve_scrollbar(ui);
                        egui::ScrollArea::vertical()
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                draw(ui);
                                ui.add_space(900.);
                            });
                    });
            },
        )
    }
    #[test]
    fn narrow_panel_groups_fit_beside_scrollbar() {
        let mut failures = Vec::new();
        for (size, touch) in [
            (vec2(960., 600.), false),
            (vec2(1024., 640.), true),
            (vec2(1366., 768.), false),
        ] {
            let ctx = egui::Context::default();
            for (group, name) in GROUPS {
                let mut s = State::default();
                s.show_group(Some(group));
                let mut recipe = Recipe::default();
                let mut extra = 0.;
                for _ in 0..3 {
                    run(&ctx, size, touch, vec![], |ui| {
                        let width = ui.available_width();
                        match group {
                            Basic(i) => adjustments(ui, &mut recipe, i, &mut s),
                            Advanced(_) => crate::advanced::ui(
                                ui,
                                &mut recipe,
                                &mut s.advanced_ui,
                                &Default::default(),
                                std::path::Path::new("sample.NEF"),
                            ),
                        }
                        extra = ui.min_rect().width() - width;
                    });
                }
                if extra > 1. {
                    failures.push((size, touch, name, extra));
                }
            }
        }
        assert!(failures.is_empty(), "Horizontal overflow: {failures:?}");
    }
    #[test]
    fn endpoint_drag_uses_padded_area_not_scroll_track() {
        for (touch, dx) in [(false, 0.), (true, 0.), (false, -20.), (true, -20.)] {
            let ctx = egui::Context::default();
            let mut s = State::default();
            s.advanced_ui.select_point_curve_for_test();
            let mut r = Recipe::default();
            let mut frame = |events| {
                run(&ctx, vec2(960., 600.), touch, events, |ui| {
                    crate::advanced::ui(
                        ui,
                        &mut r,
                        &mut s.advanced_ui,
                        &Default::default(),
                        std::path::Path::new("sample.NEF"),
                    );
                })
            };
            frame(vec![]);
            let out = frame(vec![]);
            let white = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Circle(c) if c.radius == 4.5 => Some(c.center),
                    _ => None,
                })
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .unwrap();
            assert!(white.x < 960. - 10. - if touch { 26. } else { 18. });
            let start = white + vec2(6., -3.);
            let end = start + vec2(dx, 50.);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![Event::PointerMoved(start), button(start, true)]);
            frame(vec![Event::PointerMoved(end)]);
            frame(vec![button(end, false)]);
            let result = serde_json::to_value(&r.advanced).unwrap();
            assert!(result["curves"][0][8].as_i64().unwrap() < -40);
            assert_eq!(result["curves"][0][7], 0);
            if dx < 0. {
                let x = result["curve_inputs"][0][8].as_u64().unwrap();
                assert!((224..255).contains(&x));
            } else {
                assert!(result.get("curve_inputs").is_none());
            }
        }
    }
}

#[test]
fn pinned_tools_restore_global_panel_and_clear_filters() {
    let mut state = State::default();
    state.set_panel_expanded(3, true);
    state.search = "curve".into();
    state.changed_only = true;
    state.activate_tool(10);
    assert_eq!(state.local_section(), Some(4));
    assert!(state.search.is_empty() && !state.changed_only);
    state.activate_tool(11);
    assert_eq!(state.local_section(), Some(5));
    state.activate_tool(9);
    assert!(state.current_group() == Some(Advanced(0)));
    assert!(!state.jump);
}
