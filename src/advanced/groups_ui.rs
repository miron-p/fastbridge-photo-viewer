//! A root and its following operators form a single adjustment. Reordering
//! or duplicating the root must never strand its subtract/intersect strokes.
use super::{Advanced, C, Controls, Kind, MAX_LAYERS, Mask, Ui, egui, vec2};
use std::ops::Range;

type Row = (u64, Mask);
const OPS: [&str; 4] = ["Mask", "Add", "Subtract", "Intersect"];

fn group(rows: &[Row], index: usize) -> Range<usize> {
    let first = rows[..=index]
        .iter()
        .rposition(|(_, m)| m.operation == 0)
        .unwrap_or(0);
    let end = (index + 1..rows.len())
        .find(|&i| rows[i].1.operation == 0)
        .unwrap_or(rows.len());
    first..end
}

// Hide spare legacy slots. Keep a blank root if an existing component
// depends on it. Selecting a mask alone must not rewrite a legacy recipe.
fn visible(rows: &[Row]) -> Vec<usize> {
    let mut list: Vec<_> = (0..rows.len())
        .filter(|&i| {
            rows[i].0 > 6
                || rows[i].1 != Mask::default()
                || rows.get(i + 1).is_some_and(|(_, next)| next.operation != 0)
        })
        .collect();
    if list.is_empty() {
        list.push(0)
    }
    list
}

fn locate(rows: &[Row], selected: u64, fallback: usize) -> usize {
    rows.iter()
        .position(|(id, _)| *id == selected)
        .unwrap_or(fallback.min(rows.len() - 1))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Replace,
    New,
    Add,
    Subtract,
    Intersect,
    Up,
    Down,
    Duplicate,
    Delete,
}

fn allowed(rows: &[Row], i: usize, action: Action) -> bool {
    let g = group(rows, i);
    let root = i == g.start;
    match action {
        Action::Replace => rows[i].1.kind != Kind::Off,
        Action::New => rows.len() < MAX_LAYERS,
        Action::Add | Action::Subtract | Action::Intersect => {
            rows.len() < MAX_LAYERS && rows[g.start].1.kind != Kind::Off
        }
        Action::Up => {
            if root {
                g.start > 0
            } else {
                i > g.start + 1
            }
        }
        Action::Down => {
            if root {
                g.end < rows.len()
            } else {
                i + 1 < g.end
            }
        }
        Action::Duplicate => {
            rows.len() + if root { g.len() } else { 1 } <= MAX_LAYERS && rows[i].1.kind != Kind::Off
        }
        Action::Delete => rows.len() > 1 || rows[i].1 != Mask::default(),
    }
}

fn apply(rows: &mut Vec<Row>, i: usize, action: Action, mut fresh: impl FnMut() -> u64) -> usize {
    if !allowed(rows, i, action) {
        return i;
    }
    let g = group(rows, i);
    let root = i == g.start;
    let unit = if root { g.clone() } else { i..i + 1 };
    match action {
        Action::Replace => i,
        Action::New | Action::Add | Action::Subtract | Action::Intersect => {
            let component = matches!(action, Action::Add | Action::Subtract | Action::Intersect);
            let item = Mask {
                locked: true,
                kind: Kind::Brush,
                operation: if matches!(action, Action::Intersect) {
                    3
                } else if matches!(action, Action::Subtract) {
                    2
                } else {
                    u8::from(component)
                },
                ..Default::default()
            };
            if rows.len() == 1 && rows[0].1 == Mask::default() {
                rows[0].1 = item;
                return 0;
            }
            rows.insert(g.end, (fresh(), item));
            g.end
        }
        Action::Up => {
            let previous = if root {
                group(rows, i - 1).start
            } else {
                i - 1
            };
            rows[previous..unit.end].rotate_right(unit.len());
            previous
        }
        Action::Down => {
            let end = if root { group(rows, g.end).end } else { i + 2 };
            rows[i..end].rotate_left(unit.len());
            end - unit.len()
        }
        Action::Duplicate => {
            let end = unit.end;
            let mut copy = rows[unit].to_vec();
            for row in &mut copy {
                row.0 = fresh();
            }
            let original = mask_name(&copy[0].1);
            if !original.is_empty() {
                let mut name = original.to_string();
                while name.len() + 5 > 16 {
                    name.pop();
                }
                set_name(&mut copy[0].1, &format!("{name} copy"));
            }
            rows.splice(end..end, copy);
            end
        }
        Action::Delete => {
            rows.drain(unit);
            if rows.is_empty() {
                rows.push((fresh(), Mask::default()));
            }
            if root && i >= rows.len() {
                group(rows, rows.len() - 1).start
            } else if !root && i + 1 == g.end {
                i - 1
            } else {
                i
            }
        }
    }
}

fn mask_name(m: &Mask) -> &str {
    std::str::from_utf8(&m.name)
        .unwrap_or_default()
        .trim_end_matches('\0')
}
fn set_name(m: &mut Mask, name: &str) {
    m.name.fill(0);
    m.name[..name.len()].copy_from_slice(name.as_bytes());
}
fn kind(m: &Mask) -> &'static str {
    match m.kind {
        Kind::Linear => "Linear",
        Kind::Radial => "Radial",
        Kind::Brush => "Brush",
        Kind::Color => "Color",
        Kind::Depth => "Depth",
        Kind::Luminance => "Luminance",
        Kind::Foreground => "Foreground",
        Kind::Sky => "Sky",
        Kind::Lasso => "Magnetic lasso",
        Kind::Eye => "Eye Assist",
        Kind::Portrait => "Portrait",
        Kind::Wand => "Wand",
        Kind::Off => "Empty",
    }
}

