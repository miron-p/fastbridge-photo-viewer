/// Keep pointer and touch targets outside the scrollbar, including nested lists.
pub(crate) fn reserve_scrollbar(ui: &mut egui::Ui) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_inner_margin = 6.;
    scroll.bar_outer_margin = 0.;
}
mod calibrate;
mod chrome;
mod closing;
pub(crate) mod eyes;
#[cfg(test)]
mod gradient_history;
mod histogram;
#[cfg(test)]
mod pan_tests;
mod panels;
pub(crate) mod scope;
mod shared;
pub(crate) mod views;
use super::*;
use crate::auto::{Axis, Diagnostic};
use develop::Recipe;
struct Canvas<'a> {
    texture: &'a egui::TextureHandle,
    dims: [u32; 2],
    grid: bool,
    detail: Option<&'a ([u32; 4], egui::TextureHandle)>,
    recipe: &'a mut Recipe,
    source: [u32; 2],
    original: Option<&'a develop::Linear>,
    loupe_size: u32,
    before: bool,
}

use egui::{Align, Key, Layout, Rect, Sense, Ui, Vec2, vec2};

#[derive(Default)]
pub struct State {
    close_prompt: closing::Prompt,
    interrupted_mask: bool,
    quick: quick::Quick,
    pub(crate) proof: crate::colour::proof::Proof,
    layout: panels::Layouts,
    view: views::View,
    view_key: String,
    pub(crate) scope: Option<egui::TextureHandle>,
    local_snapshot: Option<crate::advanced::LocalSnapshot>,
    pub(crate) sample_rect: Option<Rect>,
    canvas_bounds: Option<Rect>,
    pub(crate) undo: Vec<Recipe>,
    pub(crate) redo: Vec<Recipe>,
    pub(crate) history_jump: Option<(bool, usize)>,
    dragging: bool,
    mask_drag_start: Option<Box<Recipe>>,
    mask_drag_serial: u64,
    pub(crate) second_drag: bool,
    second_alt: Option<Diagnostic>,
    touch_start: Option<Box<Recipe>>,
    hand_drag: bool,
    native_pinch_delta: f32,
    zoom: f32,
    pan: Vec2,
    // Preserve the requested image-relative centre even if this particular
    // window has to clamp it. Only a local gesture should move that centre.
    focus_offset: Option<Vec2>,
    native: bool,
    pub(crate) tab: u8,
    initialized: bool,
    basic: Option<usize>,
    previous_global: Option<panels::Group>,
    pub(crate) compact: bool,
    filmstrip_before_resize: Option<bool>,
    pub(crate) jump: bool,
    color_restore: Option<f32>,
    ruler: crate::ruler::Ruler,
    picker: bool,
    picked: Option<crate::precision::Sample>,
    wb_hover: Option<[u8; 3]>,
    precision: Option<crate::precision::Options>,
    sampler: bool,
    pins_loaded: bool,
    pin_cache: Option<Box<calibrate::Readings>>,
    kelvin: Option<f32>,
    pub(crate) as_shot: Option<crate::decode::as_shot::Reading>,
    charts: calibrate::Charts,
    sample_at: Option<[f32; 2]>,
    hover: Option<[f32; 2]>,
    loupe: bool,
    pub(crate) split_loupe: bool,
    channels: bool,
    preview: Diagnostic,
    pub(crate) focus_strength: u8,
    search: String,
    changed_only: bool,
    find_tool: bool,
    center: Option<[f32; 2]>,
    power: u8,
    auto_angle: Option<Axis>,
    pub(crate) framing: Option<crate::crop::Workspace>,
    profiles: crate::profiles::Panel,
    pub advanced_ui: crate::advanced::Controls,
}

mod quick;
impl State {
    pub(crate) fn preview_vertical_tools(&mut self) {
        self.layout.load();
        self.layout.current.rail = true;
    }
    pub(crate) fn link_view(&mut self, source: &Self) -> bool {
        let Some(offset) = source.focus_offset else {
            // A newly opened editor hasn't drawn its first image yet.
            return false;
        };
        let zoom = source.zoom.max(1.);
        if self.native == source.native
            && (source.native || self.zoom == zoom)
            && self.focus_offset == Some(offset)
        {
            return false;
        }
        self.native = source.native;
        if !self.native {
            self.zoom = zoom;
        }
        // Resolve against this viewport's current dimensions and DPI in canvas.
        // On entry to 100% its last drawn rectangle can still be Fit-sized.
        self.focus_offset = Some(offset);
        true
    }
    pub(crate) fn native_focus_smoke(&mut self) {
        self.native = true;
        self.focus_offset = Some(vec2(0.1, -0.1));
    }

    pub(crate) fn compare_loupe(&self) -> bool {
        self.loupe && self.split_loupe
    }
    pub(crate) fn inherit_panels(&mut self, old: &mut State) {
        self.proof = std::mem::take(&mut old.proof);
        self.layout = std::mem::take(&mut old.layout);
        self.view = std::mem::take(&mut old.view);
        self.view_key = std::mem::take(&mut old.view_key);
        self.loupe = self.view.compare && old.loupe;
        self.initialized = old.initialized;
        self.compact = old.compact;
        self.filmstrip_before_resize = old.filmstrip_before_resize;
        self.split_loupe = old.split_loupe;
        self.preview = old.preview;
        self.focus_strength = old.focus_strength;
        self.basic = old.basic;
        self.previous_global = old.previous_global;
        self.precision = old.precision;
        self.tab = old.tab;
        self.advanced_ui = std::mem::take(&mut old.advanced_ui);
        self.advanced_ui.eyes.clear();
        self.advanced_ui.stop();
    }
    fn white_sample(&mut self, sample: crate::precision::Sample, commit: bool, stay: bool) {
        self.wb_hover = Some(sample.rgb);
        if commit {
            self.picked = Some(sample);
            if sample.balance.is_some() && !stay {
                self.picker = false;
            }
        }
    }
    fn toggle_sampler(&mut self) {
        self.sampler = !self.sampler;
        self.ruler.clear();
        self.loupe = false;
        self.picker = false;
        self.advanced_ui.stop();
    }
    fn toggle_loupe(&mut self) {
        self.ruler.clear();
        self.loupe = !self.loupe;
        self.advanced_ui.stop();
        self.picker = false;
        self.sampler = false;
        if self.loupe {
            self.native = false;
            self.zoom = 1.;
            self.pan = Vec2::ZERO;
            self.focus_offset = Some(Vec2::ZERO);
        }
    }
    fn toggle_ruler(&mut self) {
        self.sampler = false;
        self.loupe = false;
        self.picker = false;
        self.advanced_ui.stop();
        self.ruler.toggle();
    }
    pub(crate) fn mask_gesture(&self) -> Option<u64> {
        (self.mask_drag_start.is_some() && self.advanced_ui.mask_drag_active())
            .then_some(self.mask_drag_serial)
    }

    // Keep the previous recipe off both history stacks until release. A
    // cancelled or zero-distance drag must preserve Redo and the oldest Undo.
    fn finish_edit_frame(&mut self, previous: Recipe, recipe: &Recipe, held: bool) -> bool {
        let changed = previous != *recipe;
        if held && self.advanced_ui.mask_drag_active() {
            if self.mask_drag_start.is_none() && changed {
                self.mask_drag_serial = self.mask_drag_serial.wrapping_add(1);
                self.mask_drag_start = Some(Box::new(previous));
                self.dragging = true;
            }
            return changed;
        }
        let mut committed_mask = false;
        if let Some(start) = self.mask_drag_start.take() {
            self.dragging = false;
            if *start != *recipe {
                self.record(*start, false);
                committed_mask = true;
            }
        } else if changed {
            self.record(previous, held);
        } else if !held {
            self.dragging = false;
        }
        changed || committed_mask
    }

