//! Editor-only commands and vector glyphs. No texture allocation or file reads.
use super::*;
use crate::develop::Editor;

pub(super) fn before_reference_menu(ui: &mut Ui, named: &mut crate::develop::versions::Named) {
    if named.baseline.is_none() { return; }
    let name = if named.label.is_empty() { "Snapshot" } else { &named.label };
    let short: String = name.chars().take(18).collect();
    let caption = if name.chars().count() > 18 { format!("Reference: {short}…") } else { format!("Reference: {short}") };
    let full = name.to_owned();
    let response = ui.menu_button(caption, |ui| {
        ui.label(format!("Before: {full}"));
        let reset = ui.button("Use original as Before");
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("before-reference-reset"), reset.rect));
        if reset.clicked() {
            named.baseline = None;
            named.label = "Original".into();
            ui.close_menu();
            ui.ctx().request_repaint();
        }
    }).response.on_hover_text(format!("Before: {full}"));
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("before-reference-menu"), response.rect));
    #[cfg(not(test))]
    let _ = response;
}
#[test]
fn before_reference_menu_restores_original() {
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect};
    let ctx = egui::Context::default();
    let baseline = develop::Recipe { exposure: -1., ..Default::default() };
    let mut named = crate::develop::versions::Named::default();
    named.set_before("A long snapshot name for comparison".into(), baseline);
    let mut frame = |events: Vec<Event>| {
        let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| before_reference_menu(ui, &mut named));
        });
    };
    let event = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() };
    frame(vec![]);
    let at = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("before-reference-menu"))).unwrap().center();
    frame(vec![Event::PointerMoved(at), event(at, true)]);
    frame(vec![event(at, false)]);
    frame(vec![]);
    let at = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("before-reference-reset"))).unwrap().center();
    frame(vec![Event::PointerMoved(at), event(at, true)]);
    frame(vec![event(at, false)]);
    drop(frame);
    assert!(named.baseline.is_none());
    assert_eq!(named.label, "Original");
}

fn inline_guide_choices(ui: &mut Ui) {
    egui::CollapsingHeader::new(format!(
        "Grid pattern · {}",
        crate::crop::GUIDES[super::guide_style(ui.ctx())]
    ))
    .id_salt("develop-gear-grid-pattern")
    .show(ui, super::guide_menu);
}

#[test]
fn gear_grid_choices_open_on_click_not_hover() {
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect};
    let ctx = egui::Context::default();
    let frame = |events: Vec<Event>| ctx.run(egui::RawInput {
        events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 500.))), ..Default::default()
    }, |ctx| {
        egui::CentralPanel::default().show(ctx, inline_guide_choices);
    });
    let rect_for = |out: &egui::FullOutput, label: &str| out.shapes.iter().find_map(|s| {
        if let egui::Shape::Text(t) = &s.shape && t.galley.text() == label {
            Some(Rect::from_min_size(t.pos, t.galley.size()))
        } else { None }
    });
    let initial = frame(vec![]);
    let header = rect_for(&initial, "Grid pattern · Thirds").unwrap().center();
    let hovered = frame(vec![Event::PointerMoved(header)]);
    assert!(rect_for(&hovered, "Golden ratio").is_none());
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() };
    frame(vec![button(header, true)]);
    frame(vec![button(header, false)]);
    let mut expanded = frame(vec![]);
    for _ in 0..20 { expanded = frame(vec![]); }
    let choice = rect_for(&expanded, "Golden ratio").unwrap().center();
    frame(vec![Event::PointerMoved(choice), button(choice, true)]);
    frame(vec![button(choice, false)]);
    assert_eq!(super::guide_style(&ctx), 4);
}