// Use painted symbols so the picker does not depend on installed icon fonts.
fn tool_row(ui: &mut Ui, tool: Kind, label: &str, selected: bool) -> bool {
    let (rect, res) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(30.)),
        egui::Sense::click(),
    );
    res.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let p = ui.painter();
    let ink = if selected {
        crate::accent()
    } else {
        ui.visuals().text_color()
    };
    if selected || res.hovered() || res.has_focus() {
        p.rect_filled(
            rect,
            4.,
            crate::accent().gamma_multiply(if selected { 0.22 } else { 0.11 }),
        );
    }
    let at = |x, y| rect.left_center() + vec2(17. + x, y);
    let line = |x, y, u, v| {
        p.line_segment([at(x, y), at(u, v)], (1.6, ink));
    };
    let circle = |x, y, r| {
        p.circle_stroke(at(x, y), r, (1.5, ink));
    };
    let hint = match tool {
        Kind::Brush => {
            p.line_segment([at(0., 0.), at(7., -8.)], (3.5, ink));
            p.add(egui::Shape::convex_polygon(
                vec![
                    at(-2., 0.),
                    at(1., 3.),
                    at(-2., 7.),
                    at(-9., 8.),
                    at(-6., 3.),
                ],
                ink,
                egui::Stroke::NONE,
            ));
            "Paint a mask. Hold Alt or Option to erase."
        }
        Kind::Linear => {
            for i in 0..8 {
                let y = i as f32 * 2. - 7.;
                p.line_segment(
                    [at(-9., y), at(9., y)],
                    (2., ink.gamma_multiply(1. - i as f32 / 8.)),
                );
            }
            "Drag across the photo or start outside its edge."
        }
        Kind::Radial => {
            for i in (1..=8).rev() {
                p.circle_filled(at(0., 0.), i as f32, ink.gamma_multiply(0.17));
            }
            circle(0., 0., 8.);
            "Drag out an ellipse. Use the diamond to adjust feather."
        }
        Kind::Color => {
            for (x, y, c) in [
                (0., -4., [234, 95, 85]),
                (-4., 3., [92, 188, 115]),
                (4., 3., [92, 154, 239]),
            ] {
                p.circle_filled(at(x, y), 5., C::from_rgb(c[0], c[1], c[2]));
            }
            "Click for a color or drag to average a patch. Shift-click to add samples."
        }
        Kind::Luminance => {
            for i in 0..8 {
                let x = i as f32 * 2. - 7.;
                p.line_segment([at(x, -7.), at(x, 7.)], (2., C::from_gray(32 + i * 30)));
            }
            "Click for a tone or drag across a range of brightness."
        }
        Kind::Wand => {
            line(-8., 8., 3., -3.);
            line(4., -10., 4., -6.);
            line(7., -4., 10., -4.);
            line(-3., -7., 0., -5.);
            line(5., 0., 7., 3.);
            "Select similar colors from a sample."
        }
        Kind::Depth => {
            for y in [-5., 0., 5.] {
                line(-8., y, 0., y + 3.);
                line(0., y + 3., 8., y);
            }
            "Sample an embedded depth map."
        }
        _ => unreachable!(),
    };
    p.text(
        at(20., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        egui::TextStyle::Button.resolve(ui.style()),
        ink,
    );
    let key = match tool {
        Kind::Brush => "K",
        Kind::Linear => "M",
        Kind::Radial => "R",
        _ => "",
    };
    if !key.is_empty() && rect.width() >= 230. && !ui.ctx().memory(|m| m.any_popup_open()) {
        p.text(
            rect.right_center() - vec2(12., 0.),
            egui::Align2::RIGHT_CENTER,
            key,
            egui::TextStyle::Small.resolve(ui.style()),
            ui.visuals().weak_text_color(),
        );
    }
    res.on_hover_text(hint).clicked()
}

fn shape_choices(ui: &mut Ui, a: &Advanced, current: Option<Kind>) -> Option<Kind> {
    let mut choice = None;
    for (k, name) in [
        (Kind::Brush, "Brush"),
        (Kind::Linear, "Linear gradient"),
        (Kind::Radial, "Radial gradient"),
        (Kind::Color, "Color range"),
        (Kind::Luminance, "Luminance range"),
        (Kind::Wand, "Magic wand"),
        (Kind::Depth, "Depth range"),
    ] {
        if k == Kind::Depth && a.depth.empty() {
            continue;
        }
        if tool_row(ui, k, name, current == Some(k)) {
            choice = Some(k);
        }
    }
    ui.collapsing("More tools", |ui| {
        ui.horizontal_wrapped(|ui| {
            for (k, name) in [
                (Kind::Foreground, "Foreground"),
                (Kind::Sky, "Sky"),
                (Kind::Lasso, "Magnetic lasso"),
                (Kind::Eye, "Eye Assist"),
                (Kind::Portrait, "Portrait"),
            ] {
                if ui.selectable_label(current == Some(k), name).clicked() {
                    choice = Some(k);
                }
            }
        });
    });
    choice
}

impl Controls {
    pub(crate) fn mask_shortcut(
        &mut self,
        a: &mut Advanced,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) {
        let tool = match key {
            egui::Key::K => Kind::Brush,
            egui::Key::J => Kind::Color,
            egui::Key::Q => Kind::Luminance,
            egui::Key::M if !modifiers.shift => Kind::Linear,
            egui::Key::M | egui::Key::R => Kind::Radial,
            _ => return,
        };
        let rows = a.layers();
        let slots = visible(&rows);
        let shown: Vec<_> = slots.iter().map(|&i| rows[i]).collect();
        let i = locate(
            &shown,
            self.mask_id,
            slots.iter().position(|&n| n == self.mask).unwrap_or(0),
        );
        let op = if modifiers.alt {
            Action::Subtract
        } else if modifiers.shift && matches!(key, egui::Key::K | egui::Key::R) {
            Action::Add
        } else {
            self.mask_picker.unwrap_or(Action::New)
        };
        create_shape(a, self, shown, i, op, tool);
    }

    pub(crate) fn creating_mask(&self) -> bool {
        self.mask_picker.is_some()
    }

    pub(crate) fn open_mask_picker(&mut self) {
        self.mask_picker = Some(Action::New);
    }

    pub(crate) fn dismiss_mask_picker(&mut self) {
        self.mask_picker = None;
    }
}

pub(super) fn shape_header(ui: &mut Ui, s: &mut Controls, m: &Mask) {
    let hint = match m.kind {
        Kind::Brush => "Paint on the photo. Hold Alt or Option to erase.",
        Kind::Linear => {
            "Drag across the photo or its margin. Move the square to shift and the diamond to rotate."
        }
        Kind::Radial => {
            "Drag from the center to size the oval. Hold Shift for a circle. Drag the diamond to feather."
        }
        Kind::Wand => "Click a region to sample its color.",
        Kind::Depth => "Click to sample relative depth. Light values indicate higher map values.",
        _ => "Toggle editing on the photo",
    };
    if ui
        .toggle_value(&mut s.drawing, kind(m))
        .on_hover_text(hint)
        .clicked()
    {
        s.overlay_hidden = false;
    }
    if ui
        .small_button("Change…")
        .on_hover_text("Replace the shape and retain adjustments")
        .clicked()
    {
        s.mask_picker = Some(Action::Replace);
    }
}