    fn cancel_interrupted_mask_drag(&mut self, ctx: &egui::Context, recipe: &mut Recipe) {
        if self.advanced_ui.mask_drag_active()
            && ctx.input(|i| {
                !i.focused
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Touch {
                                phase: egui::TouchPhase::Cancel,
                                ..
                            }
                        )
                    })
            })
        {
            self.cancel_mask_drag(recipe);
            self.touch_start = None;
        }
    }

    fn cancel_mask_drag(&mut self, recipe: &mut Recipe) -> bool {
        if !self.advanced_ui.mask_drag_active() {
            return false;
        }
        if !self.advanced_ui.rollback_gradient(recipe) {
            // A brush may already have simplified older points to fit the
            // component. Restore the complete starting recipe on cancellation.
            if let Some(start) = self.mask_drag_start.take() {
                *recipe = *start;
            }
            self.advanced_ui.cancel_drag();
        }
        self.mask_drag_start = None;
        self.dragging = false;
        true
    }

    pub(crate) fn record(&mut self, previous: Recipe, held: bool) {
        if !self.dragging {
            if self.undo.len() == 100 {
                self.undo.remove(0);
            }
            self.undo.push(previous);
            self.redo.clear();
            develop::trim_live_history(&mut self.undo, &mut self.redo, false);
        }
        self.dragging = held;
    }

    pub(crate) fn step(&mut self, recipe: &mut Recipe, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(next) = from.pop() {
            to.push(std::mem::replace(recipe, next));
            develop::trim_live_history(&mut self.undo, &mut self.redo, !redo);
            self.dragging = false;
        }
    }
    pub(crate) fn jump_history(&mut self, recipe: &mut Recipe, redo: bool, steps: usize) -> bool {
        let available = if redo { self.redo.len() } else { self.undo.len() };
        if steps == 0 || steps > available { return false; }
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        for _ in 0..steps {
            let next = from.pop().expect("history length checked");
            to.push(std::mem::replace(recipe, next));
        }
        develop::trim_live_history(&mut self.undo, &mut self.redo, !redo);
        self.dragging = false;
        true
    }
    pub(crate) fn apply_history_jump(&mut self, recipe: &mut Recipe, frame_changed: bool) -> bool {
        let pending = self.history_jump.take();
        !frame_changed && !self.advanced_ui.mask_drag_active() && self.mask_drag_start.is_none()
            && pending.is_some_and(|(redo, steps)| self.jump_history(recipe, redo, steps))
    }

    fn fit(&mut self) {
        self.loupe = false;
        self.native = false;
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.focus_offset = Some(Vec2::ZERO);
    }

    fn magnify(&mut self, factor: f32, anchor: Vec2) {
        self.native = false;
        let old = self.zoom.max(1.);
        self.zoom = (old * factor).clamp(1., 16.);
        self.pan = anchor + (self.pan - anchor) * (self.zoom / old);
        if self.zoom == 1. {
            self.fit();
        }
    }

    pub fn toggle_native(&mut self) {
        self.loupe = false;
        if self.native {
            self.fit()
        } else {
            self.native = true;
        }
    }

    fn canvas(&mut self, ui: &mut Ui, view: Canvas<'_>) -> Option<[u32; 4]> {
        let Canvas {
            texture,
            dims,
            grid,
            detail,
            recipe,
            source,
            original,
            loupe_size,
            before,
        } = view;
        let drawing = self.advanced_ui.drawing() && self.advanced_ui.eyes.target.is_none();
        let pointer_tool =
            self.picker || self.sampler || self.loupe || drawing || self.ruler.active;
        self.hover = None;
        self.wb_hover = None;
        let (r, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if !r.is_positive() {
            return None;
        }
        let touch = crate::touch::gesture(ui, r, "editor");
        // The hand owns the whole gesture, including release if Space comes up first.
        let space =
            !ui.ctx().wants_keyboard_input() && ui.input(|i| i.focused && i.key_down(Key::Space));
        let pressed = ui.input(|i| i.pointer.any_pressed());
        if pressed || !ui.input(|i| i.focused) {
            self.hand_drag = response.is_pointer_button_down_on()
                && (space || ui.input(|i| i.pointer.middle_down()));
        }
        let hand = self.hand_drag || (space && !response.dragged());
        if !ui.input(|i| i.pointer.any_down()) {
            self.hand_drag = false;
        }
        let blocked = hand || touch.multi;
        // A second finger can land one frame after a brush stroke began.
        if touch.multi {
            if let Some(start) = self.touch_start.take() {
                *recipe = *start;
                self.advanced_ui.cancel_drag();
            }
            if self.ruler.active {
                self.ruler.clear();
                self.ruler.toggle();
            }
        } else if !hand && drawing && touch.single && ui.input(|i| i.pointer.primary_pressed()) {
            self.touch_start = Some(Box::new(recipe.clone()));
        } else if !touch.single || !drawing {
            self.touch_start = None;
        }
        let anchor = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .unwrap_or(r.center())
            - r.center();
        let ppp = ui.ctx().pixels_per_point();
        let full = if dims.contains(&0) {
            texture.size_vec2()
        } else {
            vec2(dims[0] as f32, dims[1] as f32)
        };
        let fit = (r.width() / full.x).min(r.height() / full.y);
        if let Some(offset) = self.focus_offset {
            let extent = if self.native {
                full / ppp
            } else {
                full * fit * self.zoom.max(1.)
            };
            let range = (extent - r.size()).max(Vec2::ZERO) * 0.5;
            self.pan = (offset * extent).clamp(-range, range);
        }
        let mut moved = false;
        if !blocked && !pointer_tool && response.double_clicked() {
            self.toggle_native();
        }
        if self.native {
            let next = 1. / (fit * ppp);
            if !blocked && !pointer_tool && response.double_clicked() {
                self.pan = anchor + (self.pan - anchor) * (next / self.zoom.max(1.));
                moved = true;
            }
            self.zoom = next;
        }
        if !touch.multi || !self.native {
            self.native_pinch_delta = 0.;
        }
        if let Some(p) = touch.pinch {
            moved = true;
            let factor = (1. + self.native_pinch_delta) * p.factor;
            // Small changes in finger separation are normal while translating.
            // Keep the native detail tile until a deliberate pinch changes scale.
            if self.native && (factor - 1.).abs() < 0.015 {
                self.native_pinch_delta = factor - 1.;
                self.pan += p.delta;
            } else {
                let old = self.zoom.max(1.);
                self.zoom = (old * factor).clamp(1., 16.);
                self.pan = p.pan(r.center(), self.pan, self.zoom / old);
                self.native = false;
            }
        } else if !touch.multi && response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0. {
                self.magnify((scroll * 0.004).exp(), anchor);
                moved = true;
            }
        }
        let adjusting =
            self.quick
                .gesture(ui, &response, recipe, blocked || pointer_tool || before);
        if !touch.multi && (hand || !pointer_tool) && !adjusting && response.dragged() {
            self.pan += response.drag_delta();
            moved |= response.drag_delta() != Vec2::ZERO;
        }
        if hand || (self.zoom > 1. && !pointer_tool) {
            response
                .clone()
                .on_hover_and_drag_cursor(if response.dragged() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
        } else if pointer_tool {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::Crosshair);
        }
        let size = if self.native {
            full / ppp
        } else {
            full * fit * self.zoom.max(1.)
        };
        let range = (size - r.size()).max(Vec2::ZERO) * 0.5;
        self.pan = self.pan.clamp(-range, range);
        if moved || self.focus_offset.is_none() {
            self.focus_offset = Some(self.pan / size);
        }
        let mut origin = r.center() + self.pan - size * 0.5;
        if self.native {
            origin.x = (origin.x * ppp).round() / ppp;
            origin.y = (origin.y * ppp).round() / ppp;
        }
        let painter = ui.painter_at(r);
        let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        painter.image(
            texture.id(),
            Rect::from_min_size(origin, size),
            uv,
            C::WHITE,
        );
        let image_rect = Rect::from_min_size(origin, size);
        self.sample_rect = Some(image_rect);
        self.canvas_bounds = Some(r);
        if !blocked
            && let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos())
                .filter(|p| image_rect.contains(*p) && r.contains(*p))
        {
            let at = (pos - origin) / size;
            self.hover = Some([at.x, at.y]);
            if self.sampler && response.clicked() {
                self.sample_at = self.hover;
            }
            if self.loupe && (response.is_pointer_button_down_on() || response.clicked()) {
                self.center = self.hover;
            }
        }
        let tools = |s: &mut Self, recipe: &mut Recipe, ui: &Ui| {
            if blocked || (!s.picker && !s.ruler.active) {
                return;
            }
            let Some(src) = original else { return };
            let options = s.precision.unwrap_or_default();
            let view = crate::precision::View {
                image: image_rect,
                bounds: r,
                src,
                recipe: recipe.clone(),
                options,
            };
            if s.picker {
                if let Some([x, y]) = s.hover {
                    let sample = view.paint(ui, vec2(x, y), true);
                    let commit = response.clicked_by(egui::PointerButton::Primary)
                        || response.drag_stopped_by(egui::PointerButton::Primary);
                    s.white_sample(sample, commit, options.stay);
                }
            } else {
                s.ruler.show(
                    ui,
                    &response,
                    image_rect,
                    &mut recipe.angle,
                    dims,
                    Some(&view),
                );
            }
        };
        let scroll = |s: &mut Self, ui: &Ui| {
            if crate::panning::bars(ui, response.id, r, size, &mut s.pan, range) {
                s.focus_offset = Some(s.pan / size);
            }
        };
        let guide = guide_style(ui.ctx());
        // A two-tone alignment grid stays visible over shadows and highlights in either theme.
        let overlay = || {
            if !grid {
                return;
            }
            let area = Rect::from_min_size(origin, size).intersect(r);
            if !area.is_positive() {
                return;
            }
            crate::crop::draw_guides(
                &painter.with_clip_rect(area),
                Rect::from_min_size(origin, size),
                guide,
            );
        };
        if !self.native || dims.contains(&0) || self.loupe {
            overlay();
            tools(self, recipe, ui);
            if drawing && !blocked {
                crate::advanced::canvas(
                    ui,
                    &response,
                    image_rect,
                    recipe,
                    &mut self.advanced_ui,
                    source,
                    original,
                );
            }
            scroll(self, ui);
            if !self.loupe || dims.contains(&0) || hand {
                return None;
            }
            let [u, v] = self.center.unwrap_or([0.5; 2]);
            let power = if self.split_loupe {
                1
            } else {
                1u32 << self.power.min(2)
            };
            let edge = (loupe_size as f32)
                .min(r.width().min(r.height()) - 10.)
                .max(4.);
            let count = (edge * ppp / power as f32).round().clamp(1., 2048.) as u32;
            let (x, w) = loupe_axis(u, dims[0], count);
            let (y, h) = loupe_axis(v, dims[1], count);
            let region = [x, y, w, h];
            let extent = vec2(w as f32, h as f32) * power as f32 / ppp;
            let margin = (extent * 0.5).min(r.size() * 0.5);
            let target = (origin + vec2(u, v) * size).clamp(r.min + margin, r.max - margin);
            let dst = Rect::from_center_size(target, extent);
            let tile = detail.filter(|(bounds, _)| *bounds == region);
            if let Some((_, tile)) = tile {
                painter.image(tile.id(), dst, uv, C::WHITE);
            } else {
                let crop = Rect::from_min_size(
                    (vec2(x as f32, y as f32) / full).to_pos2(),
                    vec2(w as f32, h as f32) / full,
                );
                painter.image(texture.id(), dst, crop, C::WHITE);
            }
            painter.rect_stroke(
                dst.expand(1.),
                3.,
                (3_f32, C::BLACK),
                egui::StrokeKind::Outside,
            );
            painter.rect_stroke(dst, 2., (1_f32, C::WHITE), egui::StrokeKind::Outside);
            let caption = format!(
                "{}%   ·   {}",
                power * 100,
                if tile.is_some() {
                    if self.split_loupe && !before {
                        painter.vline(dst.center().x, dst.y_range(), (1., C::WHITE));
                        "Before | After"
                    } else {
                        "Native"
                    }
                } else {
                    "Loading…"
                }
            );
            let text = painter.layout_no_wrap(caption, egui::FontId::proportional(11.), C::WHITE);
            let at = dst.min + vec2(6., 5.);
            painter.rect_filled(
                Rect::from_min_size(at, text.size()).expand(4.),
                2.,
                C::from_black_alpha(200),
            );
            painter.galley(at, text, C::WHITE);
            return Some(region);
        }
        let top = (r.min - origin) * ppp;
        let bottom = (r.max - origin) * ppp;
        let (x, w) = tile_axis(top.x, bottom.x, dims[0]);
        let (y, h) = tile_axis(top.y, bottom.y, dims[1]);
        let region = [x, y, w, h];
        let caption = if let Some((_, tile)) = detail.filter(|(bounds, _)| *bounds == region) {
            let start = origin + vec2(x as f32, y as f32) / ppp;
            painter.image(
                tile.id(),
                Rect::from_min_size(start, vec2(w as f32, h as f32) / ppp),
                uv,
                C::WHITE,
            );
            if top.x.max(0.) + 2048. < bottom.x.min(full.x)
                || top.y.max(0.) + 2048. < bottom.y.min(full.y)
            {
                "100%   ·   Native center   /   Preview edges"
            } else {
                "100%   ·   Native detail"
            }
        } else {
            "100%   ·   Loading detail…"
        };
        overlay();
        let label =
            painter.layout_no_wrap(caption.into(), egui::FontId::proportional(12.), crate::fg());
        let at = r.left_bottom() + vec2(12., -28.);
        painter.rect_filled(
            Rect::from_min_size(at, label.size()).expand(5.),
            4.,
            crate::panel(),
        );
        painter.galley(at, label, crate::fg());
        if drawing && !blocked {
            crate::advanced::canvas(
                ui,
                &response,
                image_rect,
                recipe,
                &mut self.advanced_ui,
                source,
                original,
            );
        }
        tools(self, recipe, ui);
        scroll(self, ui);
        Some(region)
    }
}