pub(super) fn icon(
    ui: &mut Ui,
    index: usize,
    title: &str,
    active: bool,
    enabled: bool,
    size: f32,
) -> bool {
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(vec2(32., size)).frame(false),
    );
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, active, title)
    });
    if index == 5 {
        resp.context_menu(super::guide_menu);
    }
    let r = resp.rect;
    let p = ui.painter();
    let c = if !enabled {
        muted().gamma_multiply(0.42)
    } else if active {
        accent()
    } else {
        fg()
    };
    if active || resp.hovered() {
        p.rect_filled(
            r,
            4.,
            if active {
                accent().gamma_multiply(0.15)
            } else {
                raised()
            },
        );
    }
    let at = |x: f32, y: f32| r.center() + vec2(x, y);
    let line = |x, y, a, b| {
        p.line_segment([at(x, y), at(a, b)], (1.45, c));
    };
    let circle = |x, y, r| {
        p.circle_stroke(at(x, y), r, (1.4, c));
    };
    let square = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_center_size(at(x, y), vec2(w, h)),
            1.,
            (1.35, c),
            egui::StrokeKind::Middle,
        );
    };
    match index {
        0 => {
            circle(4., -4., 3.);
            line(2., -2., -5., 5.);
            line(0., -5., 5., 0.);
            line(-5., 5., -7., 7.);
            line(-4., 2., -1., 5.);
        }
        1 => {
            line(-9., 4., 8., -4.);
            line(-7., 8., 10., 0.);
            for i in 0..5 {
                let x = -9. + 4. * i as f32;
                let y = 4. - 2. * i as f32;
                line(x, y, x + 1., y + 2.);
            }
        }
        2 => {
            line(-5., -9., -5., 5.);
            line(-5., 5., 9., 5.);
            line(-9., -5., 5., -5.);
            line(5., -5., 5., 9.);
            line(-3., 3., 8., -8.);
        }
        3 => {
            circle(-2., -2., 6.);
            line(2., 2., 8., 8.);
            line(-5., -2., 1., -2.);
            line(-2., -5., -2., 1.);
        }
        4 => {
            square(0., 0., 17., 13.);
            line(0., -9., 0., 9.);
            p.rect_filled(Rect::from_min_max(at(1., -5.), at(7., 5.)), 0., c);
        }
        5 => {
            square(0., 0., 16., 16.);
            for i in [-2.7, 2.7] {
                line(i, -8., i, 8.);
                line(-8., i, 8., i);
            }
        }
        9 => {
            for (x, y) in [(-3., -6.), (4., 0.), (-1., 6.)] {
                line(-8., y, x - 2., y);
                circle(x, y, 2.);
                line(x + 2., y, 8., y);
            }
        }
        10 => {
            for i in 0..16 {
                let a = i as f32 * std::f32::consts::TAU / 16.;
                p.circle_filled(at(8. * a.cos(), 8. * a.sin()), 1., c);
            }
            circle(0., 0., 4.);
        }
        11 => {
            line(-8., 2., 2., -8.);
            line(2., -8., 8., -2.);
            line(8., -2., 0., 6.);
            line(-8., 2., -4., 6.);
            line(-4., 6., 8., 6.);
            line(-4., -2., 2., 4.);
        }
        12 => {
            square(-2., -2., 12., 12.);
            line(-4., 8., 8., 8.);
            line(8., 8., 8., -4.);
        }
        13 => {
            line(-8., -4., 8., -4.);
            line(4., -8., 8., -4.);
            line(4., 0., 8., -4.);
            line(-8., 4., 8., 4.);
            line(-8., 4., -4., 0.);
            line(-8., 4., -4., 8.);
        }
        14 => {
            circle(-3., 2., 5.5);
            circle(3., -2., 5.5);
        }
        16 => {
            circle(0., 0., 8.);
            line(0., -5., 0., 0.);
            line(0., 0., 4., 2.);
        }
        _ => {}
    }
    resp.on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), title))
        .clicked()
}