pub(super) fn change_shape(m: &mut Mask, s: &mut Controls, tool: Kind) {
    s.stop();
    s.face_mode = 0;
    s.guide = 0;
    *m = Mask {
        locked: true,
        kind: tool,
        center: if tool == Kind::Color { 0 } else { 50 },
        hidden: m.hidden,
        name: m.name,
        operation: m.operation,
        invert: m.invert,
        exposure: m.exposure,
        saturation: m.saturation,
        local: m.local,
        light: m.light,
        radius: m.radius,
        feather: m.feather,
        range: m.range,
        flow: m.flow,
        ..Default::default()
    };
}

fn create_shape(
    a: &mut Advanced,
    s: &mut Controls,
    mut rows: Vec<Row>,
    i: usize,
    op: Action,
    tool: Kind,
) {
    if !allowed(&rows, i, op)
        || (!matches!(op, Action::New | Action::Replace) && rows[group(&rows, i).start].1.hidden)
    {
        return;
    }
    if op == Action::Replace {
        let Some(slot) = a.layer_refs().position(|(id, _)| id == rows[i].0) else {
            return;
        };
        if rows[i].1.kind != tool {
            change_shape(&mut rows[i].1, s, tool);
            *a.mask_mut(slot) = rows[i].1;
        }
        select(s, &rows[i]);
        s.mask = slot;
        return;
    }
    let next = apply(&mut rows, i, op, || a.new_id());
    if rows[next].1.kind != tool {
        change_shape(&mut rows[next].1, s, tool);
    }
    select(s, &rows[next]);
    s.mask = next;
    s.folded.remove(&rows[group(&rows, next).start].0);
    a.replace_layers(rows);
}

// The pinned + opens this list without changing the recipe. A tool choice
// inserts one complete row in one frame, including its group operation.
pub(super) fn create_panel(
    ui: &mut Ui,
    a: &mut Advanced,
    s: &mut Controls,
    file: &std::path::Path,
) {
    let rows = a.layers();
    let slots = visible(&rows);
    let fallback = slots.iter().position(|&i| i == s.mask).unwrap_or(0);
    let shown: Vec<_> = slots.iter().map(|&i| rows[i]).collect();
    let i = locate(&shown, s.mask_id, fallback);
    let replacing = s.mask_picker == Some(Action::Replace);
    if !replacing && shown.len() >= MAX_LAYERS {
        ui.label("Mask limit reached. Remove a mask or component first.");
        return;
    }
    let root = &shown[group(&shown, i).start].1;
    let components = root.kind != Kind::Off && !root.hidden;
    let mut op = s.mask_picker.unwrap_or(Action::New);
    if replacing {
        ui.strong(format!("Replace {}", kind(&shown[i].1)))
            .on_hover_text("Keeps adjustments and replaces the current shape");
    } else if components {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (action, title, hint) in [
                (Action::New, "New", "Independent mask"),
                (Action::Add, "Add", "Include another area"),
                (Action::Subtract, "Subtract", "Exclude another area"),
                (Action::Intersect, "Intersect", "Keep only the overlap"),
            ] {
                ui.selectable_value(&mut op, action, title)
                    .on_hover_text(hint);
            }
        });
        s.mask_picker = Some(op);
    } else {
        op = Action::New;
        ui.strong("Create a mask");
    }
    ui.separator();
    let mut tool = shape_choices(ui, a, replacing.then_some(shown[i].1.kind));
    if a.depth.empty()
        && file
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.eq_ignore_ascii_case("heic") || v.eq_ignore_ascii_case("heif"))
        && let Some(map) = s.depth_reader.button(ui, file)
    {
        a.depth = map;
        tool = Some(Kind::Depth);
    }
    if let Some(tool) = tool {
        create_shape(a, s, shown, i, op, tool);
        ui.ctx().request_repaint();
    }
}

fn select(s: &mut Controls, row: &Row) {
    s.stop();
    s.erase = false;
    s.overlay_hidden = false;
    s.reveal_tool = true;
    s.reveal_mask_row = true;
    s.mask_id = row.0;
    s.drawing = row.1.kind != Kind::Off && !row.1.hidden;
}

pub(super) fn brush_capacity(ui: &mut Ui, a: &Advanced, slot: usize) -> Option<bool> {
    let rows = a.layers();
    let root = &rows[group(&rows, slot).start].1;
    if root.kind == Kind::Off || root.hidden {
        ui.small("Enable the parent mask to keep painting.");
        return None;
    }
    if visible(&rows).len() >= MAX_LAYERS {
        ui.small("Mask limit reached. Undo a stroke or remove a component.");
        return None;
    }
    ui.small("Brush full. Continue in this mask with a new brush.");
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        for (subtract, label) in [(false, "Add brush"), (true, "Subtract brush")] {
            if ui.button(label).clicked() {
                next = Some(subtract);
            }
        }
    });
    next
}

pub(super) fn continue_brush(a: &mut Advanced, s: &mut Controls, subtract: bool) {
    let rows = a.layers();
    let slots = visible(&rows);
    let Some(i) = slots.iter().position(|&slot| slot == s.mask) else {
        return;
    };
    let mut shown: Vec<_> = slots.iter().map(|&slot| rows[slot]).collect();
    let action = if subtract {
        Action::Subtract
    } else {
        Action::Add
    };
    if !allowed(&shown, i, action) {
        return;
    }
    let root = shown[group(&shown, i).start].0;
    let previous = shown[i].1;
    let next = apply(&mut shown, i, action, || a.new_id());
    shown[next].1.range = previous.range;
    shown[next].1.locked = previous.locked;
    select(s, &shown[next]);
    s.mask = next;
    s.folded.remove(&root);
    a.replace_layers(shown);
}

