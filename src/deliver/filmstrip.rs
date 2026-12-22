//! Project-order filmstrip. Only visible cells touch the browser cache or
//! request a shared version proxy. The page preview gets first dibs.
use super::*;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};

#[derive(Default)]
pub(super) struct Strip {
    last: Option<(u64, usize, usize, u16, u16)>,
    offset: f32,
}
const DIV: f32 = 7.;
fn visible(x: std::ops::Range<f32>, step: f32, count: usize) -> std::ops::Range<usize> {
    ((x.start / step).floor() as usize).min(count)..((x.end / step).ceil() as usize).min(count)
}
// Avoid clipping a sliver of the last thumbnail if a small spacing
// adjustment will fit the full project. Long strips retain their scale.
fn cell_width(height: f32, width: f32, count: usize) -> f32 {
    let desired = (height * 1.45).round().max(76.);
    let fit = (width / count.max(1) as f32).floor();
    if fit >= (desired * 0.9).max(76.) {
        desired.min(fit)
    } else {
        desired
    }
}
fn split(area: &mut Rect, enabled: bool, height: u16) -> Option<Rect> {
    if !enabled || area.height() < 260. || area.width() < 140. {
        return None;
    }
    let h = (height as f32).min(area.height() * 0.22).max(56.);
    let strip = Rect::from_min_max(pos2(area.left(), area.bottom() - h), area.max);
    area.max.y = strip.top() - DIV;
    Some(strip)
}
impl Workspace {
    pub(super) fn strip_area(&mut self, area: &mut Rect) -> Option<Rect> {
        let p = self.view.prefs.panels;
        let result = split(
            area,
            p.strip && !self.project.items.is_empty(),
            p.strip_height,
        );
        if result.is_none() {
            self.strip = Default::default();
        }
        result
    }
    pub(super) fn choose_frame(&mut self, index: usize) {
        self.page = Some(index);
        self.reveal = self.page;
        self.playing = None;
    }
    pub(super) fn move_frame(&mut self, from: usize, to: usize) {
        if from != to && from < self.project.items.len() && to < self.project.items.len() {
            let item = self.project.items.remove(from);
            self.project.items.insert(to, item);
            self.choose_frame(to);
            self.dirty = true;
        }
    }
    pub(super) fn filmstrip(
        &mut self,
        parent: &mut Ui,
        area: Rect,
        tiles: &mut crate::library::Thumbs,
        busy: bool,
    ) {
        let n = self.project.items.len();
        if n == 0 {
            return;
        }
        let active = self.page.unwrap_or(0).min(n - 1);
        let height = &mut self.view.prefs.panels.strip_height;
        let resize = Rect::from_min_size(area.min - vec2(0., DIV), vec2(area.width(), DIV));
        let handle = parent
            .interact(
                resize,
                parent.id().with("delivery-filmstrip-size"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text("Drag to resize the filmstrip · Double-click to reset");
        if handle.double_clicked() {
            *height = 94;
        } else if handle.dragged()
            && let Some(p) = handle.interact_pointer_pos()
        {
            *height = (area.bottom() - p.y - DIV / 2.).round().clamp(56., 170.) as u16;
        }
        let accent = parent.visuals().selection.stroke.color;
        if handle.hovered() || handle.dragged() {
            parent
                .painter()
                .rect_filled(resize, 2., parent.visuals().selection.bg_fill);
        }
        parent.painter().hline(
            resize.center().x - 18. ..=resize.center().x + 18.,
            resize.center().y,
            parent.visuals().widgets.noninteractive.fg_stroke,
        );
        let mut ui = parent.new_child(
            egui::UiBuilder::new()
                .id_salt("deliver-strip")
                .max_rect(area),
        );
        ui.set_clip_rect(parent.clip_rect().intersect(area));
        ui.painter()
            .rect_filled(area, 2., ui.visuals().extreme_bg_color);
        let h = area.height() - 10.;
        let step = cell_width(h, area.width(), n);
        let key = (
            self.project.items[active].id,
            active,
            n,
            step as u16,
            area.width() as u16,
        );
        let mut scroll = egui::ScrollArea::horizontal()
            .id_salt("photos")
            .auto_shrink([false, false]);
        if self.strip.last != Some(key) {
            let start = active as f32 * step;
            if self.strip.last.is_none()
                || start < self.strip.offset
                || start + step > self.strip.offset + area.width()
            {
                let center = start + (step - area.width()) * 0.5;
                scroll = scroll.horizontal_scroll_offset(
                    center.clamp(0., (step * n as f32 - area.width()).max(0.)),
                );
            }
            self.strip.last = Some(key);
        }
        let mut request = None;
        let mut choose = None;
        let mut reorder = None;
        let editable = !busy && self.confirm.is_none();
        let response = scroll.show_viewport(&mut ui, |ui, viewport| {
            let origin = ui.min_rect().min;
            ui.set_min_size(vec2(step * n as f32, h));
            if editable
                && egui::DragAndDrop::has_payload_of_type::<MovePhoto>(ui.ctx())
                && let Some(p) = ui.ctx().pointer_hover_pos()
                && area.contains(p)
            {
                let dx = (area.left() + 25. - p.x).max(0.) - (p.x - area.right() + 25.).max(0.);
                if dx != 0. {
                    ui.scroll_with_delta(vec2(dx, 0.));
                    ui.ctx().request_repaint();
                }
            }
            for i in visible(viewport.left()..viewport.right(), step, n) {
                let item = &self.project.items[i];
                let r = Rect::from_min_size(origin + vec2(step * i as f32, 0.), vec2(step, h));
                let response = ui.interact(
                    r,
                    ui.id().with(item.id),
                    if editable {
                        Sense::click_and_drag()
                    } else {
                        Sense::click()
                    },
                );
                if response.clicked() || response.double_clicked() {
                    choose = Some((i, response.double_clicked()));
                }
                if editable {
                    response.dnd_set_drag_payload(MovePhoto(item.id, i));
                }
                let paint = ui.painter_at(r);
                let frame = r.shrink(2.);
                let selected = i == active;
                paint.rect_filled(
                    frame,
                    3.,
                    if selected {
                        ui.visuals().selection.bg_fill
                    } else if response.hovered() {
                        ui.visuals().widgets.hovered.bg_fill
                    } else {
                        ui.visuals().panel_fill
                    },
                );
                let can_fetch = !tiles.busy();
                let texture = if item.version.is_some() {
                    self.proxies
                        .get_or_insert_with(Default::default)
                        .get(ui.ctx(), item, 224)
                } else {
                    tiles.get(&item.path)
                };
                let inner = frame.shrink(3.);
                match texture {
                    Some(Ok(t)) => {
                        let dim = t.size_vec2();
                        let scale = (inner.width() / dim.x).min(inner.height() / dim.y);
                        paint.image(
                            t.id(),
                            Rect::from_center_size(inner.center(), dim * scale),
                            Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                    placeholder => {
                        if placeholder.is_none()
                            && item.version.is_none()
                            && request.is_none()
                            && can_fetch
                        {
                            request = Some(item.path.clone());
                        }
                        paint.text(
                            inner.center(),
                            Align2::CENTER_CENTER,
                            if placeholder.is_some() {
                                "Missing"
                            } else {
                                "…"
                            },
                            FontId::proportional(11.),
                            ui.visuals().weak_text_color(),
                        );
                    }
                }
                let badge = |pos, anchor, label: String, color| {
                    let galley = paint.layout_no_wrap(label, FontId::proportional(11.), color);
                    let bounds = Align2::anchor_size(anchor, pos, galley.size());
                    paint.rect_filled(bounds.expand(2.), 2., Color32::from_black_alpha(195));
                    paint.galley(bounds.min, galley, color);
                };
                badge(
                    inner.min + vec2(2., 2.),
                    Align2::LEFT_TOP,
                    (i + 1).to_string(),
                    Color32::WHITE,
                );
                if self.view.base == 3 && self.project.web.picked(item.id).is_some() {
                    badge(
                        pos2(inner.right() - 2., inner.top() + 2.),
                        Align2::RIGHT_TOP,
                        "★".to_owned(),
                        Color32::from_rgb(255, 206, 93),
                    );
                }
                if item.version.is_some() {
                    badge(
                        inner.max - vec2(2., 2.),
                        Align2::RIGHT_BOTTOM,
                        "Copy".to_string(),
                        Color32::WHITE,
                    );
                }
                if selected {
                    paint.rect_stroke(frame, 3., (2., accent), egui::StrokeKind::Inside);
                }
                if editable
                    && let Some(source) = response.dnd_hover_payload::<MovePhoto>()
                    && source.0 != item.id
                {
                    paint.vline(
                        if source.1 < i {
                            r.right() - 1.5
                        } else {
                            r.left() + 1.5
                        },
                        r.y_range(),
                        egui::Stroke::new(3_f32, accent),
                    );
                    if let Some(source) = response.dnd_release_payload::<MovePhoto>()
                        && self
                            .project
                            .items
                            .get(source.1)
                            .is_some_and(|s| s.id == source.0)
                    {
                        reorder = Some((source.1, i));
                    }
                }
                response.on_hover_ui(|ui| {
                    ui.strong(name(&item.path));
                    ui.label(format!(
                        "Photo {} of {n} · #{} · {}",
                        i + 1,
                        item.id,
                        item.version.as_deref().unwrap_or("Working edit")
                    ));
                    ui.small("Click to select · Double-click to inspect");
                    if editable {
                        ui.small("Drag to change the project order");
                    }
                });
            }
        });
        self.strip.offset = response.state.offset.x;
        if let Some(path) = request {
            tiles.request(ui.ctx(), path, None);
        }
        if let Some((i, j)) = reorder {
            self.move_frame(i, j);
        } else if let Some((i, inspect)) = choose {
            self.choose_frame(i);
            if inspect {
                self.view.prefs.pages = false;
            }
        }
        if reorder.is_some() || choose.is_some() {
            ui.ctx().request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eight_photos_fit_without_clipping_at_minimum_window_size() {
        assert_eq!(cell_width(84., 944., 8), 118.);
        assert_eq!(cell_width(84., 944., 80), 122.);
        assert_eq!(cell_width(84., 944., 4), 122.);
    }
    #[test]
    fn strip_bounds_and_views_keep_the_preview_and_selection() {
        let mut w = Workspace::default();
        w.project.include(
            (0..800)
                .map(|i| PathBuf::from(format!("photo-{i}.jpg")))
                .collect(),
            false,
        );
        w.page = Some(575);
        for base in 0..views::NAMES.len() {
            views::apply(&mut w, base, "");
            assert_eq!(w.page, Some(575));
            let mut r = Rect::from_min_size(egui::Pos2::ZERO, vec2(740., 340.));
            let strip = w.strip_area(&mut r).unwrap();
            assert!(strip.height() <= 75. && r.height() >= 250.);
            w.view.prefs.panels.strip_height = 132;
            w.view.prefs.panels.strip = false;
            let stored = views::capture(&w);
            views::apply(&mut w, base, &stored);
            assert!(!w.view.prefs.panels.strip);
            assert_eq!(w.view.prefs.panels.strip_height, 132);
            assert!(w.strip_area(&mut r).is_none());
            let mut legacy = serde_json::to_value(w.view.prefs).unwrap();
            legacy["panels"]["strip_height"] = 500.into();
            assert!(!views::valid(base, &legacy.to_string()));
            let panels = legacy["panels"].as_object_mut().unwrap();
            panels.remove("strip_height");
            panels.remove("strip");
            views::apply(&mut w, base, &legacy.to_string());
            assert!(w.view.prefs.panels.strip);
        }
        assert_eq!(visible(60_050.0..60_590.0, 100., 800), 600..606);
        assert!(visible(85_050.0..85_590.0, 100., 800).is_empty());
    }
    #[test]
    fn project_strip_click_drag_and_follow() {
        let ctx = egui::Context::default();
        let mut w = Workspace::default();
        let mut tiles = crate::library::Thumbs::default();
        w.project.include(
            (0..25)
                .map(|i| PathBuf::from(format!("p{i}.jpg")))
                .collect(),
            false,
        );
        for item in &w.project.items {
            tiles.put(&ctx, item.path.clone(), Err("Test".to_owned()));
        }
        let area = Rect::from_min_size(pos2(20., 100.), vec2(490., 90.));
        let frame = |w: &mut Workspace,
                     tiles: &mut crate::library::Thumbs,
                     x: f32,
                     pressed: Option<bool>| {
            let pos = pos2(x, 139.);
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(550., 260.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| w.filmstrip(ui, area, tiles, false));
                },
            );
        };
        frame(&mut w, &mut tiles, 180., None);
        frame(&mut w, &mut tiles, 180., Some(true));
        frame(&mut w, &mut tiles, 180., Some(false));
        assert_eq!(w.page, Some(1));
        assert!(!w.dirty);
        frame(&mut w, &mut tiles, 180., Some(true));
        frame(&mut w, &mut tiles, 220., None);
        frame(&mut w, &mut tiles, 415., None);
        frame(&mut w, &mut tiles, 415., Some(false));
        assert_eq!(w.page, Some(3));
        assert_eq!(w.project.items[3].id, 2);
        assert!(w.dirty);
        w.page = Some(24);
        frame(&mut w, &mut tiles, 170., None);
        assert!(w.strip.offset > 2000.);
        assert!(!tiles.busy());
        w.leave_view();
        assert_eq!(w.strip.offset, 0.);
        assert!(w.proxies.is_none());
    }
}