// A quick chord can release Shift before the next frame. The key-down
// event still carries the modifiers that were active at the press.
fn plain_tool_key(events: &[egui::Event], target: egui::Key) -> bool {
    events.iter().any(|e|matches!(e,egui::Event::Key{key,modifiers,pressed:true,repeat:false,..} if *key==target && modifiers.is_none()))
}

#[test]
fn range_shortcuts_do_not_also_toggle_clipping_or_corrections() {
    for key in [egui::Key::J, egui::Key::Q] {
        let press = |modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        assert!(!plain_tool_key(&[press(egui::Modifiers::SHIFT)], key));
        assert!(plain_tool_key(&[press(egui::Modifiers::NONE)], key));
    }
}

fn loupe_axis(at: f32, length: u32, count: u32) -> (u32, u32) {
    let n = count.min(length);
    let start = ((at * length as f32).round() as u32)
        .saturating_sub(n / 2)
        .min(length - n);
    (start, n)
}

fn tile_axis(low: f32, high: f32, length: u32) -> (u32, u32) {
    let start = (low.floor() as u32).min(length.saturating_sub(1));
    let end = (high.ceil() as u32).min(length).max(start + 1);
    let extent = end - start;
    let count = extent.min(2048);
    (start + (extent - count) / 2, count)
}

fn reset_value(label: &str) -> f32 {
    match label {
        "Radius" => Recipe::default().radius,
        "Detail" => Recipe::default().detail,
        _ => 0.,
    }
}
fn diagnostic(label: &str) -> Option<Diagnostic> {
    Some(match label {
        "Whites" | "Highlights" | "Exposure" => Diagnostic::Whites,
        "Shadows" | "Blacks" => Diagnostic::Blacks,
        "Amount" => Diagnostic::Gray,
        "Radius" | "Detail" => Diagnostic::Edges,
        "Masking" => Diagnostic::Masking,
        _ => return None,
    })
}
// egui's pointer click count is shared across widgets. A quick move from
// another button or panel to this track must not reset its adjustment.
pub(crate) fn slider_reset(ui: &Ui, hit: &egui::Response, label: &str) -> bool {
    let primary = egui::PointerButton::Primary;
    if !ui.is_enabled()
        || !hit.contains_pointer()
        || !ui.input(|i| i.pointer.button_clicked(primary))
    {
        return false;
    }
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
        return false;
    };
    let (time, double) = ui.input(|i| (i.time, i.pointer.button_double_clicked(primary)));
    let last = egui::Id::new(("last-slider-click", ui.ctx().viewport_id()));
    let widget = hit.id.with(label);
    ui.ctx().data_mut(|data| {
        let prior = data.get_temp::<(egui::Id, egui::Pos2, f64)>(last);
        data.insert_temp(last, (widget, pos, time));
        double
            && prior
                .is_some_and(|(id, at, t)| id == widget && at.distance(pos) < 8. && time - t < 0.5)
    })
}
// Keep reset scoped to the slider track: Home in a numeric text editor must
// retain its normal cursor movement, and unfocused controls must not react.
pub(crate) fn slider_key_reset(ui: &Ui, hit: &egui::Response) -> bool {
    ui.is_enabled()
        && hit.has_focus()
        && ui.input(|i| i.modifiers.is_none())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Home))
}
fn slider(ui: &mut Ui, label: &str, value: &mut f32, min: f32, max: f32, step: f64, compact: bool) {
    ui.scope(|ui| {
        let touch = ui.spacing().interact_size.y >= 30.;
        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().button_padding.y = 0.;
        if !touch {
            let font = egui::TextStyle::Small.resolve(ui.style());
            ui.style_mut().override_font_id = Some(font);
            ui.spacing_mut().interact_size.y = 18.;
        }
    let number = |ui: &mut Ui, value: &mut f32| {
        ui.add_sized(
            [51., 18.],
            egui::DragValue::new(value)
                .speed(step)
                .range(min..=max)
                .fixed_decimals(if step < 1. { 2 } else { 0 }),
        );
    };
    let title = |ui: &mut Ui, value: &mut f32| {
        let hit = ui
            .add_sized(
                [85., 18.],
                egui::Label::new(label)
                    .halign(Align::Min)
                    .sense(Sense::click()),
            )
            .on_hover_text("Double-click the name to reset");
        if slider_reset(ui, &hit, label) {
            *value = reset_value(label);
        }
    };
    if !compact {
        ui.horizontal(|ui| {
            title(ui, value);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| number(ui, value));
        });
    }
    if !touch && !compact {
        if let Some(font) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
            font.size = 12.;
        }
    }
    ui.spacing_mut().interact_size.y = if touch { 34. } else if compact { 18. } else { 12. };
    ui.horizontal(|ui| {
        if compact {
            title(ui, value);
        }
        ui.spacing_mut().slider_width =
            (ui.available_width() - if compact { 58. } else { 0. }).max(60.);
        let response = ui.add(
            egui::Slider::new(value, min..=max)
                // Imported and automatic edits can be more precise than a UI step.
                // Always-clamping sliders also round on an idle repaint.
                .clamping(egui::SliderClamping::Edits)
                .step_by(step)
                .trailing_fill(false)
                .show_value(false),
        );
        paint_slider_track(ui, &response, *value, min, max, label);
        if slider_reset(ui, &response, label) || slider_key_reset(ui, &response) {
            *value = reset_value(label);
        }
        let help = if let Some(mode) = diagnostic(label) {
            if response.is_pointer_button_down_on() && ui.input(|i| i.modifiers.alt) {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("camera-alt"), mode));
            }
            "Double-click or press Home on the focused slider to reset  ·  Alt / Option-drag for a diagnostic view"
        } else {
            "Double-click or press Home on the focused slider to reset"
        };
        if !response.is_pointer_button_down_on() {
            response.clone().on_hover_text(help);
        }
        response
            .widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*value), label));

        if compact {
            number(ui, value);
        }
    });
    });
}