// Host the same tree in exactly one place. The controls and the visible
// thumbnail requests stay with the editor even when the hierarchy floats.
fn tree_host(ui: &mut Ui, mut floating: bool, draw: impl FnOnce(&mut Ui, bool)) -> bool {
    if floating {
        let ctx = ui.ctx();
        let screen = ctx.screen_rect();
        let width = (screen.width() - 36.).clamp(170., 284.);
        egui::Window::new("Mask layers")
            .id(egui::Id::new(("mask-tree", ctx.viewport_id())))
            .open(&mut floating)
            .enabled(ui.is_enabled())
            .default_pos(screen.min + egui::vec2(16., 105.))
            .constrain_to(screen)
            .resizable(false)
            .collapsible(false)
            .default_width(width)
            .show(ctx, |ui| {
                ui.set_width(width);
                draw(ui, true);
            });
    } else {
        draw(ui, false);
    }
    floating
}

fn reveal_offset(offset: f32, height: f32, row: usize, pitch: f32, row_height: f32) -> f32 {
    let top = row as f32 * pitch;
    let bottom = top + row_height;
    if top < offset { top } else if bottom > offset + height { (bottom - height).max(0.) } else { offset }
}

// Plain arrows remain available for refining connected selection boundaries.
fn step_layer(
    ui: &Ui,
    visible: &[usize],
    current: usize,
    rows: &[Row],
    s: &mut Controls,
) -> Option<usize> {
    if !ui.is_enabled() || ui.ctx().wants_keyboard_input() {
        return None;
    }
    let at = visible.iter().position(|&slot| slot == current)?;
    ui.input_mut(|input| {
        if input.pointer.any_down() || input.modifiers != egui::Modifiers::SHIFT {
            return None;
        }
        let g = group(rows, current);
        let id = rows[g.start].0;
        if input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowLeft) {
            if current == g.start && g.len() > 1 {
                s.folded.insert(id);
            }
            return Some(g.start);
        }
        if input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowRight) {
            if current == g.start && g.len() > 1 && !s.folded.remove(&id) {
                return Some(current + 1);
            }
            return Some(current);
        }
        let next = if input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowUp) {
            at.checked_sub(1)?
        } else if input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowDown) {
            at + 1
        } else {
            return None;
        };
        visible.get(next).copied()
    })
}

