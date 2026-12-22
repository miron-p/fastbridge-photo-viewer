//! A projection of the executable export recipe. Only independent output
//! branches can move. A resize must never run after encoding, for example.
use super::*;
use egui::{Color32, Rect, Ui, pos2, vec2};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) enum Edits {
    #[default]
    Saved,
    Active,
    Selective,
    Global,
    Neutral,
}
impl Edits {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Saved => "Each photo’s saved edits",
            Self::Active => "All active edits including local tools",
            Self::Global => "Active global edits only",
            Self::Selective => "Sync selected settings",
            Self::Neutral => "Default development",
        }
    }
    pub(super) fn ui(&mut self, ui: &mut Ui, fields: &mut develop::batch::GlobalFields) {
        for choice in [
            Self::Saved,
            Self::Selective,
            Self::Global,
            Self::Active,
            Self::Neutral,
        ] {
            ui.radio_value(self, choice, choice.title());
        }
        ui.small(match self {
            Self::Saved => "The active edit is captured now. Named copies are captured during review. Other working edits load at render time.",
            Self::Selective => "Copy the checked groups from the active photo into output copies. Keep each target’s other settings, crop, masks and repairs.",
            Self::Global => "Use active global settings on every output. Omit crop, geometry, masks and repairs. Target edits are ignored.",
            Self::Active => "Use the active settings even if the source is filtered out. Review local placement on each other photo before running.",
            Self::Neutral => "Starts from the default RAW or image rendering, ignoring saved edits.",
        });
        if *self == Self::Selective {
            fields.ui(ui);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::output) struct Adjust {
    hundredths_ev: i16,
    contrast: i16,
    highlights: i16,
    shadows: i16,
    vibrance: i16,
    saturation: i16,
}
impl Adjust {
    pub(super) fn valid(self) -> bool {
        (-500..=500).contains(&self.hundredths_ev)
            && [
                self.contrast,
                self.highlights,
                self.shadows,
                self.vibrance,
                self.saturation,
            ]
            .into_iter()
            .all(|v| (-100..=100).contains(&v))
    }
    pub(in crate::output) fn apply(self, mut r: Recipe) -> Recipe {
        if self.hundredths_ev != 0 {
            r.exposure = (r.exposure + f32::from(self.hundredths_ev) / 100.).clamp(-5., 5.);
        }
        for (value, delta) in [
            (&mut r.contrast, self.contrast),
            (&mut r.highlights, self.highlights),
            (&mut r.shadows, self.shadows),
            (&mut r.vibrance, self.vibrance),
            (&mut r.saturation, self.saturation),
        ] {
            if delta != 0 {
                *value = (*value + f32::from(delta)).clamp(-100., 100.);
            }
        }
        r
    }
    pub(super) fn summary(self) -> String {
        let mut values = Vec::new();
        if self.hundredths_ev != 0 {
            values.push(format!("{:+.2} EV", f32::from(self.hundredths_ev) / 100.));
        }
        for (name, value) in [
            ("Contrast", self.contrast),
            ("Highlights", self.highlights),
            ("Shadows", self.shadows),
            ("Vibrance", self.vibrance),
            ("Saturation", self.saturation),
        ] {
            if value != 0 {
                values.push(format!("{name} {value:+}"));
            }
        }
        if values.is_empty() {
            "No offsets".into()
        } else {
            values.join(" · ")
        }
    }
    pub(super) fn ui(&mut self, ui: &mut Ui) {
        ui.small("Add to the Develop settings on exported copies only. Values stop at the slider limits.");
        let mut ev = f32::from(self.hundredths_ev) / 100.;
        if ui
            .add(
                egui::Slider::new(&mut ev, -5.0..=5.)
                    .fixed_decimals(2)
                    .text("Exposure"),
            )
            .changed()
        {
            self.hundredths_ev = (ev * 100.).round() as i16;
        }
        for (title, value) in [
            ("Contrast", &mut self.contrast),
            ("Highlights", &mut self.highlights),
            ("Shadows", &mut self.shadows),
            ("Vibrance", &mut self.vibrance),
            ("Saturation", &mut self.saturation),
        ] {
            ui.add(egui::Slider::new(value, -100..=100).text(title));
        }
        if ui.button("Reset adjustments").clicked() {
            *self = Self::default();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub(super) enum Node {
    Source,
    #[default]
    Branch,
    Filter,
    Develop,
    Adjust,
    Resize,
    Watermark,
    Name,
    Metadata,
    Sheet,
    Output,
}
impl Node {
    fn path(b: &Branch) -> &'static [Self] {
        use Node::*;
        if b.site.is_some() {
            &[Branch, Filter, Develop, Output]
        } else if b.pdf.is_some() {
            &[Branch, Filter, Develop, Adjust, Sheet, Output]
        } else {
            &[
                Branch, Filter, Develop, Adjust, Resize, Watermark, Name, Metadata, Output,
            ]
        }
    }
    fn title(self, b: &Branch) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Branch => "Branch",
            Self::Filter => "Conditions",
            Self::Develop => "Develop",
            Self::Adjust => "Adjustments",
            Self::Resize => "Resize & sharpen",
            Self::Watermark => "Watermark",
            Self::Name => "File naming",
            Self::Metadata => "Metadata",
            Self::Sheet => "Contact sheet",
            Self::Output if b.site.is_some() => "Review in Deliver",
            Self::Output => "Output",
        }
    }
    fn detail(self, b: &Branch, file: &Path) -> String {
        let o = &b.output;
        match self {
            Self::Source => name(file),
            Self::Branch => b.title.clone(),
            Self::Filter => {
                let mut rules = Vec::new();
                if b.stars > 0 {
                    rules.push(format!("{}+ stars", b.stars));
                }
                for field in [&b.label, &b.camera, &b.extension] {
                    if !field.trim().is_empty() {
                        rules.push(field.clone());
                    }
                }
                if rules.is_empty() {
                    "All photos".into()
                } else {
                    rules.join(" · ")
                }
            }
            Self::Develop => b.edits.title().into(),
            Self::Adjust => b.adjust.summary(),
            Self::Resize => {
                let size = if o.resize {
                    format!("{} px", o.long_edge())
                } else {
                    "Full size".into()
                };
                match o.sharpen {
                    Sharpen::Off => size,
                    Sharpen::Print => format!("{size} · Print"),
                    Sharpen::Screen => format!("{size} · Screen"),
                }
            }
            Self::Watermark => if !o.watermark.enabled {
                "Off"
            } else if o.watermark.picture {
                "Image logo"
            } else {
                "Text"
            }
            .into(),
            Self::Name => o
                .target(file, Path::new(""), "", 0)
                .map(|p| name(&p))
                .unwrap_or_else(|_| "Check filename".into()),
            Self::Metadata => match o.keep {
                Keep::None => "No EXIF",
                Keep::Copyright => "Copyright",
                Keep::Selected => "Selected fields",
            }
            .into(),
            Self::Sheet => format!("{} photos per page", o.sheet.capacity()),
            Self::Output => match (b.site, &b.pdf) {
                (Some(kind), _) => kind.title().to_owned(),
                (_, Some(stem)) => format!("PDF · {stem}"),
                _ => format!("{} · {}", o.format.title(), o.space.name()),
            },
        }
    }
}

fn tile(
    ui: &Ui,
    rect: Rect,
    key: (usize, Node),
    title: &str,
    detail: &str,
    selected: bool,
    color: Color32,
) -> egui::Response {
    let draggable = key.1 == Node::Branch;
    let response = ui.interact(
        rect,
        ui.id().with(key),
        if draggable {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::click()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{title} · {detail}"),
        )
    });
    let visuals = ui.style().interact_selectable(&response, selected);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 5., visuals.bg_fill);
    p.rect_stroke(
        rect,
        5.,
        if selected {
            egui::Stroke::new(1.6_f32, accent())
        } else {
            visuals.bg_stroke
        },
        egui::StrokeKind::Inside,
    );
    p.line_segment(
        [
            rect.left_top() + vec2(4., 6.),
            rect.left_bottom() + vec2(4., -6.),
        ],
        (3., color),
    );
    let pos = rect.left_center() + vec2(12., 0.);
    for (offset, text, size, tint) in [
        (-8., title, 13., visuals.text_color()),
        (
            8.,
            detail,
            11.,
            if selected {
                visuals.text_color()
            } else {
                muted()
            },
        ),
    ] {
        let galley = p.layout(
            text.to_owned(),
            egui::FontId::proportional(size),
            tint,
            f32::INFINITY,
        );
        p.galley(pos + vec2(0., offset - galley.size().y * 0.5), galley, tint);
    }
    response.on_hover_text(format!(
        "{title} · {detail}{}",
        if draggable {
            "\nDrag to another branch to change run order."
        } else {
            ""
        }
    ))
}

