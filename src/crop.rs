//! Temporary framing workspace. Its independent previews never change the recipe
//! until Apply. Preview jobs are bounded to one in flight per workspace.
use crate::{
    develop::{self, Linear, Recipe},
    egui::{self, Color32 as C, Pos2, Rect, Response, TextureHandle, Ui, Vec2, pos2, vec2},
};
use std::sync::{Arc, mpsc};

#[derive(PartialEq, Copy, Clone)]
pub enum Mode {
    Crop,
    Guide,
    Split,
}
type Segment = [Pos2; 2];
type Preview = (Recipe, egui::ColorImage, Option<egui::ColorImage>);
enum Drag {
    Move,
    Resize(i8, i8),
    Rotate,
}
pub struct Workspace {
    mode: Mode,
    draft: Recipe,
    ratio: usize,
    swap: bool,
    grid: usize,
    show_guides: bool,
    drag: Option<(Drag, Recipe, Pos2)>,
    lines: Vec<Segment>,
    start: Option<Pos2>,
    message: String,
    split: f32,
    layout: u8,
    zoom: f32,
    offset: Vec2,
    texture: Option<(Recipe, TextureHandle, Option<TextureHandle>)>,
    display: crate::colour::Stamp,
    pending: Option<mpsc::Receiver<Preview>>,
    reference: Option<usize>,
    reference_dirty: bool,
}
fn box_at(r: Recipe, b: Rect) -> Rect {
    let [l, t, right, bottom] = r.crop;
    Rect::from_min_max(
        b.min + b.size() * vec2(l, t),
        b.max - b.size() * vec2(right, bottom),
    )
}
fn set_box(r: &mut Recipe, b: Rect, c: Rect) {
    let a = (c.min - b.min) / b.size();
    let z = (b.max - c.max) / b.size();
    r.crop = [a.x, a.y, z.x, z.y].map(|v| v.clamp(0., 0.985));
}
fn place(b: Rect, center: Pos2, size: Vec2, aspect: Option<f32>) -> Rect {
    let mut s = size.clamp(b.size() * 0.02, b.size());
    if let Some(a) = aspect {
        let min_h = (0.02 * b.width() / a).max(0.02 * b.height());
        let max_h = (b.width() / a).min(b.height());
        let h = s.y.min(s.x / a).max(min_h).min(max_h);
        s = vec2(h * a, h).max(b.size() * 0.02).min(b.size());
    }
    let origin = (center - s * 0.5).clamp(b.min, (b.max - s).max(b.min));
    Rect::from_min_size(origin, s)
}
fn handle(c: Rect, p: Pos2) -> Drag {
    let edge = |x: f32, a: f32, b: f32| {
        if (x - a).abs() < 10. {
            -1
        } else if (x - b).abs() < 10. {
            1
        } else {
            0
        }
    };
    let (x, y) = (
        edge(p.x, c.left(), c.right()),
        edge(p.y, c.top(), c.bottom()),
    );
    if !c.expand(10.).contains(p) {
        Drag::Rotate
    } else if x == 0 && y == 0 {
        Drag::Move
    } else {
        Drag::Resize(x, y)
    }
}
fn crop_double_click(c: Rect, p: Pos2, dragging: bool) -> bool {
    !dragging && c.contains(p) && matches!(handle(c, p), Drag::Move)
}
fn resized(c: Rect, b: Rect, p: Pos2, x: i8, y: i8, a: Option<f32>) -> Rect {
    let x = x as f32;
    let y = y as f32;
    let dir = vec2(x, y);
    let pivot = c.center() - dir * c.size() * 0.5;
    let d = (p - pivot) * dir;
    let mut s = vec2(
        if x == 0. { c.width() } else { d.x },
        if y == 0. { c.height() } else { d.y },
    )
    .max(b.size() * 0.02);
    if let Some(r) = a {
        if x == 0. || (y != 0. && s.y * r > s.x) {
            s.x = s.y * r
        } else {
            s.y = s.x / r
        }
    }
    let s = place(b, pivot, s, a).size();
    place(b, pivot + dir * s * 0.5, s, None)
}
// In centred pixel coordinates, fit the two lines as x = a + s*y
// (or transpose for horizontals). Rotate their vanishing point onto
// the relevant axis, then project it to infinity with Lens::project.
fn solve(lines: &[Segment], size: Vec2, r: &mut Recipe) -> Result<(), &'static str> {
    let d = (lines[0][1] - lines[0][0]) * size;
    let vertical = d.y.abs() > d.x.abs();
    let fit = |line: Segment| {
        let [a, b] = line.map(|p| {
            let v = (p - Pos2::ZERO - Vec2::splat(0.5)) * size;
            if vertical { v } else { vec2(v.y, v.x) }
        });
        if (b.y - a.y).abs() <= (b.x - a.x).abs() || (a.y - b.y).abs() < 0.001 {
            return None;
        }
        let slope = (b.x - a.x) / (b.y - a.y);
        Some((a.x - slope * a.y, slope))
    };
    let err = "Draw two separate edges in the same direction.";
    let (a, s) = fit(lines[0]).ok_or(err)?;
    let (b, t) = fit(lines[1]).ok_or(err)?;
    let cross = if vertical { size.x } else { size.y };
    if (b - a).abs() < cross * 0.025 {
        return Err(err);
    }
    let inverse = (s - t) / (b - a);
    let theta = (s + a * inverse).atan() * if vertical { 1. } else { -1. };
    let zoom = theta.cos() + theta.sin().abs() * (size.x / size.y).max(size.y / size.x);
    let correction = 250. * (if vertical { size.y } else { size.x }) * inverse * theta.cos() / zoom;
    if theta.abs() > std::f32::consts::FRAC_PI_4 || correction.abs() > 100. {
        return Err(
            "Perspective outside supported range. Draw longer guides or use manual sliders.",
        );
    }
    r.angle = theta.to_degrees();
    r.vertical = if vertical { correction } else { 0. };
    r.horizontal = if vertical { 0. } else { correction };
    Ok(())
}
const RATIOS: [(&str, f32); 8] = [
    ("Free", 0.),
    ("Original", 0.),
    ("1 : 1", 1.),
    ("3 : 2", 1.5),
    ("4 : 3", 4. / 3.),
    ("5 : 4", 1.25),
    ("16 : 9", 16. / 9.),
    ("2 : 1", 2.),
];
impl Workspace {
    pub fn new(mode: Mode, recipe: Recipe) -> Self {
        let mut w = Self {
            mode,
            draft: recipe,
            ratio: 0,
            swap: false,
            grid: 1,
            show_guides: true,
            drag: None,
            lines: Vec::new(),
            start: None,
            message: String::new(),
            split: 0.5,
            layout: 0,
            zoom: 1.,
            offset: Vec2::ZERO,
            texture: None,
            display: Default::default(),
            pending: None,
            reference: None,
            reference_dirty: false,
        };
        if mode == Mode::Guide {
            w.reset_guides()
        }
        w
    }
    fn reset_guides(&mut self) {
        self.draft.angle = 0.;
        self.draft.vertical = 0.;
        self.draft.horizontal = 0.;
        self.lines.clear();
        self.start = None;
        self.message.clear();
    }
    fn aspect(&self, size: Vec2) -> Option<f32> {
        let a = match self.ratio {
            0 => return None,
            1 => size.x / size.y,
            i => RATIOS[i].1,
        };
        Some(if self.swap { 1. / a } else { a })
    }
    fn preview(
        &mut self,
        ctx: &egui::Context,
        src: &Arc<Linear>,
        versions: &[Recipe],
        baseline: Option<&Recipe>,
    ) {
        if self.display.changed() {
            self.texture = None;
        }
        let mut target = self.draft.clone();
        if self.mode != Mode::Split {
            target.crop = [0.; 4]
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((r, img, before)) => {
                    self.texture = Some((
                        r,
                        ctx.load_texture(
                            "Framing",
                            crate::colour::for_display(img),
                            Default::default(),
                        ),
                        before.map(|i| {
                            ctx.load_texture(
                                "Reference",
                                crate::colour::for_display(i),
                                Default::default(),
                            )
                        }),
                    ));
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = "Preview failed. Cancel and reopen.".into();
                    return;
                }
                _ => return,
            }
        }
        if !self.reference_dirty && self.texture.as_ref().is_some_and(|t| t.0 == target) {
            return;
        }
        self.reference_dirty = false;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let src = src.clone();
        let ctx = ctx.clone();
        let comparison = (self.mode == Mode::Split).then(|| {
            self.reference
                .and_then(|i| versions.get(i).cloned())
                .or_else(|| baseline.cloned())
                .unwrap_or_default()
                .merge(target.clone(), [false, false, true, true, false, false])
        });
        std::thread::spawn(move || {
            let make = |recipe| {
                let img = develop::render(&src, recipe, 1440);
                let pixels = img
                    .pixels()
                    .map(|p| {
                        let [r, g, b] = p.0.map(|x| (x >> 8) as u8);
                        C::from_rgb(r, g, b)
                    })
                    .collect();
                egui::ColorImage {
                    size: [img.width() as usize, img.height() as usize],
                    pixels,
                }
            };
            let _ = tx.send((target.clone(), make(target), comparison.map(make)));
            ctx.request_repaint();
        });
    }
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        src: &Arc<Linear>,
        versions: &[Recipe],
        recipe: &mut Recipe,
        baseline: Option<&Recipe>,
        label: &str,
    ) -> bool {
        let mut apply = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut size = vec2(src.width() as f32, src.height() as f32);
        if self.draft.turns % 2 == 1 {
            size = vec2(size.y, size.x)
        }
        egui::TopBottomPanel::top("framing_bar").show(ctx, |ui| {
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| match self.mode {
                Mode::Crop => {
                    ui.strong("Crop");
                    let old = (self.ratio, self.swap);
                    egui::ComboBox::from_id_salt("ratio")
                        .selected_text(RATIOS[self.ratio].0)
                        .show_ui(ui, |ui| {
                            for (i, (name, _)) in RATIOS.iter().enumerate() {
                                ui.selectable_value(&mut self.ratio, i, *name);
                            }
                        });
                    if ui
                        .add_enabled(self.ratio > 0, egui::Button::new("Swap ratio"))
                        .clicked()
                    {
                        self.swap = !self.swap
                    }
                    if old != (self.ratio, self.swap) {
                        let b = Rect::from_min_size(Pos2::ZERO, size);
                        let c = box_at(self.draft.clone(), b);
                        let ar = self.aspect(size);
                        let new = place(
                            b,
                            c.center(),
                            if old.1 != self.swap {
                                vec2(c.height(), c.width())
                            } else {
                                c.size()
                            },
                            ar,
                        );
                        set_box(&mut self.draft, b, new)
                    }
                    egui::ComboBox::from_id_salt("crop guides")
                        .selected_text(GUIDES[self.grid])
                        .show_ui(ui, |ui| {
                            guides_menu(ui, &mut self.grid, false);
                        });
                    guide_visibility(ui, &mut self.show_guides);
                    ui.add(
                        egui::Slider::new(&mut self.draft.angle, -45.0..=45.0)
                            .suffix("°")
                            .step_by(0.1),
                    );
                    if ui.button("Reset crop").clicked() {
                        self.draft.crop = [0.; 4];
                        self.draft.angle = 0.;
                        self.ratio = 0;
                        self.swap = false;
                    }
                    let c = box_at(self.draft.clone(), Rect::from_min_size(Pos2::ZERO, size));
                    ui.label(format!("{:.0} × {:.0} px", c.width(), c.height()));
                }
                Mode::Guide => {
                    ui.strong("Guided perspective");
                    if ui.button("Clear guides").clicked() {
                        self.reset_guides()
                    }
                    if self.lines.len() == 2 {
                        ui.label(format!(
                            "Angle {:+.2}°    Vertical {:+.1}    Horizontal {:+.1}",
                            self.draft.angle, self.draft.vertical, self.draft.horizontal
                        ));
                    }
                }
                Mode::Split => {
                    ui.strong("Before / After");
                    let old = self.reference;
                    egui::ComboBox::from_id_salt("compare_version")
                        .selected_text(
                            self.reference
                                .map(|i| format!("Version {}", i + 1))
                                .unwrap_or_else(|| label.to_owned()),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.reference, None, label);
                            for i in 0..versions.len() {
                                ui.selectable_value(
                                    &mut self.reference,
                                    Some(i),
                                    format!("Version {}", i + 1),
                                );
                            }
                        });
                    if old != self.reference {
                        self.reference_dirty = true
                    }
                    for (i, name) in ["Divider", "Side by side", "Stacked"].iter().enumerate() {
                        ui.selectable_value(&mut self.layout, i as u8, *name);
                    }
                    if self.layout > 0 {
                        if ui.button("Fit").clicked() {
                            self.zoom = 1.;
                            self.offset = Vec2::ZERO;
                        }
                        ui.label(format!("{:.1}× linked", self.zoom));
                    }
                }
            });
            ui.add_space(6.);
        });
        self.preview(ctx, src, versions, baseline);
        egui::TopBottomPanel::bottom("framing_actions").show(ctx, |ui| {
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                let split = self.mode == Mode::Split;
                let can_apply = self.mode != Mode::Guide || self.lines.len() == 2;
                if !split {
                    apply |= ui
                        .add_enabled(can_apply, egui::Button::new("Apply    Enter"))
                        .clicked();
                }
                cancel |= ui
                    .button(if split {
                        "Close    Esc"
                    } else {
                        "Cancel    Esc"
                    })
                    .clicked();
                if self.pending.is_some() {
                    ui.spinner();
                }
                let hint = match self.mode {
                    Mode::Crop => "Drag a handle to resize, inside to move or outside to rotate.",
                    Mode::Guide if self.lines.len() == 2 => {
                        "Corrected preview. Clear to redraw both guides."
                    }
                    Mode::Guide => {
                        "Trace two verticals or two horizontals. Replaces angle and perspective."
                    }
                    Mode::Split if self.layout > 0 => {
                        "Scroll to zoom both previews · Drag either to pan · Double-click for fit"
                    }
                    Mode::Split => "Before on the left    ·    Current edit on the right",
                };
                ui.label(if self.message.is_empty() {
                    hint
                } else {
                    &self.message
                });
            });
            ui.add_space(6.);
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(crate::bg()).inner_margin(4.))
            .show(ctx, |ui| {
                let Some((_, img, before)) = &self.texture else {
                    ui.centered_and_justified(|ui| {
                        ui.spinner();
                    });
                    return;
                };
                let (r, hit) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                let r = r.shrink(24.);
                if !r.is_positive() {
                    return;
                }
                let pixels = if self.mode == Mode::Split {
                    img.size_vec2()
                } else {
                    size
                };
                let b = Rect::from_center_size(
                    r.center(),
                    pixels * (r.width() / pixels.x).min(r.height() / pixels.y),
                );
                let p = ui.painter();
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                if self.layout > 0
                    && let Some(tex) = before
                {
                    let panes = pair(r, self.layout == 2);
                    let pane = panes[0].size();
                    if pane.min_elem() <= 1. {
                        return;
                    }
                    let base = pixels * (pane.x / pixels.x).min(pane.y / pixels.y);
                    if hit.double_clicked() {
                        self.zoom = 1.;
                        self.offset = Vec2::ZERO;
                    }
                    if let Some(pos) = hit.hover_pos()
                        && let Some(view) = panes.iter().find(|p| p.contains(pos))
                    {
                        let scale = (ui.input(|i| i.smooth_scroll_delta.y) * 0.004).exp();
                        let anchor = pos - view.center();
                        let next = (self.zoom * scale).clamp(1., 16.);
                        self.offset = anchor + (self.offset - anchor) * (next / self.zoom);
                        self.zoom = next;
                    }
                    let touch = crate::touch::gesture(ui, r, "split-preview");
                    if let Some(pinch) = touch.pinch {
                        let old = self.zoom;
                        self.zoom = (old * pinch.factor).clamp(1., 16.);
                        let view = panes[usize::from(panes[1].contains(pinch.center))];
                        self.offset = pinch.pan(view.center(), self.offset, self.zoom / old);
                    } else if !touch.multi && hit.dragged() {
                        self.offset += hit.drag_delta();
                    }
                    let size = base * self.zoom;
                    let extent = ((size - pane) * 0.5).max(Vec2::ZERO);
                    self.offset = self.offset.clamp(-extent, extent);
                    for (area, (photo, label)) in
                        panes.into_iter().zip([(tex, "Before"), (img, "After")])
                    {
                        p.with_clip_rect(area).image(
                            photo.id(),
                            Rect::from_center_size(area.center() + self.offset, size),
                            uv,
                            C::WHITE,
                        );
                        let pt = area.min + vec2(4., 4.);
                        p.rect_filled(
                            Rect::from_min_size(pt, vec2(60., 22.)),
                            3.,
                            C::from_black_alpha(185),
                        );
                        p.text(
                            pt + vec2(30., 11.),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(12.),
                            C::WHITE,
                        );
                    }
                    crate::panning::bars(ui, hit.id, panes[1], size, &mut self.offset, extent);
                    hit.on_hover_cursor(egui::CursorIcon::Grab);
                    return;
                }
                p.image(img.id(), b, uv, C::WHITE);
                if let Some(tex) = before {
                    if (hit.dragged() || hit.clicked())
                        && let Some(at) = hit.interact_pointer_pos()
                    {
                        self.split = ((at.x - b.left()) / b.width()).clamp(0., 1.);
                    }
                    let x = b.left() + self.split * b.width();
                    p.with_clip_rect(Rect::from_min_max(b.min, pos2(x, b.bottom())))
                        .image(tex.id(), b, uv, C::WHITE);
                    p.vline(x, b.y_range(), (3., C::BLACK));
                    p.vline(x, b.y_range(), (1., C::WHITE));
                    p.circle_filled(pos2(x, b.center().y), 6., C::WHITE);
                    hit.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                } else if self.mode == Mode::Guide {
                    if self.pending.is_none() {
                        self.guide(ui, hit, b, size)
                    }
                } else {
                    if hit.double_clicked()
                        && hit.interact_pointer_pos().is_some_and(|p| crop_double_click(box_at(self.draft.clone(), b), p, self.drag.is_some()))
                    {
                        apply = true;
                    }
                    self.crop(ui, hit, b, size)
                }
            });
        if self.mode == Mode::Guide && self.lines.len() != 2 {
            apply = false;
        }
        if apply && !cancel && self.mode != Mode::Split {
            *recipe = self.draft.clone()
        }
        apply || cancel
    }
    fn guide(&mut self, ui: &Ui, hit: Response, b: Rect, size: Vec2) {
        if self.lines.len() == 2 {
            return;
        }
        let pos = |p: Pos2| ((b.clamp(p) - b.min) / b.size()).to_pos2();
        let at = hit.interact_pointer_pos().map(pos);
        if hit.drag_started() {
            self.start = ui
                .input(|i| i.pointer.press_origin())
                .filter(|p| b.contains(*p))
                .map(pos)
        }
        for line in self
            .lines
            .iter()
            .copied()
            .chain(self.start.zip(at).map(|(s, e)| [s, e]))
        {
            let points = line.map(|p| b.min + p.to_vec2() * b.size());
            ui.painter().line_segment(points, (4., C::BLACK));
            ui.painter().line_segment(points, (2., C::YELLOW));
        }
        if hit.drag_stopped()
            && let Some((s, e)) = self.start.take().zip(at)
            && ((s - e) * b.size()).length() > 16.
        {
            self.lines.push([s, e]);
            self.message.clear();
            if self.lines.len() == 2
                && let Err(msg) = solve(&self.lines, size, &mut self.draft)
            {
                self.lines.pop();
                self.message = msg.into();
            }
            ui.ctx().request_repaint();
        }
        hit.on_hover_cursor(egui::CursorIcon::Crosshair);
    }
    fn crop(&mut self, ui: &Ui, hit: Response, b: Rect, size: Vec2) {
        let c = box_at(self.draft.clone(), b);
        if hit.drag_started()
            && let Some(s) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some((handle(c, s), self.draft.clone(), s));
        }
        if let Some((kind, original, s)) = &self.drag
            && let Some(p) = hit.interact_pointer_pos()
        {
            let c = box_at(original.clone(), b);
            let next = match *kind {
                Drag::Rotate => {
                    let angle = (p - b.center()).angle() - (*s - b.center()).angle();
                    self.draft.angle = (original.angle
                        + angle.sin().atan2(angle.cos()).to_degrees())
                    .clamp(-45., 45.);
                    c
                }
                Drag::Move => place(b, c.center() + (p - *s), c.size(), None),
                Drag::Resize(x, y) => resized(c, b, b.clamp(p), x, y, self.aspect(size)),
            };
            set_box(&mut self.draft, b, next);
        }
        if !hit.is_pointer_button_down_on() {
            self.drag = None
        }
        if let Some(p) = hit.hover_pos() {
            hit.on_hover_cursor(match handle(c, p) {
                Drag::Move => egui::CursorIcon::Move,
                Drag::Rotate => egui::CursorIcon::Crosshair,
                Drag::Resize(0, _) => egui::CursorIcon::ResizeVertical,
                Drag::Resize(_, 0) => egui::CursorIcon::ResizeHorizontal,
                Drag::Resize(x, y) if x == y => egui::CursorIcon::ResizeNwSe,
                _ => egui::CursorIcon::ResizeNeSw,
            });
        }
        let c = box_at(self.draft.clone(), b);
        let p = ui.painter();
        for rect in [
            Rect::from_min_max(b.min, pos2(b.right(), c.top())),
            Rect::from_min_max(pos2(b.left(), c.bottom()), b.max),
            Rect::from_min_max(pos2(b.left(), c.top()), c.left_bottom()),
            Rect::from_min_max(c.right_top(), pos2(b.right(), c.bottom())),
        ] {
            p.rect_filled(rect, 0., C::from_black_alpha(170));
        }
        if self.show_guides {
            draw_guides(&p, c, self.grid);
        }
        p.rect_stroke(c, 0., (1., C::WHITE), egui::StrokeKind::Inside);
        for point in [
            c.left_top(),
            c.right_top(),
            c.left_bottom(),
            c.right_bottom(),
            c.center_top(),
            c.center_bottom(),
            c.left_center(),
            c.right_center(),
        ] {
            p.rect_filled(
                Rect::from_center_size(point, Vec2::splat(10.)),
                2.,
                C::BLACK,
            );
            p.rect_filled(Rect::from_center_size(point, Vec2::splat(8.)), 1., C::WHITE);
        }
    }
}
fn pair(r: Rect, stacked: bool) -> [Rect; 2] {
    let axis = if stacked { vec2(0., 1.) } else { vec2(1., 0.) };
    let delta = axis * (r.size() * 0.5 + Vec2::splat(3.));
    [
        Rect::from_min_max(r.min, r.max - delta),
        Rect::from_min_max(r.min + delta, r.max),
    ]
}
fn guide_visibility(ui: &mut Ui, visible: &mut bool) -> Response {
    ui.checkbox(visible, "Show guides")
        .on_hover_text("Show or hide composition guides while keeping the selected pattern. Crop handles and the Develop grid are separate.")
}
#[test]
fn linked_panes_have_matching_sizes() {
    for stacked in [false, true] {
        let [a, b] = pair(Rect::from_min_size(Pos2::ZERO, vec2(801., 601.)), stacked);
        assert_eq!(a.size(), b.size());
        assert!(!a.intersects(b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hiding_guides_retains_pattern_and_recipe() {
        use egui::{Event, PointerButton, Modifiers};
        let ctx = egui::Context::default();
        let mut workspace = Workspace::new(Mode::Crop, Recipe::default());
        workspace.grid = 4;
        let initial = workspace.draft.clone();
        let mut click_at = Pos2::ZERO;
        let mut saw_hidden = false;
        for pressed in [None, Some(true), Some(false), Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(click_at)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton { pos: click_at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() });
            }
            let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 200.))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    click_at = guide_visibility(ui, &mut workspace.show_guides).rect.center();
                });
            });
            if pressed == Some(false) && !workspace.show_guides {
                saw_hidden = true;
                assert_eq!(workspace.grid, 4);
                assert_eq!(workspace.draft, initial);
            }
        }
        assert!(saw_hidden);
        assert!(workspace.show_guides);
        assert_eq!(workspace.grid, 4);
        assert_eq!(workspace.draft, initial);
    }
    #[test]
    fn crop_roundtrip() {
        let b = Rect::from_min_size(pos2(20., 50.), vec2(200., 120.));
        let mut recipe = Recipe::default();
        let next = resized(b, b, pos2(180., 155.), -1, -1, Some(1.));
        set_box(&mut recipe, b, next);
        let c = box_at(recipe.clone(), b);
        assert!((c.width() - c.height()).abs() < 0.01);
        assert!(recipe.crop[0] > 0.45 && recipe.crop[1] > 0.45);
        assert!((c.max - b.max).length() < 0.01);
    }
    #[test]
    fn parallel_and_converging() {
        let mut recipe = Recipe::default();
        let a = [pos2(0.25, 0.), pos2(0.15, 1.)];
        let b = [pos2(0.75, 0.), pos2(0.85, 1.)];
        solve(&[a, b], vec2(600., 400.), &mut recipe).unwrap();
        assert!(recipe.angle.abs() < 0.001 && (recipe.vertical + 83.333).abs() < 0.01);
        assert!(solve(&[a, a], vec2(600., 400.), &mut recipe).is_err());
        solve(
            &[a, [pos2(0.75, 0.), pos2(0.65, 1.)]],
            vec2(600., 400.),
            &mut recipe,
        )
        .unwrap();
        assert!((recipe.angle + 8.53).abs() < 0.01 && recipe.vertical.abs() < 0.001);
    }
}

