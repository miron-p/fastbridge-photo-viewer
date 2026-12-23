use eframe::egui::{self, Color32, Rect, Ui, Vec2};

// Use the image viewport's coordinate system, independent of native pixel density.
pub(crate) fn bars(
    ui: &Ui,
    id: egui::Id,
    area: Rect,
    image: Vec2,
    pan: &mut Vec2,
    limit: Vec2,
) -> bool {
    if area.size().min_elem() < 64. {
        return false;
    }
    let mut changed = false;
    for axis in 0..2 {
        let span = limit[axis] * 2.;
        if image[axis] <= area.size()[axis] + 0.5 || span <= 0. {
            continue;
        }
        let other = 1 - axis;
        let mut track = area.shrink(2.);
        track.max[axis] -= 16.;
        track.min[other] = track.max[other] - 14.;
        let length = track.size()[axis];
        let width =
            (length * area.size()[axis] / (area.size()[axis] + span)).clamp(22., length - 6.);
        let travel = length - width;
        let edge = track.min[axis];
        let start = |value: f32| edge + travel * (0.5 - value / span).clamp(0., 1.);
        let hit = ui.interact(
            track,
            id.with(("photo-scroll", axis)),
            egui::Sense::click_and_drag(),
        );
        let grab = hit.id.with("grab");
        if hit.is_pointer_button_down_on() || hit.clicked() || hit.drag_stopped() {
            if let Some(p) = hit.interact_pointer_pos() {
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                let offset = ui.data_mut(|d| {
                    *d.get_temp_mut_or_insert_with(grab, || {
                        let dx = origin[axis] - start(pan[axis]);
                        if (0.0..=width).contains(&dx) {
                            dx
                        } else {
                            width * 0.5
                        }
                    })
                });
                let t = ((p[axis] - edge - offset) / travel).clamp(0., 1.);
                let next = span * (0.5 - t);
                changed |= (pan[axis] - next).abs() > 0.001;
                pan[axis] = next;
            }
        }
        if !hit.is_pointer_button_down_on() {
            ui.data_mut(|d| d.remove::<f32>(grab));
        }
        let mut thumb = track;
        thumb.min[axis] = start(pan[axis]);
        thumb.max[axis] = thumb.min[axis] + width;
        let active = hit.hovered() || hit.dragged();
        let painter = ui.painter_at(area);
        painter.rect_filled(
            track,
            6.,
            Color32::from_black_alpha(if active { 185 } else { 105 }),
        );
        painter.rect_filled(
            thumb.shrink(if active { 2. } else { 3. }),
            4.,
            Color32::from_white_alpha(if active { 240 } else { 165 }),
        );
        hit.on_hover_and_drag_cursor(if axis == 0 {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }
    if changed {
        ui.ctx().request_repaint();
    }
    changed
}

// Preserve the fullscreen shortcut for a tap while allowing Space-drag in Review.
pub(crate) fn space_tap(ctx: &egui::Context) -> bool {
    let key = egui::Id::new("review-space-tap");
    let (press, release, used, down) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Space),
            i.key_released(egui::Key::Space),
            i.pointer.any_down() || i.pointer.any_released(),
            i.key_down(egui::Key::Space) && i.focused,
        )
    });
    ctx.data_mut(|d| {
        let mut tap = d.get_temp::<bool>(key);
        if press {
            tap.get_or_insert(true);
        }
        if used && tap.is_some() {
            tap = Some(false);
        }
        if release || !down {
            d.remove::<bool>(key);
        } else if let Some(value) = tap {
            d.insert_temp(key, value);
        }
        release && tap == Some(true)
    })
}