impl Studio {
    fn move_branch(&mut self, from: usize, to: usize) {
        if from != to && from < self.branches.len() && to < self.branches.len() {
            let b = self.branches.remove(from);
            self.branches.insert(to, b);
            self.selected = to;
            self.node = Node::Branch;
            self.reveal = true;
            self.invalidate();
        }
    }

    fn chart(&mut self, ui: &mut Ui, file: &Path, count: usize, compact: bool) {
        let gap = 18.;
        let height = if compact { 36. } else { 42. };
        let stride = height + if compact { 10. } else { 15. };
        let lanes = self.branches.len();
        let width =
            ((ui.available_width() - gap * (lanes - 1) as f32) / lanes as f32).clamp(162., 226.);
        let total = lanes as f32 * (width + gap) - gap;
        let depth = self
            .branches
            .iter()
            .map(|b| Node::path(b).len())
            .max()
            .unwrap_or(1);
        let size = vec2(
            total.max(ui.available_width()),
            height + 34. + depth as f32 * stride,
        );
        let (canvas, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let left = canvas.center().x - total * 0.5;
        let x = |n: usize| left + width * 0.5 + n as f32 * (width + gap);
        let source = Rect::from_center_size(
            pos2(
                canvas
                    .center()
                    .x
                    .min(canvas.left() + ui.available_width() * 0.5),
                canvas.top() + height * 0.5,
            ),
            vec2(width, height),
        );
        if tile(
            ui,
            source,
            (0, Node::Source),
            &format!(
                "Source · {count} photo{}",
                if count == 1 { "" } else { "s" }
            ),
            &name(file),
            self.node == Node::Source,
            accent(),
        )
        .clicked()
        {
            self.node = Node::Source;
        }
        let bus = source.bottom() + 10.;
        if std::mem::take(&mut self.reveal) {
            let nodes = Node::path(&self.branches[self.selected]);
            let row = nodes
                .iter()
                .position(|node| *node == self.node)
                .unwrap_or(0);
            ui.scroll_to_rect(
                Rect::from_min_size(
                    pos2(
                        x(self.selected) - width * 0.5,
                        bus + 24. + row as f32 * stride,
                    ),
                    vec2(width, height),
                ),
                None,
            );
        }
        let rail = ui.visuals().widgets.inactive.fg_stroke.color;
        let line = |a, b| {
            ui.painter().line_segment([a, b], (1.4, rail));
        };
        line(source.center_bottom(), pos2(source.center().x, bus));
        line(pos2(x(0), bus), pos2(x(lanes - 1), bus));
        let mut reorder = None;
        let mut changed = false;
        for (i, b) in self.branches.iter_mut().enumerate() {
            let center = x(i);
            if center + width * 0.5 < ui.clip_rect().left()
                || center - width * 0.5 > ui.clip_rect().right()
            {
                continue;
            }
            let port = pos2(center, bus + 12.);
            let hit = ui
                .interact(
                    Rect::from_center_size(port, vec2(36., 22.)),
                    ui.id().with(("link", i)),
                    egui::Sense::click(),
                )
                .on_hover_text(if b.disconnected {
                    "Connect branch to source"
                } else {
                    "Disconnect branch without deleting it"
                });
            if hit.clicked() {
                b.disconnected = !b.disconnected;
                self.selected = i;
                self.node = Node::Branch;
                changed = true;
            }
            if !b.disconnected {
                line(pos2(center, bus), pos2(center, bus + 24.));
            }
            let paint = ui.painter();
            paint.circle_filled(
                port,
                6.,
                if b.disconnected {
                    ui.visuals().panel_fill
                } else {
                    accent()
                },
            );
            paint.circle_stroke(port, if hit.hovered() { 8. } else { 6. }, (1.5, rail));
            for (row, &node) in Node::path(b).iter().enumerate() {
                let top = bus + 24. + row as f32 * stride;
                let rect =
                    Rect::from_min_size(pos2(center - width * 0.5, top), vec2(width, height));
                if row > 0 {
                    ui.painter().arrow(
                        pos2(center, top - stride + height),
                        vec2(0., stride - height - 1.),
                        (1.4, rail),
                    );
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let title = if node == Node::Branch {
                    format!(
                        "{} · {}",
                        i + 1,
                        if b.disconnected {
                            "Disconnected"
                        } else {
                            "Connected"
                        }
                    )
                } else {
                    node.title(b).to_string()
                };
                let color = if b.disconnected {
                    muted()
                } else {
                    match node {
                        Node::Develop | Node::Adjust => Color32::from_rgb(74, 168, 152),
                        Node::Filter => Color32::from_rgb(200, 148, 65),
                        Node::Output | Node::Sheet => Color32::from_rgb(149, 121, 201),
                        _ => accent(),
                    }
                };
                let response = tile(
                    ui,
                    rect,
                    (i, node),
                    &title,
                    &node.detail(b, file),
                    self.selected == i && self.node == node,
                    color,
                );
                if response.clicked() {
                    self.selected = i;
                    self.node = node;
                }
                if node == Node::Branch {
                    response.dnd_set_drag_payload(Drag(i));
                }
                if let Some(from) = response.dnd_release_payload::<Drag>() {
                    reorder = Some((from.0, i));
                }
            }
        }
        if changed {
            self.invalidate();
        }
        if let Some((from, to)) = reorder {
            self.move_branch(from, to);
        }
    }

    fn node_settings(&mut self, ui: &mut Ui, base: &Path, file: &Path, others: &[PathBuf]) {
        let b = &mut self.branches[self.selected];
        if self.node != Node::Source && !Node::path(b).contains(&self.node) {
            self.node = Node::Branch;
        }
        if self.node == Node::Source {
            ui.strong("Source photos");
            ui.small("Change the selection in Browse. Outputs never modify these files or their sidecars.");
            ui.label(format!("Active photo · {}", name(file)));
            egui::ScrollArea::vertical()
                .id_salt("workflow-sources")
                .max_height(280.)
                .show_rows(ui, 20., others.len(), |ui, range| {
                    for p in &others[range] {
                        ui.add(egui::Label::new(name(p)).truncate())
                            .on_hover_text(p.display().to_string());
                    }
                });
            return;
        }
        let before = b.clone();
        ui.strong(format!(
            "{}   ·   {}",
            self.selected + 1,
            self.node.title(b)
        ));
        ui.add(egui::Label::new(&b.title).truncate());
        if b.disconnected {
            ui.weak("Disconnected · this branch will be skipped.");
        }
        ui.separator();
        match self.node {
            Node::Source => unreachable!(),
            Node::Branch => Self::destination(ui, b, base),
            Node::Filter => Self::filters(ui, b),
            Node::Develop if b.site.is_some() => {
                ui.strong(Edits::Saved.title());
                ui.small("Save edits in Develop first. Review each matched photo and named version in Deliver before publishing locally.");
            }
            Node::Develop => b.edits.ui(ui, &mut b.sync_fields),
            Node::Adjust => b.adjust.ui(ui),
            Node::Resize => {
                b.output.resize_controls(ui);
                b.output.sharpening(ui);
            }
            Node::Watermark => b.output.watermark.ui(ui),
            Node::Name => {
                b.output.sequence_controls(ui);
                ui.label("Example for active photo");
                match b.output.target(file, Path::new(""), "", 0) {
                    Ok(p) => {
                        ui.label(name(&p));
                    }
                    Err(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                }
            }
            Node::Metadata => {
                b.output.metadata_controls(ui);
                Self::credits(ui, b);
            }
            Node::Sheet => Self::pdf_settings(ui, b, base, file),
            Node::Output if b.site.is_some() => Self::site_settings(ui, b, base),
            Node::Output => {
                if b.pdf.is_none() {
                    b.output.format_controls(ui);
                    b.output.profile_controls(ui);
                } else {
                    ui.small("PDF · use Contact sheet for page layout, captions and filename.");
                }
                Self::destination(ui, b, base);
            }
        }
        if before != *b {
            self.invalidate();
        }
    }

    // The encoder has one slot per task. Editing the same task again updates
    // its actual settings instead of adding inert duplicates to the graph.
    fn task_menu(&mut self, ui: &mut Ui) {
        let b = &mut self.branches[self.selected];
        let mut focus = None;
        ui.menu_button("+ Add / change task", |ui| {
            ui.small(format!("{} · {}", self.selected + 1, b.title));
            ui.menu_button("Minimum rating", |ui| {
                for stars in 0..=5 {
                    if ui
                        .selectable_label(b.stars == stars, format!("{stars}+ stars"))
                        .clicked()
                    {
                        b.stars = stars;
                        focus = Some(Node::Filter);
                    }
                }
            });
            if b.site.is_some() {
                if ui.button("All conditions…").clicked() {
                    focus = Some(Node::Filter);
                }
                if ui.button("Site settings…").clicked() {
                    focus = Some(Node::Output);
                }
                if focus.is_some() {
                    ui.close_menu();
                }
                return;
            }
            ui.menu_button("Develop", |ui| {
                for value in [
                    Edits::Saved,
                    Edits::Selective,
                    Edits::Global,
                    Edits::Neutral,
                    Edits::Active,
                ] {
                    if ui
                        .selectable_value(&mut b.edits, value, value.title())
                        .clicked()
                    {
                        focus = Some(Node::Develop);
                    }
                }
            });
            ui.menu_button("Exposure offset", |ui| {
                for ev in [-100, -50, 0, 50, 100] {
                    if ui
                        .selectable_value(
                            &mut b.adjust.hundredths_ev,
                            ev,
                            format!("{:+.2} EV", f32::from(ev) / 100.),
                        )
                        .clicked()
                    {
                        focus = Some(Node::Adjust);
                    }
                }
            });
            if b.pdf.is_none() {
                ui.menu_button("Batch rename", |ui| {
                    for (n, title) in [
                        (Numbering::Document, "File stem"),
                        (Numbering::Append, "File stem + serial"),
                        (Numbering::Serial, "Serial only"),
                    ] {
                        if ui
                            .selectable_value(&mut b.output.numbering, n, title)
                            .clicked()
                        {
                            focus = Some(Node::Name);
                        }
                    }
                });
                ui.menu_button("Change format", |ui| {
                    for format in [Format::Jpeg, Format::Tiff, Format::Png, Format::Webp] {
                        if ui
                            .selectable_value(&mut b.output.format, format, format.title())
                            .clicked()
                        {
                            focus = Some(Node::Output);
                        }
                    }
                });
                ui.menu_button("Resize", |ui| {
                    for edge in [0, 1080, 1920, 2048, 3840] {
                        let label = if edge == 0 {
                            "Full size".into()
                        } else {
                            format!("{edge} px long edge")
                        };
                        if ui
                            .selectable_label(
                                if b.output.resize {
                                    b.output.edge == edge
                                } else {
                                    edge == 0
                                },
                                label,
                            )
                            .clicked()
                        {
                            b.output.resize = edge > 0;
                            if edge > 0 {
                                b.output.edge = edge;
                            }
                            focus = Some(Node::Resize);
                        }
                    }
                });
                ui.menu_button("Apply metadata", |ui| {
                    for (keep, label) in [
                        (Keep::None, "Strip EXIF"),
                        (Keep::Copyright, "Copyright"),
                        (Keep::Selected, "Custom fields"),
                    ] {
                        if ui
                            .selectable_value(&mut b.output.keep, keep, label)
                            .clicked()
                        {
                            focus = Some(Node::Metadata);
                        }
                    }
                });
                if ui.button("Set watermark…").clicked() {
                    focus = Some(Node::Watermark);
                }
            } else if ui.button("Set page layout and captions…").clicked() {
                focus = Some(Node::Sheet);
            }
            if focus.is_some() {
                ui.close_menu();
            }
        });
        if let Some(node) = focus {
            self.node = node;
            self.reveal = true;
            self.invalidate();
        }
    }

    fn recipe_list(&mut self, ui: &mut Ui) {
        ui.strong("Saved workflows");
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt("workflow-recipe-list")
            .show(ui, |ui| {
                if self.library.is_empty() {
                    ui.small("Name your workflow and choose Save recipe to reuse it here.");
                }
                for (name, branches) in &self.library {
                    if ui
                        .add(
                            egui::Button::new(name.as_str())
                                .selected(name == &self.title)
                                .truncate(),
                        )
                        .on_hover_text(format!(
                            "{name} · {} branches · replaces current draft",
                            branches.len()
                        ))
                        .clicked()
                    {
                        open = Some((name.clone(), branches.clone()));
                    }
                }
            });
        if let Some((name, branches)) = open {
            self.replace(name, branches);
        }
    }

    pub(super) fn flowchart(
        &mut self,
        ui: &mut Ui,
        base: &Path,
        file: &Path,
        others: &[PathBuf],
        defaults: &Defaults,
        view: &views::View,
    ) {
        let old = self.branches.len();
        self.branch_actions(ui, defaults);
        if old != self.branches.len() {
            self.node = if self.branches[self.selected].site.is_some() {
                Node::Output
            } else {
                Node::Branch
            };
            self.reveal = true;
        }
        ui.horizontal_wrapped(|ui| {
            self.task_menu(ui);
            let i = self.selected;
            if ui
                .add_enabled(i > 0, egui::Button::new("Move earlier"))
                .clicked()
            {
                self.move_branch(i, i - 1);
            }
            if ui
                .add_enabled(i + 1 < self.branches.len(), egui::Button::new("Move later"))
                .clicked()
            {
                self.move_branch(i, i + 1);
            }
            if ui
                .button(if self.branches[i].disconnected {
                    "Connect"
                } else {
                    "Disconnect"
                })
                .clicked()
            {
                self.branches[i].disconnected ^= true;
                self.node = Node::Branch;
                self.invalidate();
            }
            ui.small("Select a step to edit it. Drag a branch to change output order.");
        });
        let side = view.library() && ui.available_width() >= 930.;
        let width = ui.available_width()
            - ui.spacing().item_spacing.x
            - if side {
                158. + ui.spacing().item_spacing.x
            } else {
                0.
            };
        let compact = view.compact() || ui.available_height() < 600.;
        if width >= 580. {
            let inspector = (width * view.inspector_width()).clamp(310., width - 210.);
            ui.horizontal_top(|ui| {
                if side {
                    ui.vertical(|ui| {
                        ui.set_width(158.);
                        self.recipe_list(ui);
                    });
                }
                for settings in [view.inspector_first(), !view.inspector_first()] {
                    ui.vertical(|ui| {
                        if settings {
                            ui.set_width(inspector);
                            egui::ScrollArea::vertical()
                                .id_salt(("node", self.selected, self.node))
                                .show(ui, |ui| self.node_settings(ui, base, file, others));
                        } else {
                            ui.set_width(width - inspector);
                            egui::ScrollArea::both()
                                .id_salt("workflow-graph")
                                .auto_shrink([false, false])
                                .show(ui, |ui| self.chart(ui, file, others.len() + 1, compact));
                        }
                    });
                }
            });
        } else {
            egui::ScrollArea::both()
                .id_salt("workflow-graph")
                .max_height((ui.available_height() * 0.5).max(64.))
                .show(ui, |ui| self.chart(ui, file, others.len() + 1, true));
            egui::ScrollArea::vertical()
                .id_salt(("node", self.selected, self.node))
                .show(ui, |ui| self.node_settings(ui, base, file, others));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_sites_show_only_reviewable_steps() {
        let photo = Path::new("source.nef");
        for kind in [SiteKind::Proof, SiteKind::Gallery] {
            let branch = Branch {
                site: Some(kind),
                stars: 4,
                ..Default::default()
            };
            assert_eq!(
                Node::path(&branch),
                &[Node::Branch, Node::Filter, Node::Develop, Node::Output]
            );
            assert_eq!(Node::Filter.detail(&branch, photo), "4+ stars");
            assert_eq!(Node::Develop.detail(&branch, photo), Edits::Saved.title());
            assert_eq!(Node::Output.detail(&branch, photo), kind.title());
            assert_eq!(Node::Output.title(&branch), "Review in Deliver");
        }
        assert!(Node::path(&Branch::proof()).contains(&Node::Sheet));
        assert!(Node::path(&Branch::default()).contains(&Node::Metadata));
    }

    #[test]
    fn selective_sync_preserves_target_mask_crop_and_virtual_copy_through_export() {
        let dir = std::env::temp_dir().join(format!("fastbridge-selective-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let paths = [dir.join("landscape.png"), dir.join("portrait.png")];
        let mut originals = Vec::new();
        for (path, (w, h)) in paths.iter().zip([(192, 96), (96, 192)]) {
            image::RgbImage::from_pixel(w, h, image::Rgb([80, 100, 120]))
                .save(path)
                .unwrap();
            originals.push(fs::read(path).unwrap());
        }
        let source = Recipe {
            exposure: 0.75,
            temperature: 24.,
            turns: 1,
            sharpening: 60.,
            ..Default::default()
        };
        let target = Recipe {
            exposure: -0.5,
            temperature: -10.,
            sharpening: 12.,
            crop: [0.125; 4],
            advanced: serde_json::from_value(serde_json::json!({
                "masks":[{"kind":"Luminance","center":45,"exposure":40},{}]
            }))
            .unwrap(),
            ..Default::default()
        };
        let mut branch = Branch {
            title: "Light sync".into(),
            edits: Edits::Selective,
            adjust: Adjust {
                hundredths_ev: 25,
                ..Default::default()
            },
            ..Default::default()
        };
        branch.sync_fields = serde_json::from_value(serde_json::json!([
            true, false, false, false, false, false, false, false, false, false
        ]))
        .unwrap();
        let branch: Branch =
            serde_json::from_str(&serde_json::to_string(&branch).unwrap()).unwrap();
        let inputs = paths
            .iter()
            .enumerate()
            .map(|(i, path)| Input {
                path: path.clone(),
                stars: 3,
                label: String::new(),
                version: (i == 1).then(|| "Print".into()),
            })
            .collect();
        let plan = inspect_with(
            inputs,
            vec![branch],
            dir.clone(),
            paths[0].clone(),
            source.clone(),
            &Default::default(),
            |_, path, version| {
                assert_eq!(path, paths[1]);
                assert_eq!(version, "Print");
                Ok(target.clone())
            },
        )
        .unwrap();
        assert!(plan.conflicts.is_empty() && plan.placement.ready());
        let batch = &plan.batches[0];
        assert_eq!(batch.recipe_for(0).unwrap().turns, 1);
        assert_eq!(
            batch.recipe_for(1).unwrap(),
            Recipe {
                exposure: 1.,
                ..target.clone()
            }
        );
        let out = batch.one(1, &Default::default()).unwrap();
        let (w, h) = image::image_dimensions(out).unwrap();
        assert_eq!((w, h), (72, 144));
        for (path, bytes) in paths.iter().zip(originals) {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn workflow_offsets_are_relative_bounded_and_portable() {
        let edit = Recipe {
            exposure: 4.8,
            contrast: -90.,
            highlights: 40.,
            ..Default::default()
        };
        assert_eq!(Adjust::default().apply(edit.clone()), edit);
        let mut branch = Branch {
            edits: Edits::Neutral,
            adjust: Adjust {
                hundredths_ev: 50,
                contrast: -40,
                highlights: 33,
                ..Default::default()
            },
            ..Default::default()
        };
        let encoded = serde_json::to_string(&branch).unwrap();
        assert_eq!(serde_json::from_str::<Branch>(&encoded).unwrap(), branch);
        let adjusted = branch.adjust.apply(edit);
        assert_eq!(
            (adjusted.exposure, adjusted.contrast, adjusted.highlights),
            (5., -100., 73.)
        );
        branch.adjust.saturation = 101;
        assert!(portable(&mut [branch]).is_err());
        let previous = serde_json::from_str::<Branch>(r#"{"title":"Web"}"#).unwrap();
        assert!(!previous.disconnected);
        assert_eq!(previous.edits, Edits::Saved);
        assert_eq!(previous.adjust, Adjust::default());
    }

    #[test]
    fn named_copies_are_pinned_for_matching_outputs_and_retries() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-version-flow-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let paths = ["first.png", "second.png"].map(|p| dir.join(p));
        for path in &paths {
            image::RgbImage::from_pixel(32, 32, image::Rgb([65, 80, 100]))
                .save(path)
                .unwrap();
        }
        let inputs = || {
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| Input {
                    path: p.clone(),
                    version: Some(format!("V{i}")),
                    stars: i as u8,
                    label: String::new(),
                })
                .collect::<Vec<_>>()
        };
        let mut active = Branch::proof();
        active.pdf = Some("Reference".to_owned());
        active.edits = Edits::Active;
        active.stars = 1;
        let mut saved = Branch::proof();
        saved.stars = 1;
        let mut calls = 0;
        let mut plan = inspect_with(
            inputs(),
            vec![Branch::default(), saved, active],
            dir.clone(),
            paths[0].clone(),
            Recipe {
                exposure: 1.,
                ..Default::default()
            },
            &Default::default(),
            |_, p, v| {
                calls += 1;
                assert_eq!(p, paths[1].as_path());
                assert_eq!(v, "V1");
                Ok(Recipe {
                    exposure: -1.,
                    ..Default::default()
                })
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert!(plan.rows.iter().any(|r| r.contains("[V1]")));
        assert!(plan.rows.iter().any(|r| r.contains("[active copy: V0]")));
        assert_eq!(plan.conflicts.len(), 0);
        let images = Arc::new(plan.batches.pop_front().unwrap());
        let sheet = plan.batches.pop_front().unwrap();
        let reference = plan.batches.pop_front().unwrap();
        assert_eq!(images.recipe_for(0).unwrap().exposure, 1.);
        assert_eq!(images.recipe_for(1).unwrap().exposure, -1.);
        assert_eq!(sheet.recipe_for(0).unwrap().exposure, -1.);
        assert_eq!(reference.recipe_for(0).unwrap().exposure, 1.);
        assert!(Arc::ptr_eq(
            &images.copies.as_ref().unwrap()[&1],
            &sheet.copies.as_ref().unwrap()[&0]
        ));
        assert!(sheet.one(0, &Default::default()).unwrap().is_file());
        let original = fs::read(&paths[1]).unwrap();
        let missing = dir.join("moved.png");
        fs::rename(&paths[1], &missing).unwrap();
        assert!(images.one(1, &Default::default()).is_err());
        fs::rename(&missing, &paths[1]).unwrap();
        let retry = images.clone();
        assert_eq!(retry.recipe_for(1).unwrap().exposure, -1.);
        assert!(retry.one(1, &Default::default()).unwrap().is_file());
        assert_eq!(fs::read(&paths[1]).unwrap(), original);
        let fail = inspect_with(
            inputs(),
            vec![Branch::default()],
            dir.clone(),
            paths[0].clone(),
            Recipe::default(),
            &Default::default(),
            |_, _, _| Err("missing version".into()),
        );
        assert!(fail.err().unwrap().contains("[V1]"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flow_order_disconnections_and_edits_reach_images_and_pdf() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-flow-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let paths = ["first.png", "second.png"].map(|p| dir.join(p));
        for path in &paths {
            image::RgbImage::from_pixel(32, 32, image::Rgb([65, 80, 100]))
                .save(path)
                .unwrap();
        }
        let original = fs::read(&paths[0]).unwrap();
        let image = Branch {
            edits: Edits::Neutral,
            adjust: Adjust {
                hundredths_ev: -50,
                ..Default::default()
            },
            ..Default::default()
        };
        let pdf = Branch {
            edits: Edits::Active,
            adjust: Adjust {
                hundredths_ev: 50,
                ..Default::default()
            },
            ..Branch::proof()
        };
        let mut studio = Studio::default();
        studio.replace(
            "Test".into(),
            vec![
                image,
                Branch {
                    disconnected: true,
                    folder: Some(dir.join("missing")),
                    ..Default::default()
                },
                pdf,
            ],
        );
        studio.move_branch(2, 0);
        let inputs = paths
            .iter()
            .map(|p| Input {
                version: None,
                path: p.clone(),
                stars: 3,
                label: String::new(),
            })
            .collect();
        let plan = inspect(
            inputs,
            studio.branches,
            dir.clone(),
            paths[0].clone(),
            Recipe {
                exposure: 1.,
                ..Default::default()
            },
            &Default::default(),
        )
        .unwrap();
        assert_eq!((plan.conflicts.len(), plan.batches.len()), (0, 2));
        assert!(plan.rows.iter().any(|r| r.contains("Disconnected")));
        let sheet = &plan.batches[0];
        let images = &plan.batches[1];
        assert_eq!(sheet.task_count(), 1);
        assert_eq!(images.task_count(), 2);
        for i in 0..2 {
            assert_eq!(sheet.recipe_for(i).unwrap().exposure, 1.5);
            assert_eq!(images.recipe_for(i).unwrap().exposure, -0.5);
            assert!(images.one(i, &Default::default()).unwrap().is_file());
        }
        let mut called = vec![];
        sheet
            .render_one(0, &Default::default(), &sheet.recipe_for(0), |i| {
                called.push(i);
                Ok(())
            })
            .unwrap();
        assert_eq!(called, [0, 1]);
        assert!(dir.join("Proof.pdf").is_file());
        for p in paths {
            assert_eq!(fs::read(p).unwrap(), original);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flowchart_draws_on_laptop_and_desktop_without_starting_a_job() {
        let mut studio = Studio::default();
        studio.replace("Flow".into(), vec![Branch::default(), Branch::proof()]);
        let ctx = egui::Context::default();
        let mut dialog = Dialog::default();
        views::apply(&mut dialog, views::FLOW, "");
        for width in [520., 1120.] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 540.))),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    studio.flowchart(
                        ui,
                        Path::new("."),
                        Path::new("source.nef"),
                        &[],
                        &Defaults::default(),
                        &dialog.view,
                    );
                });
            });
            assert!(!out.shapes.is_empty());
            assert!(studio.pending.is_none() && studio.plan.is_none());
            assert!(dialog.running.is_none());
        }
    }
}