pub(super) fn mask_list(ui: &mut Ui, a: &mut Advanced, s: &mut Controls) {
    let mut rows = a.layers();
    let slots = visible(&rows);
    let mut shown: Vec<_> = slots.iter().map(|&i| rows[i].clone()).collect();
    let fallback = slots.iter().position(|i| *i == s.mask).unwrap_or(0);
    let mut i = locate(&shown, s.mask_id, fallback);
    if s.mask_id != 0 && s.mask_id != shown[i].0 {
        s.stop();
    }
    s.thumbs.requested.clear();
    let mut changed = false;
    let mut action = None;
    let mut chosen = None;
    let mut reveal = false;
    ui.scope(|ui| {
        let h = ui.spacing().interact_size.y.max(25.);
        ui.spacing_mut().interact_size.y = h;
        let floating = tree_host(ui, s.floating_masks, |ui, detached| {
            if s.mask_list_host.replace(detached).is_some_and(|previous| previous != detached) {
                s.reveal_mask_row = true;
            }
            ui.horizontal_wrapped(|ui| {
                for (op, label, hint) in [
                    (
                        Action::New,
                        "+ Mask",
                        "Start a new adjustment below this group",
                    ),
                    (
                        Action::Add,
                        "Add",
                        "Add a shape sharing this mask's adjustment",
                    ),
                    (
                        Action::Subtract,
                        "Subtract",
                        "Exclude a shape from this adjustment",
                    ),
                    (
                        Action::Intersect,
                        "Intersect",
                        "Keep only the overlap with a new shape or range",
                    ),
                ] {
                    let enabled=allowed(&shown,i,op) && (op==Action::New || !shown[group(&shown,i).start].1.hidden);
                    let button = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(hint);
                    let popup = button.id.with(("shape", label));
                    if button.clicked() {
                        ui.memory_mut(|mem|mem.toggle_popup(popup));
                    }
                    egui::popup_above_or_below_widget(ui, popup, &button, egui::AboveOrBelow::Below,
                        egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                        ui.set_width(245.);
                        if let Some(tool) = shape_choices(ui,a,None) {
                            chosen = Some((op,tool));
                            ui.memory_mut(|mem|mem.close_popup());
                        }
                    });
                }
            });
            let h = ui.spacing().interact_size.y.max(25.);
            ui.spacing_mut().interact_size.y = h;
            let pitch = h + ui.spacing().item_spacing.y;
            let root_id = shown[group(&shown, i).start].0;
            let mut expanded = true;
            let visible: Vec<_> = shown
                .iter()
                .enumerate()
                .filter_map(|(j, (id, m))| {
                    if m.operation == 0 {
                        expanded = !s.folded.contains(id);
                    }
                    (expanded || m.operation == 0).then_some(j)
                })
                .collect();
            let next = step_layer(ui, &visible, i, &shown, s);
            if let Some(slot) = next {
                if i != slot {
                    i = slot;
                    select(s, &shown[i]);
                }
                ui.ctx().request_repaint();
            }
            let height = if detached {
                (ui.ctx().screen_rect().height() - 165.).clamp(pitch, 5. * pitch)
            } else if ui.ctx().screen_rect().height() < 750.
                && s.folded.is_empty()
                && visible.len() > 4
            {
                3. * pitch
            } else {
                5. * pitch
            };
            let area = egui::ScrollArea::vertical()
                .id_salt("mask-groups")
                .min_scrolled_height(pitch)
                .max_height(height)
                .auto_shrink([false, true]);
            let output = area.show_rows(ui, h, visible.len(), |ui, range| {
                for &j in &visible[range] {
                    let (id, mask) = &shown[j];
                    let child = mask.operation != 0;
                    let name = mask_name(mask);
                    let label = if child {
                        format!(
                            "{} · {}",
                            OPS[mask.operation as usize],
                            if name.is_empty() { kind(mask) } else { name }
                        )
                    } else if name.is_empty() {
                        format!(
                            "Mask {} · {}",
                            shown[..=j].iter().filter(|(_, r)| r.operation == 0).count(),
                            kind(mask)
                        )
                    } else {
                        name.to_string()
                    };
                    let label = if mask.hidden {
                        format!("{label} (hidden)")
                    } else {
                        label
                    };
                    ui.push_id(*id, |ui| {
                        ui.horizontal(|ui| {
                            if child {
                                ui.add_space(20.);
                            } else if group(&shown, j).len() > 1 {
                                let folded = s.folded.contains(id);
                                if ui
                                    .small_button(if folded { "+" } else { "-" })
                                    .on_hover_text("Show or hide components")
                                    .clicked()
                                {
                                    if folded {
                                        s.folded.remove(id);
                                    } else {
                                        s.folded.insert(*id);
                                        if *id == root_id && j != i {
                                            i = j;
                                            select(s, &shown[j]);
                                        }
                                    }
                                }
                            } else {
                                ui.add_space(12.);
                            }
                            s.thumbs.requested.push(*id);
                            if let Some(texture) = s.thumbs.images.get(id) {
                                let img = egui::Image::new((texture.id(), egui::vec2(30., 20.)))
                                    .sense(egui::Sense::click());
                                if ui
                                    .add(img)
                                    .on_hover_text(
                                        "Approximate coverage · white areas receive the adjustment",
                                    )
                                    .clicked()
                                {
                                    i = j;
                                    select(s, &shown[j]);
                                }
                            } else {
                                ui.add_space(30.);
                            }
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            s.eyes.button(
                                ui,
                                crate::camera::eyes::Target::Local(
                                    *id,
                                    crate::camera::eyes::Part::Layer,
                                ),
                                !mask.hidden && mask.kind != Kind::Off,
                                false,
                            );
                            let text = egui::RichText::new(&label);
                            let text = if child { text } else { text.strong() };
                            let text = if mask.hidden { text.weak() } else { text };
                            if ui
                                .add_sized(
                                    [ui.available_width(), h],
                                    egui::SelectableLabel::new(i == j, text),
                                )
                                .on_hover_text(label)
                                .clicked()
                            {
                                i = j;
                                select(s, &shown[j]);
                            }
                        });
                    });
                }
            });
            if std::mem::take(&mut s.reveal_mask_row) {
                if let Some(row) = visible.iter().position(|&j| j == i) {
                    let mut state = output.state;
                    let offset = reveal_offset(state.offset.y, output.inner_rect.height(), row, pitch, h);
                    if offset != state.offset.y {
                        state.offset.y = offset;
                        state.store(ui.ctx(), output.id);
                        ui.ctx().request_repaint();
                    }
                }
            }
        });
        s.floating_masks = floating;
        let g = group(&shown, i);
        let root = i == g.start;
        let count = g.len();
        let commands = [
            (Action::Up, "Move up"),
            (Action::Down, "Move down"),
            (Action::Duplicate, "Duplicate"),
            (
                Action::Delete,
                if root && count > 1 {
                    "Delete group"
                } else {
                    "Delete"
                },
            ),
        ]
        .map(|(op, name)| (op, name, allowed(&shown, i, op)));
        ui.horizontal_wrapped(|ui| {
            let (id, m) = &mut shown[i];
            ui.push_id(*id, |ui| {
                ui.menu_button("Layer…", |ui| {
                    ui.set_min_width(170.);
                    let mut name = mask_name(m).to_string();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut name)
                                .desired_width(168.)
                                .hint_text(if root { "Mask name" } else { "Component name" }),
                        )
                        .changed()
                    {
                        while name.len() > 16 {
                            name.pop();
                        }
                        if name != mask_name(m) {
                            set_name(m, &name);
                            changed = true;
                        }
                    }
                    if ui.checkbox(&mut m.hidden, "Hide").changed() {
                        changed = true;
                        if m.hidden {
                            s.stop();
                        }
                    }
                    if !root {
                        ui.separator();
                        for (n, title) in OPS.iter().enumerate().skip(1) {
                            changed |= ui
                                .selectable_value(&mut m.operation, n as u8, *title)
                                .changed();
                        }
                    }
                    ui.separator();
                    for (op, title, enabled) in commands {
                        if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                            action = Some(op);
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_hover_text("Rename, hide, reorder, duplicate or delete this layer");
            });
            let mut overlay = s.overlay_mode() != 2;
            if ui
                .checkbox(&mut overlay, "Overlay")
                .on_hover_text("Toggle mask overlay (O)")
                .changed()
            {
                s.toggle_overlay();
            }
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut s.floating_masks,"Float mask list")
                    .on_hover_text("Shift + Up/Down selects a layer. Shift + Left/Right moves between masks and components.");
                ui.separator();
                for (n, name) in [(0, "Red"), (1, "Blue"), (3, "Edges")] {
                    if ui.selectable_label(s.overlay_mode() == n, name).clicked() {
                        s.choose_overlay(n);
                        ui.close_menu();
                    }
                }
                if ui
                    .selectable_label(!s.manual_overlay, "Auto")
                    .on_hover_text("Show coverage when drawing")
                    .clicked()
                {
                    s.manual_overlay = false;
                    s.overlay_hidden = false;
                    if s.overlay == 2 {
                        s.overlay = s.last_overlay;
                    }
                    s.drawing = true;
                    ui.close_menu();
                }
                if ui
                    .checkbox(&mut s.component_only, "Only selected component")
                    .changed()
                {
                    s.overlay_hidden = false;
                }
                ui.checkbox(&mut s.mask_hist, "Source histogram");
            });
        });
        if shown.len() >= MAX_LAYERS {
            ui.small("Mask limit reached. Delete a mask or component to add another.");
        }
    });
    if let Some((op, tool)) = chosen {
        create_shape(a, s, shown, i, op, tool);
        ui.ctx().request_repaint();
        return;
    }
    if let Some(op) = action {
        i = apply(&mut shown, i, op, || a.new_id());
        select(s, &shown[i]);
        // The list is drawn before commands are applied. Unfold the selected
        // group now so a moved or duplicated component is visible next frame.
        s.folded.remove(&shown[group(&shown, i).start].0);
        reveal = true;
        changed = true;
    }
    s.mask_id = shown[i].0;
    if reveal {
        s.mask = i;
        a.replace_layers(shown);
    } else {
        s.mask = slots[i];
        if changed {
            rows[s.mask] = shown[i].clone();
            a.replace_layers(rows);
        }
    }
    // Overlay controls share the layer toolbar above.
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: u64, operation: u8) -> Row {
        (
            id,
            Mask {
                kind: Kind::Brush,
                locked: true,
                operation,
                ..Default::default()
            },
        )
    }
    fn ids(rows: &[Row]) -> Vec<u64> {
        rows.iter().map(|r| r.0).collect()
    }

    #[test]
    fn reveal_moves_only_when_row_is_outside_viewport() {
        assert_eq!(reveal_offset(30., 90., 2, 30., 25.), 30.);
        assert_eq!(reveal_offset(30., 90., 0, 30., 25.), 0.);
        assert_eq!(reveal_offset(30., 90., 5, 30., 25.), 85.);
    }

    #[test]
    fn host_changes_reveal_a_selected_row_in_a_long_list() {
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        a.replace_layers((7..17).map(|id| row(id, 0)).collect());
        let mut s = Controls { section: 4, mask_id: 16, mask: 9, ..Default::default() };
        let mut frame = |s: &mut Controls| {
            let _ = ctx.run(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.))), ..Default::default() }, |ctx| {
                egui::SidePanel::right("mask-controls").exact_width(290.).show(ctx, |ui| mask_list(ui, &mut a, s));
            });
        };
        frame(&mut s);
        s.floating_masks = true;
        frame(&mut s);
        frame(&mut s);
        assert!(s.thumbs.requested.contains(&16));
        s.floating_masks = false;
        frame(&mut s);
        frame(&mut s);
        assert!(s.thumbs.requested.contains(&16));
        assert_eq!(s.mask_id, 16);
    }

    #[test]
    fn floating_and_docked_trees_share_selection_without_editing() {
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        a.replace_layers(vec![row(7, 0), row(8, 1), row(9, 2), row(10, 0)]);
        let original = a.layers();
        let mut s = Controls {
            section: 4,
            mask_id: 7,
            ..Default::default()
        };
        s.folded.insert(7);
        let mut frame = |s: &mut Controls, key: Option<egui::Key>, modifiers| {
            let events = key
                .into_iter()
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                })
                .collect();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 460.),
                    )),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::right("mask-controls")
                        .exact_width(290.)
                        .show(ctx, |ui| {
                            mask_list(ui, &mut a, s);
                        });
                },
            );
        };
        let shift = egui::Modifiers::SHIFT;
        frame(&mut s, None, shift);
        frame(&mut s, Some(egui::Key::ArrowDown), shift);
        assert_eq!((s.mask_id, s.mask), (10, 3));
        s.floating_masks = true;
        frame(&mut s, None, shift);
        frame(&mut s, None, shift);
        assert_eq!(s.thumbs.requested, vec![7, 10]);
        assert_eq!(s.mask_id, 10);
        frame(&mut s, Some(egui::Key::ArrowUp), egui::Modifiers::NONE);
        assert_eq!(s.mask_id, 10);
        frame(&mut s, Some(egui::Key::ArrowUp), shift);
        assert_eq!(s.mask_id, 7);
        frame(&mut s, Some(egui::Key::ArrowRight), shift);
        assert!(!s.folded.contains(&7));
        assert_eq!(s.mask_id, 7);
        frame(&mut s, Some(egui::Key::ArrowRight), shift);
        assert_eq!(s.mask_id, 8);
        frame(&mut s, Some(egui::Key::ArrowLeft), shift);
        assert_eq!(s.mask_id, 7);
        frame(&mut s, Some(egui::Key::ArrowLeft), shift);
        assert!(s.folded.contains(&7));
        frame(&mut s, Some(egui::Key::ArrowRight), shift);
        frame(&mut s, Some(egui::Key::ArrowDown), shift);
        frame(&mut s, Some(egui::Key::ArrowDown), shift);
        assert_eq!((s.mask_id, s.mask), (9, 2));
        s.floating_masks = false;
        frame(&mut s, None, shift);
        assert_eq!((s.mask_id, s.mask), (9, 2));
        assert_eq!(s.thumbs.requested, vec![7, 8, 9, 10]);
        assert_eq!(a.layers(), original);
    }
    #[test]
    fn reorder_whole_groups_and_constrain_components() {
        let mut rows = vec![row(7, 0), row(8, 1), row(9, 2), row(10, 0), row(11, 3)];
        let i = apply(&mut rows, 0, Action::Down, || unreachable!());
        assert_eq!(i, 2);
        assert_eq!(ids(&rows), [10, 11, 7, 8, 9]);
        assert_eq!(locate(&rows, 8, 1), 3);
        assert!(!allowed(&rows, 3, Action::Up));
        assert!(!allowed(&rows, 4, Action::Down));
        assert_eq!(apply(&mut rows, 4, Action::Up, || unreachable!()), 3);
        assert_eq!(ids(&rows), [10, 11, 7, 9, 8]);
        assert_eq!(apply(&mut rows, 2, Action::Up, || unreachable!()), 0);
        assert_eq!(ids(&rows), [7, 9, 8, 10, 11]);
    }
    #[test]
    fn duplicate_creates_independent_ids_and_safe_names() {
        let mut rows = vec![row(7, 0), row(8, 1), row(9, 2)];
        set_name(&mut rows[0].1, "éééééééé");
        let mut id = 9;
        let i = apply(&mut rows, 0, Action::Duplicate, || {
            id += 1;
            id
        });
        assert_eq!(i, 3);
        assert_eq!(ids(&rows), [7, 8, 9, 10, 11, 12]);
        assert_eq!(mask_name(&rows[i].1), "ééééé copy");
        rows[4].1.hidden = true;
        assert!(!rows[1].1.hidden);
        assert_eq!(apply(&mut rows, i, Action::Delete, || unreachable!()), 0);
        assert_eq!(ids(&rows), [7, 8, 9]);
        assert_eq!(apply(&mut rows, 0, Action::Delete, || 13), 0);
        assert_eq!(rows, [(13, Mask::default())]);
    }
    #[test]
    fn blank_legacy_slots_do_not_discard_hidden_groups() {
        let mut rows: Vec<_> = (1..=6).map(|id| (id, Mask::default())).collect();
        assert_eq!(visible(&rows), [0]);
        rows[4] = row(5, 0);
        rows[4].1.hidden = true;
        rows[5] = row(6, 3);
        assert_eq!(visible(&rows), [4, 5]);
        rows[4].1 = Mask::default();
        assert_eq!(visible(&rows), [4, 5]);
    }
    #[test]
    fn laptop_mask_picker_keeps_existing_edits_until_a_shape_is_chosen() {
        use egui::{Event, PointerButton, Pos2, RawInput, Rect};
        for touch in [false, true] {
            let ctx = egui::Context::default();
            let mut recipe = crate::develop::Recipe::default();
            let mut state = Controls::default();
            state.open(4);
            let frame = |recipe: &mut crate::develop::Recipe, state: &mut Controls, events| {
                ctx.run(
                    RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 680.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::SidePanel::right("edit-test")
                            .exact_width(290.)
                            .show(ctx, |ui| {
                                ui.style_mut().text_styles.insert(
                                    egui::TextStyle::Button,
                                    egui::FontId::proportional(if touch { 18. } else { 16. }),
                                );
                                if touch {
                                    ui.spacing_mut().interact_size.y = 34.;
                                }
                                ui.spacing_mut().item_spacing = vec2(5., 3.);
                                egui::ScrollArea::vertical()
                                    .max_height(420.)
                                    .show(ui, |ui| {
                                        super::super::ui(
                                            ui,
                                            recipe,
                                            state,
                                            &Default::default(),
                                            std::path::Path::new("test.nef"),
                                        );
                                    });
                            });
                    },
                )
            };
            let click = |label: &str, recipe: &mut crate::develop::Recipe, state: &mut Controls| {
                frame(recipe, state, vec![]);
                let out = frame(recipe, state, vec![]);
                let point = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            let r = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(s.clip_rect.contains_rect(r), "{label} is clipped");
                            Some(r.center())
                        }
                        _ => None,
                    })
                    .expect(label);
                // Move before pressing so the scroll area doesn't treat
                // the trip from the previous control as a drag.
                frame(recipe, state, vec![Event::PointerMoved(point)]);
                for pressed in [true, false] {
                    frame(
                        recipe,
                        state,
                        vec![
                            Event::PointerMoved(point),
                            Event::PointerButton {
                                pos: point,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                    );
                }
            };
            click("Brush", &mut recipe, &mut state);
            assert!(recipe.advanced.mask_at(state.mask).kind == Kind::Brush);
            let before = recipe.clone();
            click("Subtract", &mut recipe, &mut state);
            assert!(state.drawing());
            assert_eq!(before, recipe);
            frame(
                &mut recipe,
                &mut state,
                vec![Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
            );
            assert_eq!(before, recipe);
            click("Add", &mut recipe, &mut state);
            click("Linear gradient", &mut recipe, &mut state);
            let added = recipe.advanced.mask_at(state.mask);
            assert!(added.kind == Kind::Linear && added.operation == 1);
            click("Subtract", &mut recipe, &mut state);
            click("Radial gradient", &mut recipe, &mut state);
            let cut = recipe.advanced.mask_at(state.mask);
            assert!(cut.kind == Kind::Radial && cut.operation == 2);
        }
    }

    #[test]
    fn picker_commits_only_on_tool_click_and_preserves_sibling_geometry() {
        for (operation, title, tool, expected) in [
            (0, "New", "Brush", Kind::Brush),
            (1, "Add", "Radial gradient", Kind::Radial),
            (2, "Subtract", "Linear gradient", Kind::Linear),
            (3, "Intersect", "Color range", Kind::Color),
        ] {
            let ctx = egui::Context::default();
            let mut a = Advanced::default();
            let mut rows = vec![row(7, 0), row(8, 1), row(9, 0)];
            rows[0].1.exposure = 42;
            assert!(rows[1].1.begin([1200, 2300], false));
            a.replace_layers(rows.clone());
            let mut s = Controls {
                section: 4,
                mask: 1,
                mask_id: 8,
                drawing: true,
                ..Default::default()
            };
            s.open_mask_picker();
            assert!(!s.drawing());
            let frame = |events, a: &mut Advanced, s: &mut Controls| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(260., 270.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if s.creating_mask() {
                                create_panel(ui, a, s, std::path::Path::new("chart.png"));
                            }
                        });
                    },
                )
            };
            let click = |label: &str, a: &mut Advanced, s: &mut Controls| {
                let out = frame(vec![], a, s);
                let pos = out
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                            assert!(shape.clip_rect.contains_rect(rect), "{label}");
                            Some(rect.center())
                        }
                        _ => None,
                    })
                    .expect(label);
                for pressed in [true, false] {
                    let _ = frame(
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                        a,
                        s,
                    );
                }
            };
            click(title, &mut a, &mut s);
            assert_eq!(a.layers(), rows);
            s.dismiss_mask_picker();
            assert!(s.drawing());
            assert_eq!((s.mask, s.mask_id), (1, 8));
            s.open_mask_picker();
            click(title, &mut a, &mut s);
            click(tool, &mut a, &mut s);
            assert!(!s.creating_mask() && s.drawing());
            let mut after = a.layers();
            let (id, added) = after.remove(2);
            assert_eq!(after, rows);
            assert_eq!((s.mask, s.mask_id), (2, id));
            assert_eq!((added.operation, added.kind), (operation, expected));
            assert_eq!(added.count, 0);
            assert_eq!(added.center, if expected == Kind::Color { 0 } else { 50 });
        }
    }

    #[test]
    fn replace_keeps_legacy_slots_names_and_adjustments_and_clears_old_strokes() {
        let mut a = Advanced::default();
        *a.mask_mut(2) = row(3, 0).1;
        let m = a.mask_mut(3);
        *m = row(4, 2).1;
        set_name(m, "Roof");
        m.exposure = 83;
        m.light[1] = -42;
        assert!(m.begin([250, 1400], false));
        let original = a.clone();
        let mut s = Controls {
            mask: 3,
            mask_id: 4,
            ..Default::default()
        };
        let rows = vec![a.layers()[2], a.layers()[3]];
        create_shape(
            &mut a,
            &mut s,
            rows.clone(),
            1,
            Action::Replace,
            Kind::Brush,
        );
        assert!(a == original);
        create_shape(&mut a, &mut s, rows, 1, Action::Replace, Kind::Radial);
        assert_eq!((s.mask, s.mask_id), (3, 4));
        assert_eq!(a.layers().len(), original.layers().len());
        assert_eq!(a.mask_at(2), original.mask_at(2));
        let m = a.mask_at(3);
        assert_eq!((m.operation, m.kind, m.count), (2, Kind::Radial, 0));
        assert_eq!(mask_name(m), "Roof");
        assert_eq!((m.exposure, m.light[1]), (83, -42));
        assert!(m.points.iter().all(|p| *p == [0, 0]));
    }

    #[test]
    fn picker_protects_hidden_and_full_groups_and_reuses_the_empty_slot() {
        let mut a = Advanced::default();
        let mut s = Controls::default();
        let mut rows = vec![row(7, 0), row(8, 1)];
        rows[0].1.hidden = true;
        a.replace_layers(rows.clone());
        create_shape(
            &mut a,
            &mut s,
            rows.clone(),
            1,
            Action::Subtract,
            Kind::Brush,
        );
        assert!(a.layers() == rows);
        let full = (7..7 + MAX_LAYERS as u64)
            .map(|id| row(id, 0))
            .collect::<Vec<_>>();
        a.replace_layers(full.clone());
        create_shape(&mut a, &mut s, full.clone(), 0, Action::New, Kind::Sky);
        assert!(a.layers() == full);
        a = Advanced::default();
        create_shape(
            &mut a,
            &mut s,
            vec![(1, Mask::default())],
            0,
            Action::New,
            Kind::Radial,
        );
        assert_eq!(a.layers().len(), 1);
        assert_eq!((s.mask, s.mask_id, a.mask_at(0).kind), (0, 1, Kind::Radial));
    }

    #[test]
    fn full_brush_continues_in_order_without_replacing_adjustments() {
        for subtract in [false, true] {
            let mut a = Advanced::default();
            let mut s = Controls {
                mask: 1,
                mask_id: 8,
                erase: true,
                ..Default::default()
            };
            s.folded.insert(7);
            let mut rows = vec![row(7, 0), row(8, 1), row(9, 2), row(10, 0)];
            rows[0].1.exposure = 35;
            rows[1].1.kind = Kind::Brush;
            rows[1].1.range = 42;
            for x in 0..super::super::brush::CAPACITY {
                assert!(rows[1].1.begin([x as u16, 200], false));
            }
            a.replace_layers(rows.clone());
            let ctx = egui::Context::default();
            let frame = |events, requested: &mut Option<bool>| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(260., 120.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            *requested = brush_capacity(ui, &a, s.mask);
                        });
                    },
                )
            };
            let mut requested = None;
            let out = frame(vec![], &mut requested);
            let label = if subtract {
                "Subtract brush"
            } else {
                "Add brush"
            };
            let pos = out
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                        assert!(shape.clip_rect.contains_rect(rect));
                        Some(rect.center())
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                let _ = frame(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    &mut requested,
                );
            }
            assert_eq!(requested, Some(subtract));
            continue_brush(&mut a, &mut s, requested.unwrap());
            let mut after = a.layers();
            let new = after.remove(3);
            assert!(after == rows);
            assert_eq!(new.1.operation, if subtract { 2 } else { 1 });
            assert_eq!(new.1.range, 42);
            assert_eq!(new.1.strokes(), 0);
            assert_eq!((s.mask, s.mask_id), (3, new.0));
            assert!(s.drawing && !s.erase && !s.folded.contains(&7));
        }
    }

    #[test]
    fn append_component_and_enforce_capacity() {
        let mut rows = vec![row(7, 0), row(8, 3), row(9, 0)];
        assert_eq!(apply(&mut rows, 0, Action::Add, || 10), 2);
        assert_eq!(rows[2], row(10, 1));
        assert_eq!(apply(&mut rows, 1, Action::New, || 11), 3);
        assert_eq!(rows[3], row(11, 0));
        assert_eq!(apply(&mut rows, 0, Action::Intersect, || 12), 3);
        assert_eq!(rows[3], row(12, 3));
        assert_eq!(apply(&mut rows, 3, Action::Add, || 13), 4);
        assert_eq!(rows[4], row(13, 1));
        let full: Vec<_> = (0..MAX_LAYERS).map(|i| row(7 + i as u64, 0)).collect();
        for action in [
            Action::Add,
            Action::Intersect,
            Action::New,
            Action::Duplicate,
        ] {
            assert!(!allowed(&full, 0, action));
        }
    }
}