impl Editor {
    pub(crate) fn zoom_controls(&mut self, ui: &mut Ui) {
        if ui
            .selectable_label(!self.state.native && self.state.zoom <= 1., "Fit")
            .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), "Ctrl+0"))
            .clicked()
        {
            self.state.fit();
        }
        if ui
            .selectable_label(self.state.native, "100%")
            .on_hover_text(crate::hotkeys::tool_hint(
                ui.ctx(),
                "Native detail   Ctrl+1 / Z",
            ))
            .clicked()
        {
            self.state.toggle_native();
        }
        if ui.button("−").clicked() {
            self.state.magnify(0.8, Vec2::ZERO);
        }
        if !self.state.native {
            ui.small(format!("{:.2}×", self.state.zoom.max(1.)))
                .on_hover_text("Magnification relative to fit");
        }
        if ui.button("+").clicked() {
            self.state.magnify(1.25, Vec2::ZERO);
        }
    }
    pub(crate) fn compare_controls(&mut self, ui: &mut Ui) {
        ui.separator();
        if ui
            .selectable_label(self.before, "Before")
            .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), "Toggle Before reference   P"))
            .clicked()
        {
            self.before = !self.before;
        }
        before_reference_menu(ui, &mut self.named);
        if ui
            .selectable_label(self.clipping.contains(&true), "Clipping")
            .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), "Both warnings   J"))
            .clicked()
        {
            self.toggle_clipping();
        }
    }
    pub(crate) fn bars(&mut self, ctx: &egui::Context, i: usize, n: usize) {
        let short = ctx.screen_rect().height() < 520.;
        self.state.fit_filmstrip(short, &mut self.roll.hidden);
        let dragging_mask = self.state.advanced_ui.mask_drag_active();
        let ready = self.texture.is_some() && !self.exporting && !dragging_mask;
        let frame = egui::Frame::NONE
            .fill(panel())
            .inner_margin(egui::Margin::symmetric(10, 4));
        egui::TopBottomPanel::top("raw_heading")
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(26.);
                    let width = ui.available_width();
                    ui.allocate_ui_with_layout(
                        vec2(150., 25.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            for redo in [false, true] {
                                let (label, key, enabled) = if redo {
                                    ("Redo", "Ctrl+Shift+Z", !self.state.redo.is_empty())
                                } else {
                                    ("Undo", "Ctrl+Z", !self.state.undo.is_empty())
                                };
                                if ui
                                    .add_enabled(
                                        ready && enabled,
                                        egui::Button::new(label).frame(false),
                                    )
                                    .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), key))
                                    .clicked()
                                {
                                    self.state.step(&mut self.recipe, redo);
                                    self.before = false;
                                }
                            }
                        },
                    );
                    ui.add_space((150. - (width - ui.available_width())).max(0.));
                    ui.add_sized(
                        [(width - 315.).max(30.), 25.],
                        egui::Label::new(
                            Text::new(format!("{}   ({} of {})", name(&self.file), i + 1, n))
                                .strong(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(self.file.display().to_string());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("⛶").on_hover_text("Toggle full screen").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                            ));
                        }
                        ui.menu_button("⚙", |ui| {
                            ui.strong("Develop");
                            ui.checkbox(&mut self.roll.hidden, "Hide filmstrip");
                            ui.checkbox(&mut self.roll.filenames, "Show filenames");
                            ui.checkbox(&mut self.show_grid, "Show grid");
                            inline_guide_choices(ui);
                            ui.checkbox(&mut self.alt_preview, "Alt previews");
                            ui.add_enabled(
                                self.gpu_available && ready,
                                egui::Checkbox::new(&mut self.gpu, "GPU preview"),
                            );
                            ui.separator();
                            ui.small("Session settings");
                        })
                        .response
                        .on_hover_text("Editor settings");
                        self.roll.export |= ui
                            .add_enabled(ready, egui::Button::new("Export…").frame(false))
                            .on_hover_text(crate::hotkeys::tool_hint(
                                ui.ctx(),
                                "Save Image   Ctrl+S",
                            ))
                            .clicked();
                    });
                });
            });
        egui::TopBottomPanel::bottom("raw_actions")
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    let status = if dragging_mask {
                        "Release to finish mask drag. Esc to cancel."
                    } else if short
                        && (self.status.starts_with("GPU") || self.status.starts_with("CPU"))
                    {
                        ""
                    } else {
                        self.status.as_str()
                    };
                    let status_width = if width >= 820. { (width * 0.20).min(200.) } else { 0. };
                    if status_width > 0. {
                        ui.add_sized(
                            [status_width, 28.],
                            egui::Label::new(Text::new(status).small().color(muted())).truncate(),
                        ).on_hover_text(status);
                    }
                    let center_width = (ui.available_width() - 190.).max(0.);
                    if center_width > 0. {
                        let workflow = self.defaults.develop_summary(self.source, &self.recipe);
                        ui.allocate_ui_with_layout(
                            vec2(center_width, 28.),
                            Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                self.roll.export |= ui
                                    .add_enabled(ready, egui::Label::new(Text::new(&workflow).small().underline())
                                        .truncate().sense(Sense::click()))
                                    .on_hover_text(if status_width == 0. && !status.is_empty() {
                                        format!("{workflow}\n{status}\nOpen Save Options with export defaults")
                                    } else {
                                        format!("{workflow}\nOpen Save Options with export defaults")
                                    })
                                    .clicked();
                            },
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let caption = if self.sync_count > 0 && self.sync.active() {
                            format!("Done +{}", self.sync.approved())
                        } else {
                            "Done".to_owned()
                        };
                        let button = |s: String, strong: bool| {
                            egui::Button::new(Text::new(s).color(if strong { bg() } else { fg() }))
                                .corner_radius(16.)
                                .min_size(vec2(84., 28.))
                                .fill(if strong { fg() } else { C::TRANSPARENT })
                                .stroke((1., muted()))
                        };
                        self.roll.done |= ui
                            .add_enabled(ready, button(caption, true))
                            .on_hover_text(crate::hotkeys::tool_hint(
                                ui.ctx(),
                                "Save all drafts and close   Enter",
                            ))
                            .clicked();
                        if ui
                            .add_enabled(!self.exporting, button("Cancel".into(), false))
                            .on_hover_text("Leave Develop   Esc")
                            .clicked()
                        {
                            if self.named.branch.is_some() && !self.named.separate {
                                self.roll.close = true;
                            } else {
                                self.request_leave();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                });
            });
    }

    pub(super) fn chrome(&mut self, ctx: &egui::Context) {
        let ready = self.texture.is_some() && !self.exporting && !self.output.visible();
        if self.state.layout.current.rail {
            egui::SidePanel::right("raw-tools")
                .resizable(false)
                .exact_width(
                    if ctx.available_rect().height() < 490.
                        || ctx.style().spacing.interact_size.y >= 30.
                    {
                        64.
                    } else {
                        40.
                    },
                )
                .frame(egui::Frame::NONE.fill(panel()).inner_margin(4.))
                .show(ctx, |ui| {
                    super::reserve_scrollbar(ui);
                    let h = ((ui.available_height() - 44.) / 12.).clamp(23., 34.);
                    ui.spacing_mut().item_spacing.y = 2.;
                    egui::ScrollArea::vertical()
                        .id_salt("toolstrip")
                        .show(ui, |ui| {
                            let tab = self.state.tab;
                            let group = self.state.advanced_ui.section();
                            let tools = [
                                (9, "Edit", tab == 0 || (tab == 3 && !matches!(group, 4..=6))),
                                (2, "Crop   C", false),
                                (1, "Straighten   A", self.state.ruler.active),
                                (
                                    11,
                                    "Corrections · Patch, Heal and Clone   Q",
                                    tab == 3 && matches!(group, 5 | 6),
                                ),
                                (10, "Masking   Shift+W", tab == 3 && group == 4),
                                (12, "Snapshots and history", tab == 1),
                                (14, "Presets", self.roll.presets_open),
                                (
                                    13,
                                    "Sync · Ctrl-click other filmstrip photos first",
                                    tab == 2,
                                ),
                                (3, "Loupe   L", self.state.loupe),
                                (0, "White balance   W", self.state.picker),
                                (5, "Grid   G · Right-click for guides", self.show_grid),
                                (4, "Compare · Divider or linked pair", false),
                            ];
                            for index in self.state.layout.visible_tools() {
                                let (id, label, active) = tools[index];
                                if matches!(id, 12 | 3) {
                                    ui.separator();
                                }
                                if icon(
                                    ui,
                                    id,
                                    label,
                                    active,
                                    ready && (id != 13 || self.sync_count > 0),
                                    h,
                                ) {
                                    self.roll.command = Some(id);
                                }
                            }
                        });
                });
        }
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("guide-enable")))
            .unwrap_or_default()
        {
            self.show_grid = true;
        }
        if let Some(action) = self.roll.command.take()
            && ready
        {
            if action >= 9 && action != 14 {
                self.state.search.clear();
                self.state.changed_only = false;
                self.state.jump = true;
                self.state.ruler.clear();
                self.state.picker = false;
                self.state.loupe = false;
                self.state.sampler = false;
                self.state.advanced_ui.stop();
            }
            match action {
                0 => self.toggle_picker(),
                1 => {
                    self.before = false;
                    self.state.toggle_ruler();
                }
                2 | 4 => {
                    self.state.framing = Some(crate::crop::Workspace::new(
                        if action == 2 {
                            crate::crop::Mode::Crop
                        } else {
                            crate::crop::Mode::Split
                        },
                        self.recipe.clone(),
                    ))
                }
                3 => self.toggle_loupe(),
                5 => self.show_grid = !self.show_grid,
                6 => self.toggle_clipping(),
                7 => self.before = !self.before,
                9..=11 => {
                    self.before = false;
                    self.state.activate_tool(action);
                }
                12 => self.state.tab = 1,
                13 => self.state.tab = 2,
                14 => self.roll.presets_open = !self.roll.presets_open,
                _ => {}
            }
        }
        if self.roll.presets_open {
            let mut open = true;
            egui::Window::new("Presets")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .default_pos(egui::pos2(30., 65.))
                .show(ctx, |ui| {
                    ui.add_enabled_ui(ready, |ui| self.preset_controls(ui));
                });
            self.roll.presets_open = open;
        }
    }
}