pub(crate) const GUIDES: [&str; 10] = [
    "No grid",
    "Thirds",
    "Grid",
    "Diagonals",
    "Golden ratio",
    "Golden spiral",
    "Spiral mirrored",
    "Spiral inverted",
    "Spiral rotated",
    "Triangles",
];
pub(crate) fn guides_menu(ui: &mut Ui, guide: &mut usize, allow_none: bool) -> bool {
    for (i, label) in GUIDES.iter().enumerate().skip(usize::from(!allow_none)) {
        if ui.selectable_value(guide, i, *label).clicked() {
            ui.close_menu();
            return true;
        }
    }
    false
}
pub(crate) fn draw_guides(p: &egui::Painter, b: Rect, id: usize) {
    if id == 0 || !b.is_positive() {
        return;
    }
    for stroke in [
        egui::Stroke::new(2_f32, C::from_black_alpha(95)),
        egui::Stroke::new(1_f32, C::from_white_alpha(160)),
    ] {
        let line = |a, b| {
            p.line_segment([a, b], stroke);
        };
        let cross = |t: f32| {
            p.vline(b.left() + b.width() * t, b.y_range(), stroke);
            p.hline(b.x_range(), b.top() + b.height() * t, stroke);
        };
        match id {
            1 => {
                cross(1. / 3.);
                cross(2. / 3.);
            }
            2 => {
                for i in 1..12 {
                    cross(i as f32 / 12.);
                }
            }
            3 => {
                line(b.left_top(), b.right_bottom());
                line(b.right_top(), b.left_bottom());
            }
            4 => {
                cross(0.381966);
                cross(0.618034);
            }
            5..=8 => {
                // Quarter ellipses inscribed in successive golden subdivisions.
                let map = |x: f32, y: f32| {
                    pos2(
                        b.left() + b.width() * if matches!(id, 6 | 8) { 1. - x } else { x },
                        b.top() + b.height() * if id >= 7 { 1. - y } else { y },
                    )
                };
                let (mut x, mut y, mut w, mut h) = (0., 0., 1., 1.);
                let mut last = map(0., 1.);
                for n in 0..10 {
                    let (cx, cy, rx, ry) = match n % 4 {
                        0 => {
                            let a = w * 0.618034;
                            x += a;
                            w -= a;
                            (x, y + h, -a, -h)
                        }
                        1 => {
                            let a = h * 0.618034;
                            y += a;
                            h -= a;
                            (x, y, w, -a)
                        }
                        2 => {
                            let a = w * 0.618034;
                            w -= a;
                            (x + w, y, a, h)
                        }
                        _ => {
                            let a = h * 0.618034;
                            h -= a;
                            (x + w, y + h, -w, a)
                        }
                    };
                    for j in 1..=24 {
                        let (s, c) = (j as f32 * std::f32::consts::FRAC_PI_2 / 24.).sin_cos();
                        let next = if n % 2 == 0 {
                            map(cx + rx * c, cy + ry * s)
                        } else {
                            map(cx + rx * s, cy + ry * c)
                        };
                        line(last, next);
                        last = next;
                    }
                }
            }
            9 => {
                let a = b.left_bottom();
                let v = b.right_top() - a;
                line(a, a + v);
                for q in [b.left_top(), b.right_bottom()] {
                    line(q, a + v * ((q - a).dot(v) / v.length_sq()));
                }
            }
            _ => {}
        }
    }
}

#[test]
fn crop_double_click_only_commits_inside_without_drag() {
    let c = Rect::from_min_max(pos2(20., 20.), pos2(180., 180.));
    assert!(crop_double_click(c, pos2(100., 100.), false));
    assert!(!crop_double_click(c, pos2(20., 100.), false));
    assert!(!crop_double_click(c, pos2(10., 100.), false));
    assert!(!crop_double_click(c, pos2(100., 100.), true));
}