#[test]
fn overlay_respects_explicit_colour_and_toggle() {
    let mut s = Controls {
        overlay: 1,
        ..Default::default()
    };
    s.overlay_hidden = true;
    assert_eq!(s.overlay_mode(), 2);
    s.toggle_overlay();
    assert_eq!(s.overlay_mode(), 1);
    s.overlay_hidden = true;
    assert_eq!(s.overlay_mode(), 1);
    s.toggle_overlay();
    s.overlay_hidden = false;
    assert_eq!(s.overlay_mode(), 2);
    s.toggle_overlay();
    assert_eq!(s.overlay_mode(), 1);
    s.manual_overlay = false;
    s.keep_overlay_on_adjustment = true;
    s.overlay_hidden = true;
    assert_eq!(s.overlay_mode(), 1);
}

impl Controls {
    pub(crate) fn scope(&self, a: &Advanced) -> String {
        if self.section == 5 || self.section == 6 {
            return if self.section == 6 {
                "Defringe · Photo".into()
            } else {
                if a.spots[self.spot].to.is_none() {
                    return "New repair".into();
                }
                format!(
                    "Spot {} · {}",
                    self.spot + 1,
                    if a.spots[self.spot].patch {
                        "Patch"
                    } else if a.spots[self.spot].heal {
                        "Heal"
                    } else {
                        "Clone"
                    }
                )
            };
        }
        let mut current = 0;
        let mut root = String::new();
        for (i, (id, m)) in a.layer_refs().enumerate() {
            if m.operation == 0 && m.kind != Kind::Off {
                current += 1;
                let name = mask_name(m);
                root = if name.is_empty() {
                    format!("Mask {current}")
                } else {
                    name.to_owned()
                };
            }
            if id == self.mask_id || (self.mask_id == 0 && self.mask == i) {
                if m.kind == Kind::Off {
                    break;
                }
                let component = if m.operation == 0 {
                    kind(m)
                } else {
                    OPS[m.operation as usize]
                };
                return format!("{root}  ›  {component}");
            }
        }
        "Choose a mask tool".into()
    }
}
