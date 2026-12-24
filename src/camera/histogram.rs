use super::*;
// The top 22 points remain dedicated to the two clipping triangles.
pub(super) fn edit(ui: &mut Ui, area: Rect, r: &mut Recipe) {
    let names = ["Blacks", "Shadows", "Exposure", "Highlights", "Whites"];
    for (i, name) in names.into_iter().enumerate() {
        let width = area.width() / 5.;
        let region = Rect::from_min_size(
            area.min + vec2(width * i as f32, 22.),
            vec2(width, area.height() - 22.),
        );
        let hit = ui
            .interact(
                region,
                ui.id().with(("histogram", i)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let value = match i {
            0 => &mut r.blacks,
            1 => &mut r.shadows,
            2 => &mut r.exposure,
            3 => &mut r.highlights,
            _ => &mut r.whites,
        };
        let limit = if i == 2 { 5. } else { 100. };
        if super::slider_reset(ui, &hit, name) {
            *value = 0.;
        } else if hit.dragged() {
            let fine = ui.input(|s| s.modifiers.shift);
            let speed = if fine { 0.1 } else { 1. };
            *value = (*value + hit.drag_delta().x * limit * speed / 160.).clamp(-limit, limit);
        }
        if hit.hovered() || hit.dragged() {
            let painter = ui.painter();
            painter.rect_filled(region, 0., C::from_white_alpha(26));
            let p = area.center_top() + vec2(0., 11.);
            let label = painter.layout_no_wrap(
                format!("{name}  {value:+.2}"),
                egui::FontId::proportional(12.),
                C::WHITE,
            );
            let b = Rect::from_center_size(p, label.size());
            painter.rect_filled(b.expand(3.), 3., C::from_black_alpha(195));
            painter.galley(b.min, label, C::WHITE);
        }
        if !hit.is_pointer_button_down_on() {
            hit.on_hover_text(format!(
                "{name} · Drag horizontally, Shift for fine adjustments. Double-click to reset."
            ));
        }
    }
}