fn slider_stops(label: &str, dark: bool) -> &'static [(f32, C)] {
    const TONAL_DARK: [(f32, C); 2] = [(0., C::from_gray(62)), (1., C::from_gray(240))];
    const TONAL_LIGHT: [(f32, C); 2] = [(0., C::from_gray(48)), (1., C::from_gray(250))];
    const TEMP: [(f32, C); 2] = [(0., C::from_rgb(62, 129, 235)), (1., C::from_rgb(250, 210, 63))];
    const TINT: [(f32, C); 2] = [(0., C::from_rgb(69, 184, 96)), (1., C::from_rgb(220, 79, 205))];
    const HUE: [(f32, C); 7] = [
        (0., C::from_rgb(230, 52, 52)), (0.17, C::from_rgb(235, 211, 52)),
        (0.33, C::from_rgb(57, 198, 76)), (0.5, C::from_rgb(59, 206, 210)),
        (0.67, C::from_rgb(65, 103, 232)), (0.83, C::from_rgb(207, 72, 222)),
        (1., C::from_rgb(230, 52, 52)),
    ];
    const SAT: [(f32, C); 5] = [
        (0., C::from_gray(125)), (0.3, C::from_rgb(164, 129, 119)),
        (0.55, C::from_rgb(212, 151, 70)), (0.78, C::from_rgb(78, 177, 139)),
        (1., C::from_rgb(120, 110, 228)),
    ];
    match label {
        "Temperature" => &TEMP,
        "Tint" => &TINT,
        "Hue" => &HUE,
        "Vibrance" | "Saturation" => &SAT,
        _ if dark => &TONAL_DARK,
        _ => &TONAL_LIGHT,
    }
}

pub(crate) fn paint_slider_track(ui: &Ui, response: &egui::Response, value: f32, min: f32, max: f32, label: &str) {
    if !ui.is_rect_visible(response.rect) || !ui.is_enabled() { return; }
    let rect = response.rect;
    let rail = rect.shrink2(vec2(rect.height() / 2., 0.));
    let painter = ui.painter();
    painter.rect_filled(rect, 0., crate::panel());
    let y = rail.center().y;
    if !ui.visuals().dark_mode {
        painter.rect_filled(Rect::from_min_max(egui::pos2(rail.left(), y - 2.5), egui::pos2(rail.right(), y + 2.5)), 0., C::from_gray(100));
    }
    let mut mesh = egui::Mesh::default();
    for (i, &(at, color)) in slider_stops(label, ui.visuals().dark_mode).iter().enumerate() {
        let x = egui::lerp(rail.x_range(), at);
        mesh.colored_vertex(egui::pos2(x, y - 1.5), color);
        mesh.colored_vertex(egui::pos2(x, y + 1.5), color);
        if i > 0 {
            let j = (i * 2) as u32;
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j + 1, j);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    let x = egui::remap_clamp(value, min..=max, rail.x_range());
    let fill = if response.hovered() || response.has_focus() || response.dragged() { crate::accent() } else { crate::fg() };
    painter.add(egui::Shape::convex_polygon(
        vec![egui::pos2(x, y - 5.), egui::pos2(x - 5., y + 5.), egui::pos2(x + 5., y + 5.)],
        fill, (1., crate::bg()),
    ));
}

const PANELS: [&str; 5] = ["Light", "Color", "Geometry", "Optics", "Detail"];
fn reset_group(r: Recipe, index: usize) -> Recipe {
    let mut groups = [false; 6];
    groups[index] = true;
    let mut reset = r.clone().merge(Recipe::default(), groups);
    // These are shared processing policies or camera calibration, not panel sliders.
    // Resetting one panel must not silently change the rendering of other panels.
    reset.process18 = r.process18;
    reset.soft_tone = r.soft_tone;
    reset.refined_detail = r.refined_detail;
    reset.display_chroma = r.display_chroma;
    reset.calibration = r.calibration;
    reset.camera_colour = r.camera_colour;
    reset
}

fn detail_inspection_controls(ui: &mut Ui, state: &mut State) -> egui::Response {
    if ui.selectable_label(state.native, "Inspect at 100%")
        .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), "Toggle native detail   Z"))
        .clicked() {
        state.toggle_native();
    }
    let loupe = ui.selectable_label(state.loupe, "Detail loupe")
        .on_hover_text(crate::hotkeys::tool_hint(ui.ctx(), "Inspect a movable magnified patch while viewing the full photo   L"));
    if loupe.clicked() { state.toggle_loupe(); }
    loupe
}
#[test]
fn detail_loupe_control_reuses_existing_inspection_without_changing_recipe() {
    use egui::{Event, Modifiers, PointerButton};
    let ctx = egui::Context::default();
    let mut state = State { native: true, picker: true, ..Default::default() };
    let recipe = Recipe { sharpening: 55., ..Default::default() };
    let original = recipe.clone();
    let undo = Recipe { exposure: -1., ..Default::default() };
    let redo = Recipe { exposure: 1., ..Default::default() };
    state.undo.push(undo.clone());
    state.redo.push(redo.clone());
    let mut at = egui::Pos2::ZERO;
    let mut states = Vec::new();
    for pressed in [None, Some(true), Some(false), Some(true), Some(false)] {
        let mut events = vec![Event::PointerMoved(at)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() });
        }
        let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 200.))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| { at = detail_inspection_controls(ui, &mut state).rect.center(); });
            });
        });
        assert!(!state.finish_edit_frame(original.clone(), &recipe, pressed == Some(true)));
        if pressed == Some(false) { states.push((state.loupe, state.native, state.picker)); }
    }
    assert_eq!(states, vec![(true, false, false), (false, false, false)]);
    assert_eq!(recipe, original);
    assert_eq!(state.undo, vec![undo]);
    assert_eq!(state.redo, vec![redo]);
}
#[test]
fn queued_history_jump_is_not_recorded_as_a_new_edit() {
    let mut state = State::default();
    let mut recipe = Recipe::default();
    for exposure in [1., 2., 3.] {
        state.record(recipe.clone(), false);
        recipe.exposure = exposure;
    }
    let previous = recipe.clone();
    state.history_jump = Some((false, 2));
    assert!(!state.finish_edit_frame(previous, &recipe, false));
    assert!(state.apply_history_jump(&mut recipe, false));
    assert_eq!(recipe.exposure, 1.);
    assert_eq!(state.redo.len(), 2);
    let previous = recipe.clone();
    assert!(!state.finish_edit_frame(previous, &recipe, false));
    assert_eq!(state.redo.len(), 2);
    state.history_jump = Some((true, 2));
    assert!(state.apply_history_jump(&mut recipe, false));
    assert_eq!(recipe.exposure, 3.);
}
#[test]
fn history_jump_is_cancelled_if_the_same_frame_changes_the_edit() {
    let mut state = State::default();
    let mut recipe = Recipe::default();
    state.record(recipe.clone(), false);
    recipe.exposure = 1.;
    state.history_jump = Some((false, 1));
    let previous = recipe.clone();
    recipe.contrast = 20.;
    let changed = state.finish_edit_frame(previous, &recipe, false);
    assert!(changed);
    assert!(!state.apply_history_jump(&mut recipe, changed));
    assert_eq!((recipe.exposure, recipe.contrast), (1., 20.));
    assert!(state.history_jump.is_none());
    assert_eq!(state.undo.len(), 2);
}
#[test]
fn history_jump_is_cancelled_when_mask_transaction_commits_without_final_delta() {
    let mut state = State::default();
    let start = Recipe::default();
    let recipe = Recipe { exposure: 1., ..start.clone() };
    state.mask_drag_start = Some(Box::new(start.clone()));
    state.history_jump = Some((false, 1));
    let mut current = recipe.clone();
    let changed = state.finish_edit_frame(recipe, &current, false);
    assert!(changed);
    assert!(!state.apply_history_jump(&mut current, changed));
    assert_eq!(current.exposure, 1.);
    assert_eq!(state.undo, vec![start]);
    let original_redo = Recipe { exposure: 2., ..Default::default() };
    state.redo.push(original_redo.clone());
    state.mask_drag_start = Some(Box::new(current.clone()));
    let changed = state.finish_edit_frame(current.clone(), &current, false);
    assert!(!changed);
    assert_eq!(state.redo, vec![original_redo]);
}
fn adjustments(ui: &mut Ui, r: &mut Recipe, index: usize, state: &mut State) {
    let show_all = !state.search.is_empty() || state.changed_only;
    ui.spacing_mut().item_spacing = vec2(5., 2.);
    let compact = state.compact || (index != 0 && index != 1 && ui.ctx().screen_rect().height() < 810.);
    let slider = |ui: &mut Ui, label: &str, v: &mut f32, min, max, step| {
        slider(ui, label, v, min, max, step, compact)
    };
    match index {
        0 => {
            state.view.sliders(ui, r, 0..6, compact, show_all);
        }
        1 => {
            state.view.sliders(ui, r, 6..10, compact, show_all);
        }
        4 => {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Sharpening");
                detail_inspection_controls(ui, state);
            });
            state.view.sliders(ui, r, 10..14, compact, show_all);
            ui.add_space(4.);
            ui.strong("Noise Reduction");
            state.view.sliders(ui, r, 14..16, compact, show_all);
        }
        3 => {
            ui.strong("Manual lens corrections");
            state.view.sliders(ui, r, 16..18, compact, show_all);
            ui.add_space(4.);
            ui.strong("Chromatic Aberration");
            state.view.sliders(ui, r, 18..20, compact, show_all);

        }
        _ => {
            ui.strong("Auto straighten");
            ui.horizontal_wrapped(|ui| {
                for (name, mode) in [
                    ("Level", Axis::Horizontal),
                    ("Vertical", Axis::Vertical),
                    ("Both", Axis::Both),
                ] {
                    if ui
                        .button(name)
                        .on_hover_text("Find strong lines and adjust the straighten angle")
                        .clicked()
                    {
                        state.auto_angle = Some(mode);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Crop tool   C").clicked() {
                    state.framing = Some(crate::crop::Workspace::new(
                        crate::crop::Mode::Crop,
                        r.clone(),
                    ));
                }
                if ui.button("Guided perspective").clicked() {
                    state.framing = Some(crate::crop::Workspace::new(
                        crate::crop::Mode::Guide,
                        r.clone(),
                    ));
                }
            });
            ui.strong("Perspective");
            state.view.sliders(ui, r, 20..22, compact, show_all);

            ui.add_space(4.);
            ui.strong("Crop & Straighten");
            if ui
                .selectable_label(state.ruler.active, "Straighten tool   A")
                .on_hover_text("Click two points or drag along an edge")
                .clicked()
            {
                state.toggle_ruler();
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Rotate left").clicked() {
                    r.turns = (r.turns + 3) % 4;
                }
                if ui.button("Rotate right").clicked() {
                    r.turns = (r.turns + 1) % 4;
                }
                ui.small(format!("{}°", u16::from(r.turns) * 90));
            });
            slider(ui, "Straighten", &mut r.angle, -45., 45., 0.1);
            let crop_changed = r.crop != [0.; 4];
            egui::CollapsingHeader::new(if crop_changed { "Trim edges (%) *" } else { "Trim edges (%)" })
                .id_salt("trim-edges")
                .default_open(crop_changed)
                .show(ui, |ui| {
                    for (i, label) in ["Left", "Top", "Right", "Bottom"].into_iter().enumerate() {
                        let limit = (98.99 - r.crop[(i + 2) % 4] * 100.).max(0.01);
                        let value = &mut r.crop[i];
                        let mut percent = *value * 100.;
                        slider(ui, label, &mut percent, 0., limit, 0.1);
                        if percent != *value * 100. {
                            *value = percent / 100.;
                        }
                    }
                });
            if ui.button("Reset crop and rotation").clicked() {
                r.crop = [0.; 4];
                r.turns = 0;
                r.angle = 0.;
            }
        }
    }
}

impl develop::Editor {
    fn history_panel(&mut self, ui: &mut Ui) {
        self.snapshot_controls(ui);
    }

    fn sync_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.sync_from.is_none(), "Current photo")
                .on_hover_text("Done applies selected settings to checked photos. Review again after changing the source.")
                .clicked()
            {
                self.sync_from = None;
            }
            if ui
                .add_enabled(
                    self.copied.is_some(),
                    egui::Button::new("Use copied settings").selected(self.sync_from.is_some()),
                )
                .clicked()
            {
                self.sync_from = self.copied.clone().map(Box::new);
            }
        });
        if self.sync_from.is_some() {
            ui.small("Using a frozen copy. Click Use copied settings again to refresh.");
        }
        self.sync.panel(
            ui,
            self.sync_from.as_deref().unwrap_or(&self.recipe),
            &self.others,
        );
    }
    fn recipe_menu(&mut self, ui: &mut Ui) {
        let response = ui
            .menu_button("    ", |ui| {
                self.preset_ui(ui);
                ui.separator();
                if ui.button("Load settings…").clicked() {
                    ui.close_menu();
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("FastBridge settings", &["json"])
                        .pick_file()
                    {
                        self.import_recipe(path);
                        self.before = false;
                    }
                }
                if ui.button("Save settings as…").clicked() {
                    ui.close_menu();
                    let stem = self.file.file_stem().unwrap_or_default().to_string_lossy();
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("FastBridge settings", &["json"])
                        .set_file_name(format!("{stem}.grainstride.json"))
                        .save_file()
                    {
                        self.export_recipe(path);
                    }
                }
            })
            .response
            .on_hover_text("Presets · Load or save settings");
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), "Presets")
        });
        let center = response.rect.center();
        let color = ui.style().interact(&response).fg_stroke.color;
        for x in [-5., 0., 5.] {
            for y in [-5., 0., 5.] {
                ui.painter().rect_filled(
                    Rect::from_center_size(center + vec2(x, y), vec2(3.6, 3.6)),
                    0.5,
                    color,
                );
            }
        }
    }

    fn clipping_buttons(&mut self, ui: &mut Ui) {
        let start = ui.next_widget_position();
        let width = ui.available_width();
        let height = if ui.available_height() < 390. {
            40.
        } else if ui.ctx().screen_rect().height() < 680. || ui.available_height() < 600. {
            57.
        } else {
            92.
        };
        self.hist.draw(ui, height);
        if let Some(shooting) = crate::quick_exif::shooting(ui.ctx(), "develop", &self.file) {
            let text = shooting.compact.join("  ·  ");
            if !text.is_empty() {
                let details = shooting.exposure.join("  ·  ");
                ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate()).on_hover_text(details);
            }
        }
        if self.texture.is_some() && !self.exporting && !self.output.visible() {
            histogram::edit(
                ui,
                Rect::from_min_size(start, vec2(width, height)),
                &mut self.recipe,
            );
        }
        let clipped = self.hist.clipped();
        for (i, label) in ["Shadow clipping", "Highlight clipping"].iter().enumerate() {
            let x = if i == 0 {
                start.x + 2.
            } else {
                start.x + width - 24.
            };
            let rect = Rect::from_min_size(egui::pos2(x, start.y + 2.), vec2(22., 20.));
            let hit = ui
                .interact(rect, ui.id().with(label), Sense::click())
                .on_hover_text(format!(
                    "{label}  ·  {:.2}%  ·  {} toggles both",
                    self.hist.clip_percentages()[i],
                    crate::hotkeys::hint(ui.ctx(), true, "J")
                ));
            hit.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox,
                    true,
                    self.clipping[i],
                    *label,
                )
            });
            if hit.clicked() {
                self.clipping[i] = !self.clipping[i];
            }
            let paint = ui.painter();
            let c = if i == 0 {
                C::from_rgb(60, 125, 255)
            } else {
                C::from_rgb(245, 67, 61)
            };
            let color = if self.clipping[i] {
                c
            } else if hit.hovered() {
                fg()
            } else {
                muted()
            };
            paint.rect_filled(rect, 2., panel());
            paint.rect_stroke(
                rect,
                2.,
                (if self.clipping[i] { 2_f32 } else { 1_f32 }, color),
                egui::StrokeKind::Inside,
            );
            let ctr = rect.center();
            paint.add(egui::Shape::convex_polygon(
                vec![ctr + vec2(-6., 4.), ctr + vec2(6., 4.), ctr + vec2(0., -5.)],
                if clipped[i] { color } else { C::TRANSPARENT },
                (1_f32, color),
            ));
        }
    }
    fn toggle_clipping(&mut self) {
        self.clipping = [!self.clipping.iter().all(|b| *b); 2];
    }
    fn toggle_loupe(&mut self) {
        self.state.toggle_loupe();
    }
    fn toggle_picker(&mut self) {
        self.state.ruler.clear();
        self.state.sampler = false;
        self.before = false;
        self.state.picker = !self.state.picker;
        self.state.wb_hover = None;
        if self.state.picker {
            self.state
                .precision
                .get_or_insert_with(crate::precision::Options::load);
        }
        self.state.advanced_ui.stop();
        self.state.loupe = false;
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        if let Some(review) = &mut self.single_paste {
            let action = review.show(
                ctx,
                &self.file,
                self.photo_id,
                &self.recipe,
                self.texture.as_ref(),
            );
            if !matches!(action, develop::batch::Decision::Pending) {
                self.single_paste = None;
                if let develop::batch::Decision::Apply(next) = action {
                    let previous = std::mem::replace(&mut self.recipe, *next);
                    self.sync_chart(&previous);
                    self.state.advanced_ui.eyes.clear();
                    self.before = false;
                    self.state.dragging = false;
                    self.state.record(previous, false);
                }
                ctx.request_repaint();
            }
            return false;
        }
        self.restore_pins();
        self.state.layout.load();
        let requested_width = views::consume(self, ctx);
        views::load_standalone_expansion(&mut self.state);
        if let Some(workspace) = self.state.framing.as_mut()
            && let Some(src) = self.original.as_ref()
        {
            self.region = None;
            let previous = self.recipe.clone();
            if workspace.ui(
                ctx,
                src,
                &self.versions,
                &mut self.recipe,
                self.named.baseline.as_deref(),
                &self.named.label,
            ) {
                self.state.framing = None;
                if previous != self.recipe {
                    self.state.dragging = false;
                    self.state.record(previous, false);
                    self.state.fit();
                    self.before = false;
                }
                ctx.request_repaint();
            }
            return false;
        }
        let mut close = false;
        let mut done = false;
        let mut export = false;
        let modal = self.output.visible();
        let ready = self.texture.is_some() && !self.exporting && !modal;
        let mut automatic = false;
        if !self.state.initialized
            && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("tools")
        {
            self.show_detail = true;
            self.toggle_loupe();
            self.clipping = [true; 2];
        }
        self.state
            .cancel_interrupted_mask_drag(ctx, &mut self.recipe);
        if self.state.advanced_ui.creating_mask() && !modal {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                self.state.advanced_ui.dismiss_mask_picker();
            }
        } else if !ctx.wants_keyboard_input() && !self.exporting && !modal {
            let popup_open = ctx.memory(|m| m.any_popup_open());
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) && !popup_open {
                    if self.state.advanced_ui.eyes.target.is_some() {
                        self.state.advanced_ui.eyes.clear();
                    } else if self.state.cancel_mask_drag(&mut self.recipe) {
                    } else if self.state.quick.escape(&mut self.recipe) {
                    } else if self.state.picker
                        || self.state.sampler
                        || self.state.loupe
                        || self.state.ruler.active
                        || self.state.advanced_ui.drawing()
                    {
                        self.state.ruler.clear();
                        self.state.picker = false;
                        self.state.sampler = false;
                        self.state.loupe = false;
                        self.state.advanced_ui.stop();
                    } else {
                        if self.named.branch.is_some() && !self.named.separate {
                            close = true;
                        } else {
                            self.request_leave();
                            ctx.request_repaint();
                        }
                    }
                }
                if i.modifiers.command {
                    if i.key_pressed(Key::F) {
                        self.state.find_tool = true;
                        self.state.tab = 0;
                        self.state.changed_only = false;
                    }
                    if i.key_pressed(Key::Z) || i.key_pressed(Key::Y) {
                        if !self.state.cancel_mask_drag(&mut self.recipe) {
                            self.state
                                .step(&mut self.recipe, i.modifiers.shift || i.key_pressed(Key::Y));
                        }
                        self.before = false;
                    }
                    if i.key_pressed(Key::S) {
                        export = ready;
                    }
                    if i.key_pressed(Key::Num1) {
                        self.state.loupe = false;
                        self.state.native = true;
                    }
                    if i.key_pressed(Key::Num0) {
                        self.state.fit();
                    }
                } else if i.key_pressed(Key::D) {
                    self.state.quick.surround = (self.state.quick.surround + 1) % 4;
                } else if i.modifiers.shift && i.key_pressed(Key::F) {
                    self.state.preview = if matches!(self.state.preview, Diagnostic::Focus(_)) {
                        Diagnostic::Normal
                    } else {
                        Diagnostic::Focus(self.state.focus_strength)
                    };
                    self.state.channels = false;
                } else if i.key_pressed(Key::Backslash) || i.key_pressed(Key::P) {
                    self.before = !self.before;
                } else if i.key_pressed(Key::Z) {
                    self.state.toggle_native();
                } else if i.key_pressed(Key::G) {
                    self.show_grid = !self.show_grid;
                } else if plain_tool_key(&i.events, Key::J) {
                    self.toggle_clipping();
                } else if i.key_pressed(Key::A) {
                    self.state.toggle_ruler();
                    self.before = false;
                } else if ready && i.modifiers.shift && i.key_pressed(Key::W) {
                    self.roll.command = Some(10);
                } else if ready && plain_tool_key(&i.events, Key::Q) {
                    self.roll.command = Some(11);
                } else if i.key_pressed(Key::C) && ready {
                    self.state.framing = Some(crate::crop::Workspace::new(
                        crate::crop::Mode::Crop,
                        self.recipe.clone(),
                    ));
                } else if i.key_pressed(Key::W) {
                    self.toggle_picker();
                } else if i.key_pressed(Key::L) {
                    self.toggle_loupe();
                } else if i.key_pressed(Key::Enter) && !self.state.ruler.active {
                    done = ready;
                }
                if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                    self.state.magnify(1.25, Vec2::ZERO);
                } else if i.key_pressed(Key::Minus) {
                    self.state.magnify(0.8, Vec2::ZERO);
                }
            });
        }
        let raw = decode::raw(&self.file);
        let frame = egui::Frame::NONE.fill(crate::panel()).inner_margin(10.);

        done |= std::mem::take(&mut self.roll.done);
        close |= std::mem::take(&mut self.roll.close);
        export |= std::mem::take(&mut self.roll.export);
        let previous = self.recipe.clone();
        let was_version = self.named.branch.is_some();
        if ready
            && !ctx.wants_keyboard_input()
            && self.state.framing.is_none()
            && !ctx.memory(|m| m.any_popup_open())
            && let Some((key, mods)) = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key: key @ (Key::K | Key::M | Key::R | Key::J | Key::Q),
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if !modifiers.command
                        && !modifiers.ctrl
                        && !i.pointer.any_down()
                        && (!matches!(key, Key::J | Key::Q)
                            || (modifiers.shift && !modifiers.alt)) =>
                    {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
            })
            && (self.state.local_section() == Some(4)
                || (!mods.alt && (!mods.shift || matches!(key, Key::M | Key::J | Key::Q))))
        {
            if self.state.local_section() != Some(4) {
                self.state.activate_tool(10);
                self.state.local_snapshot = Some(crate::advanced::LocalSnapshot::new(
                    4,
                    &self.recipe.advanced,
                ));
            }
            self.before = false;
            self.state.jump = true;
            self.state
                .advanced_ui
                .mask_shortcut(&mut self.recipe.advanced, key, mods);
        }
        if self.roll.command == Some(8) {
            self.roll.command = None;
            automatic = ready;
        }
        self.chrome(ctx);
        let panel = egui::SidePanel::right(egui::Id::new(("raw_edit", ctx.viewport_id())))
            .default_width(318.);
        let panel = if let Some(width) = requested_width {
            panel.exact_width(width.min((ctx.screen_rect().width() * 0.5).max(285.)))
        } else {
            panel.width_range(285.0..=475.)
        };
        let controls = panel.frame(frame).show(ctx, |ui| {
            self.edit_panel(ui, ready, raw, &mut automatic);
        });
        self.state.view.width = controls.response.rect.width().round().clamp(285., 475.) as u16;
        if automatic {
            self.auto_tone();
        }
        if self.state.framing.is_some() {
            self.state.ruler.clear();
            self.state.picker = false;
            self.state.sampler = false;
            self.state.loupe = false;
            self.state.advanced_ui.stop();
            ctx.request_repaint();
        }
        if let Some(axis) = self.state.auto_angle.take() {
            self.state.ruler.clear();
            self.straighten(axis);
        }
        if self.state.tab != 3 {
            self.state.advanced_ui.stop();
        }
        if self.recipe.turns != previous.turns {
            self.state.ruler.clear();
        }
        if self.state.advanced_ui.drawing() {
            self.state.ruler.clear();
            self.state.loupe = false;
            self.state.picker = false;
            self.state.sampler = false;
        }
        let diagnostic = ctx.data_mut(|d| {
            let id = egui::Id::new("camera-alt");
            let mode = d.get_temp::<Diagnostic>(id);
            d.remove::<Diagnostic>(id);
            mode
        });
        let alt_range = self.alt_preview && ctx.input(|i| i.modifiers.alt);
        let range = ctx.data_mut(|d| {
            let temporary = d.remove_temp::<u8>(egui::Id::new("mixer-range"));
            d.remove_temp::<u8>(egui::Id::new("point-range"))
                .or(temporary.filter(|_| alt_range))
        });
        self.diagnostic = if !self.before
            && let Some(i) = range
        {
            Diagnostic::PointRange(i)
        } else if self.state.tab == 3 && self.state.advanced_ui.dust() && !self.before {
            Diagnostic::Dust(self.state.advanced_ui.sensitivity.unwrap_or(50))
        } else if self.state.channels && !self.before {
            Diagnostic::Whites
        } else if self.before {
            Diagnostic::Normal
        } else if self.alt_preview {
            diagnostic
                .or(self.state.second_alt.take())
                .unwrap_or(self.state.preview)
        } else {
            self.state.preview
        };
        if self.before
            || self.output.visible()
            || self.state.framing.is_some()
            || self.recipe != previous
            || export
            || done
            || close
        {
            self.state.advanced_ui.eyes.clear();
        }
        self.show_reference(ctx);
        egui::CentralPanel::default()
            .frame(frame.fill(crate::bg()).inner_margin(18.))
            .show(ctx, |ui| {
                if self.before || (self.state.compare_loupe() && self.named.baseline.is_some()) {
                    ui.label(format!("Before · {}", self.named.label));
                }
                let eye = self
                    .eye_frame
                    .as_ref()
                    .filter(|f| Some(f.target) == self.state.advanced_ui.eyes.target);
                if let Some(t) = eye.map(|f| &f.texture).or(self.texture.as_ref()) {
                    let framing = (self.state.pan, self.state.zoom, self.state.focus_offset);
                    self.region = self.state.canvas(
                        ui,
                        Canvas {
                            texture: t,
                            dims: eye.map_or(self.dimensions, |f| f.dims),
                            grid: self.show_grid,
                            detail: eye.map_or_else(|| self.detail.as_ref(), |f| f.detail.as_ref()),
                            recipe: &mut self.recipe,
                            source: self.source,
                            original: self.original.as_deref(),
                            loupe_size: self.loupe_size,
                            before: self.before,
                        },
                    );
                    if eye.is_some()
                        && self.state.advanced_ui.eyes.target == Some(eyes::Target::Basic(2))
                    {
                        (self.state.pan, self.state.zoom, self.state.focus_offset) = framing;
                    }
                    self.state.advanced_ui.eyes.banner(ui, eye.is_some());
                    if self.state.sampler
                        && let Some(r) = self.state.sample_rect
                    {
                        let painter = ui.painter_at(ui.max_rect());
                        for (i, &uv) in self.roll.pins.iter().enumerate() {
                            let point = r.min + egui::vec2(uv[0], uv[1]) * r.size();
                            painter.circle_stroke(point, 4., (1.5, C::WHITE));
                            painter.circle_filled(point + vec2(10., -10.), 9., C::BLACK);
                            painter.text(
                                point + vec2(10., -10.),
                                egui::Align2::CENTER_CENTER,
                                (i + 1).to_string(),
                                egui::FontId::proportional(11.),
                                C::WHITE,
                            );
                        }
                    }
                } else if let Some(opening) = self.opening.take() {
                    let bounds = ui.available_rect_before_wrap();
                    let scale =
                        (bounds.width() / opening.size.x).min(bounds.height() / opening.size.y);
                    ui.painter().image(
                        opening.id,
                        egui::Rect::from_center_size(bounds.center(), opening.size * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, opening.uv),
                        C::WHITE,
                    );
                    ui.painter().text(
                        bounds.left_bottom() + vec2(8., -8.),
                        egui::Align2::LEFT_BOTTOM,
                        "Preview",
                        egui::FontId::proportional(14.),
                        C::WHITE,
                    );
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(&self.status);
                    });
                }
            });
        if let Some(uv) = self.state.sample_at.take()
            && self.roll.pins.len() < 9
        {
            self.roll.pins.push(uv);
            self.save_pins();
        }
        if let Some(sample) = self.state.picked.take()
            && ready
        {
            self.pick_white(sample);
        }
        if std::mem::take(&mut self.state.quick.copy) {
            self.copied = Some(self.recipe.clone());
            self.status = "Editing settings copied".into();
        }
        if std::mem::take(&mut self.state.quick.paste) && self.single_paste.is_none() {
            if let Some(src) = &self.copied {
                self.single_paste = Some(develop::batch::Transfer::new(src, None));
                ctx.request_repaint();
            } else {
                self.status = "Copy settings from a photo or version first.".into();
            }
        }
        if ready && let Some(rect) = self.state.sample_rect {
            self.state.quick.shade(
                ctx,
                rect.intersect(self.state.canvas_bounds.unwrap_or(ctx.screen_rect())),
            );
        }
        if !was_version && self.named.branch.is_some() {
            // Entering a virtual copy switches histories. It is not a slider gesture.
            self.state.dragging = false;
            self.state.advanced_ui.eyes.clear();
            ctx.request_repaint();
            return false;
        }
        self.sync_chart(&previous);
        let changed = self.state.finish_edit_frame(
            previous,
            &self.recipe,
            ctx.input(|i| i.pointer.primary_down()),
        );
        if changed {
            self.state.advanced_ui.eyes.clear();
            self.before = false;
        }
        if self.state.history_jump.is_some() {
            let before_jump = self.recipe.clone();
            if self.state.apply_history_jump(&mut self.recipe, changed) {
                self.sync_chart(&before_jump);
                self.state.advanced_ui.eyes.clear();
                self.before = false;
                ctx.request_repaint();
            } else {
                self.status = "The edit changed. Select the history entry again.".into();
            }
        }
        // The canvas may have started a gesture in this same input frame.
        // Never save or export a partial mask before release or cancellation.
        if self.state.advanced_ui.mask_drag_active() {
            done = false;
            export = false;
        }
        if export && ready {
            self.state.ruler.clear();
            self.open_version_output();
            done = false;
            close = false;
        }
        if self.named.branch.is_some() && (close || (done && ready)) {
            self.finish_branch(done && ready);
            return self.named.separate && self.named.branch.is_none();
        }
        if done && ready {
            match self.save() {
                Ok(()) => close = true,
                Err(e) => {
                    self.status = e;
                    close = false;
                }
            }
        }
        close && !self.exporting && !self.output.visible()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draw_view(state: &mut State, viewport: Vec2, dims: [u32; 2], dpi: f32) -> Option<[u32; 4]> {
        draw_input(
            state,
            viewport,
            dims,
            dpi,
            &egui::Context::default(),
            vec![],
        )
    }

    fn draw_input(
        state: &mut State,
        viewport: Vec2,
        dims: [u32; 2],
        dpi: f32,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> Option<[u32; 4]> {
        let texture = ctx.load_texture(
            "focus test",
            egui::ColorImage::new([2, 2], C::WHITE),
            Default::default(),
        );
        let mut input = egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(dpi);
        let mut region = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    region = state.canvas(
                        ui,
                        Canvas {
                            texture: &texture,
                            dims,
                            grid: false,
                            detail: None,
                            recipe: &mut Recipe::default(),
                            source: dims,
                            original: None,
                            loupe_size: 128,
                            before: false,
                        },
                    );
                });
        });
        region
    }

    #[test]
    fn linked_views_preserve_relative_focus_across_different_window_sizes() {
        let mut a = State::default();
        let mut b = State::default();
        assert!(!b.link_view(&a));
        a.pan = vec2(200., -50.);
        a.zoom = 2.;
        draw_view(&mut a, vec2(1000., 500.), [4000, 2000], 1.);
        assert!(b.link_view(&a));
        draw_view(&mut b, vec2(500., 250.), [4000, 2000], 1.5);
        assert_eq!(b.pan, vec2(100., -25.));
        assert_eq!(b.zoom, 2.);
        assert!(!b.link_view(&a));
        draw_view(&mut b, vec2(800., 400.), [4000, 2000], 1.25);
        assert_eq!(b.pan, vec2(160., -40.));
        b.fit();
        draw_view(&mut b, vec2(800., 400.), [4000, 2000], 1.25);
        assert!(a.link_view(&b));
        draw_view(&mut a, vec2(1000., 500.), [4000, 2000], 1.);
        assert_eq!(a.pan, Vec2::ZERO);
    }

    #[test]
    fn first_linked_native_frame_tracks_same_photo_point_after_dpi_change() {
        let mut a = State::default();
        let mut b = State::default();
        let dims = [6000, 4000];
        let viewport = vec2(800., 600.);
        draw_view(&mut b, viewport, dims, 1.);
        a.native = true;
        a.pan = vec2(1200., -400.);
        draw_view(&mut a, viewport, dims, 1.);
        assert!(b.link_view(&a));
        for dpi in [1.5, 2., 1.25, 1.] {
            let [x, y, w, h] = draw_view(&mut b, viewport, dims, dpi).unwrap();
            assert!((x as f32 + w as f32 * 0.5 - 1800.).abs() <= 1.);
            assert!((y as f32 + h as f32 * 0.5 - 2400.).abs() <= 1.);
            assert_eq!(b.sample_rect.unwrap().size() * dpi, vec2(6000., 4000.));
            assert!(!b.link_view(&a));
        }
    }

    #[test]
    fn drag_on_second_display_relinks_main_and_next_filmstrip_photo() {
        let ctx = egui::Context::default();
        let mut main = State::default();
        main.native = true;
        let mut child = State::default();
        let dims = [6000, 4000];
        let viewport = vec2(800., 600.);
        draw_view(&mut main, viewport, dims, 1.);
        assert!(child.link_view(&main));
        let a = egui::pos2(360., 240.);
        let b = a + vec2(80., 40.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(a), button(a, true)],
            vec![egui::Event::PointerMoved(b)],
            vec![button(b, false)],
        ] {
            draw_input(&mut child, viewport, dims, 1.5, &ctx, events);
        }
        assert!((child.pan - vec2(80., 40.)).length() < 0.1);
        assert!(main.link_view(&child));
        draw_view(&mut main, viewport, dims, 1.);
        assert!((main.pan - vec2(120., 60.)).length() < 0.1);
        let mut next = State::default();
        next.inherit_panels(&mut child);
        assert!(!next.native && next.focus_offset.is_none());
        assert!(next.link_view(&child));
        draw_view(&mut next, viewport, [4000, 6000], 2.);
        assert!((next.pan - vec2(40., 45.)).length() < 0.1);
        assert!(!main.link_view(&next));
        assert!(main.undo.is_empty() && child.undo.is_empty() && next.undo.is_empty());
    }

    #[test]
    fn linked_portrait_clamping_does_not_echo_or_request_endless_repaint() {
        let mut a = State::default();
        let mut b = State::default();
        a.zoom = 2.;
        a.pan = vec2(300., 0.);
        draw_view(&mut a, vec2(1000., 500.), [4000, 2000], 1.);
        assert!(b.link_view(&a));
        draw_view(&mut b, vec2(1000., 500.), [2000, 4000], 1.);
        assert_eq!(b.pan, Vec2::ZERO);
        assert!(!b.link_view(&a));
        assert!(!a.link_view(&b));
        assert_eq!(a.pan, vec2(300., 0.));
        draw_view(&mut b, vec2(500., 1000.), [2000, 4000], 1.);
        assert_eq!(b.pan, vec2(150., 0.));
    }
    #[test]
    fn loupe_clamps_and_slider_defaults() {
        assert_eq!(loupe_axis(0., 900, 200), (0, 200));
        assert_eq!(loupe_axis(1., 900, 200), (700, 200));
        assert_eq!(loupe_axis(0.5, 50, 128), (0, 50));
        assert_eq!(reset_value("Whites"), 0.);
        assert_eq!(reset_value("Radius"), 1.);
        assert_eq!(reset_value("Detail"), 25.);
        assert!(matches!(diagnostic("Blacks"), Some(Diagnostic::Blacks)));
        assert!(matches!(diagnostic("Masking"), Some(Diagnostic::Masking)));
    }
    #[test]
    fn keyboard_reset_requires_enabled_focused_track_and_plain_home() {
        let ctx = egui::Context::default();
        let mut value = 2.;
        let mut frame =
            |focus: bool, enabled: bool, modifiers: egui::Modifiers, key: Option<egui::Key>| {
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
                        modifiers,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.add_enabled_ui(enabled, |ui| {
                                let hit = ui.add(egui::Slider::new(&mut value, 0.5..=3.));
                                if focus {
                                    hit.request_focus();
                                } else {
                                    hit.surrender_focus();
                                }
                                if slider_key_reset(ui, &hit) {
                                    value = reset_value("Radius");
                                }
                            });
                        });
                    },
                );
                value
            };
        assert_eq!(
            frame(false, true, egui::Modifiers::NONE, Some(egui::Key::Home)),
            2.
        );
        assert_eq!(
            frame(true, false, egui::Modifiers::NONE, Some(egui::Key::Home)),
            2.
        );
        assert_eq!(
            frame(true, true, egui::Modifiers::CTRL, Some(egui::Key::Home)),
            2.
        );
        assert_eq!(
            frame(true, true, egui::Modifiers::NONE, Some(egui::Key::End)),
            2.
        );
        assert_eq!(
            frame(true, true, egui::Modifiers::NONE, Some(egui::Key::Home)),
            1.
        );
    }

    #[test]
    fn stacked_slider_density_and_directional_colors() {
        let tonal = slider_stops("Exposure", true);
        assert!(tonal[0].1.r() < tonal[1].1.r());
        let light = slider_stops("Exposure", false);
        assert!(light[0].1.r() < light[1].1.r());
        let temp = slider_stops("Temperature", true);
        assert!(temp[0].1.b() > temp[0].1.r() && temp[1].1.r() > temp[1].1.b());
        let tint = slider_stops("Tint", true);
        assert!(tint[0].1.g() > tint[0].1.r() && tint[1].1.r() > tint[1].1.g());
        assert!(slider_stops("Saturation", true).len() > 2);
        assert!(slider_stops("Hue", true).len() > 2);
        for (touch, min_pitch, max_pitch) in [(false, 30., 38.), (true, 60., 85.)] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, crate::theme::Appearance { larger_targets: touch, ..Default::default() });
            let mut pitch = 0.;
            let mut value = 0.;
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    let top = ui.cursor().min.y;
                    slider(ui, "Exposure", &mut value, -5., 5., 0.05, false);
                    pitch = ui.cursor().min.y - top;
                });
            });
            assert!((min_pitch..=max_pitch).contains(&pitch), "touch={touch} pitch={pitch}");
        }
    }

    #[test]
    fn opening_controls_preserves_precise_edits() {
        let ctx = egui::Context::default();
        for compact in [true, false] {
            let mut exposure = 0.427;
            let mut shadows = -17.63;
            let mut radius = 1.152;
            for _ in 0..4 {
                let _ = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        slider(ui, "Exposure", &mut exposure, -5., 5., 0.05, compact);
                        slider(ui, "Shadows", &mut shadows, -100., 100., 1., compact);
                        slider(ui, "Radius", &mut radius, 0.5, 3., 0.1, compact);
                    });
                });
                assert_eq!([exposure, shadows, radius], [0.427, -17.63, 1.152]);
            }
        }
    }

    #[test]
    fn geometry_disclosure_preserves_existing_crop_on_idle() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let mut recipe = Recipe { crop: [0.12, 0.03, 0.08, 0.04], angle: 1.25, ..Default::default() };
        let before = recipe.clone();
        for _ in 0..3 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    adjustments(ui, &mut recipe, 2, &mut state);
                });
            });
        }
        assert_eq!(recipe, before);
    }

    #[test]
    fn alt_drag_and_track_double_click() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(135., 36.);
        let mut value = 23.;
        let mut frame = |time: f64, pressed: Option<bool>| {
            let modifiers = egui::Modifiers::ALT;
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(350., 100.))),
                    time: Some(time),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        slider(ui, "Whites", &mut value, -100., 100., 1., false);
                    });
                },
            );
            value
        };
        frame(0., None);
        assert!(frame(0.1, Some(true)) < 0.);
        assert_eq!(
            ctx.data(|d| d.get_temp::<Diagnostic>(egui::Id::new("camera-alt"))),
            Some(Diagnostic::Whites)
        );
        frame(0.13, Some(false));
        frame(0.18, Some(true));
        assert_eq!(frame(0.21, Some(false)), 0.);
    }
    #[test]
    fn filmstrip_preserves_the_panel_without_copying_history() {
        let mut current = State {
            tab: 3,
            compact: true,
            initialized: true,
            ..Default::default()
        };
        current.advanced_ui.open(2);
        current.undo.push(Recipe::default());
        current.picker = true;
        let mut next = State::default();
        next.inherit_panels(&mut current);
        assert!(next.compact && next.initialized);
        assert_eq!((next.tab, next.advanced_ui.section()), (3, 2));
        assert!(!next.picker && next.undo.is_empty());
        assert_eq!(current.undo.len(), 1);
    }
    #[test]
    fn group_resets_are_independent() {
        let edit = Recipe {
            sharpening: 65.,
            radius: 2.5,
            detail: 44.,
            chroma: 15.,
            vertical: 14.,
            distortion: -37.,
            exposure: 1.,
            ..Default::default()
        };
        let result = reset_group(edit.clone(), 4);
        assert_eq!(result.radius, 1.);
        assert_eq!(result.detail, 25.);
        assert_eq!(result.sharpening, 0.);
        assert_eq!(result.chroma, 0.);
        assert_eq!(result.vertical, 14.);
        assert_eq!(result.distortion, -37.);
        assert_eq!(reset_group(edit.clone(), 3).distortion, 0.);
        assert_eq!(reset_group(edit.clone(), 2).vertical, 0.);
        assert_eq!((0..PANELS.len()).fold(edit, reset_group), Recipe::default());
    }

    #[test]
    fn panel_reset_preserves_shared_processing_and_calibration() {
        let edit = Recipe {
            process18: false,
            soft_tone: false,
            refined_detail: false,
            display_chroma: false,
            calibration: [17; 9],
            camera_colour: false,
            exposure: 1.,
            sharpening: 30.,
            temperature: 10.,
            ..Default::default()
        };
        for panel in [0, 1, 4] {
            let reset = reset_group(edit.clone(), panel);
            assert!(!reset.process18 && !reset.soft_tone && !reset.refined_detail);
            assert!(!reset.display_chroma);
            assert_eq!(reset.calibration, edit.calibration);
            assert!(!reset.camera_colour);
        }
        let profile_only = Recipe {
            camera_colour: false,
            ..Default::default()
        };
        assert_eq!(reset_group(profile_only.clone(), 1), profile_only);
        assert_eq!(reset_group(edit.clone(), 0).exposure, 0.);
        assert_eq!(reset_group(edit.clone(), 1).temperature, 0.);
        assert_eq!(reset_group(edit, 4).sharpening, 0.);
    }

    #[test]
    fn detail_region_clamps_at_edges_and_centers_large_views() {
        assert_eq!(tile_axis(-400., 810., 640), (0, 640));
        assert_eq!(tile_axis(16.1, 980.3, 720), (16, 704));
        assert_eq!(tile_axis(0., 4096., 6000), (1024, 2048));
        assert_eq!(tile_axis(5990., 7000., 6000), (5990, 10));
    }
    #[test]
    fn undo_redo_between_legacy_and_grouped_masks() {
        let mut state = State::default();
        let old: Recipe =
            serde_json::from_str(r#"{"advanced":{"masks":[{"kind":"Brush"},{}]}}"#).unwrap();
        let grouped: Recipe = serde_json::from_str(
            r#"{"advanced":{"groups":{"version":1,"layers":[[1,{"kind":"Brush"}],[9,{"operation":2,"kind":"Color","locked":true}]]}}}"#
        ).unwrap();
        let mut current = grouped.clone();
        state.record(old.clone(), false);
        state.step(&mut current, false);
        assert_eq!(current, old);
        state.step(&mut current, true);
        assert_eq!(current, grouped);
    }
    #[test]
    fn drag_is_one_change_and_new_change_clears_redo() {
        let mut state = State::default();
        let mut recipe = Recipe::default();
        state.record(recipe.clone(), true);
        recipe.exposure = 0.5;
        state.record(recipe.clone(), true);
        recipe.exposure = 1.;
        state.step(&mut recipe, false);
        assert_eq!(recipe.exposure, 0.);
        state.step(&mut recipe, true);
        assert_eq!(recipe.exposure, 1.);
        state.step(&mut recipe, false);
        state.record(recipe, false);
        assert!(state.redo.is_empty());
    }
}

#[test]
fn white_picker_hover_and_release_honour_auto_dismiss() {
    let mut state = State {
        picker: true,
        ..Default::default()
    };
    let mut sample = crate::precision::Sample {
        balance: None,
        rgb: [130, 127, 128],
    };
    state.white_sample(sample, false, false);
    assert_eq!(state.wb_hover, Some(sample.rgb));
    assert!(state.picker && state.picked.is_none());
    state.white_sample(sample, true, false);
    assert!(state.picker);
    sample.balance = Some((1., 2.));
    state.white_sample(sample, true, true);
    assert!(state.picker);
    assert_eq!(state.picked.take().unwrap().balance, sample.balance);
    state.white_sample(sample, true, false);
    assert!(!state.picker);
}

fn guide_style(ctx: &egui::Context) -> usize {
    ctx.data(|d| d.get_temp(egui::Id::new("develop-guide")))
        .unwrap_or(1)
}
fn guide_menu(ui: &mut Ui) {
    let mut guide = guide_style(ui.ctx());
    if crate::crop::guides_menu(ui, &mut guide, false) {
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("develop-guide"), guide);
            d.insert_temp(egui::Id::new("guide-enable"), true);
        });
    }
}
