//! Lightweight layout review. Reuses the bounded browser thumbnail pool.
use super::*;
impl Workspace {
    pub(super) fn proof(&mut self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let pages = self.project.items.len().div_ceil(4);
        let mut page = self.page.unwrap_or(0).min(pages.saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                page -= 1;
            }
            ui.label(format!("Page {} of {pages}", page + 1));
            if ui
                .add_enabled(page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                page += 1;
            }
            ui.weak("Order preview · Click a photo to arrange it. PDF layout is set in Export.");
        });
        self.page = Some(page);
        let mut request = None;
        let size = ui.available_size();
        let tile = egui::vec2((size.x / 2. - 8.).max(40.), (size.y / 2. - 8.).max(40.));
        let origin = ui.cursor().min;
        for (seat, item) in self.project.items.iter().skip(4 * page).take(4).enumerate() {
            let pos = origin
                + egui::vec2(
                    (seat % 2) as f32 * (tile.x + 6.),
                    (seat / 2) as f32 * (tile.y + 6.),
                );
            let rect = egui::Rect::from_min_size(pos, tile);
            if ui
                .allocate_rect(rect, egui::Sense::click())
                .on_hover_text(name(&item.path))
                .clicked()
            {
                self.page = None;
                self.reveal = Some(4 * page + seat);
            }
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 3., egui::Color32::WHITE);
            p.text(
                rect.center_bottom() - egui::vec2(0., 6.),
                egui::Align2::CENTER_BOTTOM,
                format!("#{:05}", item.id),
                egui::FontId::proportional(13.),
                egui::Color32::BLACK,
            );
            let mut area = rect.shrink(6.);
            area.max.y -= 22.;
            if let Some(copy) = &item.version {
                p.text(
                    area.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("Virtual copy · {copy}"),
                    egui::FontId::proportional(14.),
                    egui::Color32::BLACK,
                );
                continue;
            }
            match tiles.get(&item.path) {
                Some(Ok(tex)) => {
                    let dim = tex.size_vec2();
                    let scale = (area.width() / dim.x).min(area.height() / dim.y);
                    p.image(
                        tex.id(),
                        egui::Rect::from_center_size(area.center(), dim * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                }
                state => {
                    let msg = if state.is_none() {
                        request.get_or_insert_with(|| item.path.clone());
                        "Loading…"
                    } else {
                        "Preview unavailable"
                    };
                    p.text(
                        area.center(),
                        egui::Align2::CENTER_CENTER,
                        msg,
                        egui::FontId::proportional(13.),
                        egui::Color32::BLACK,
                    );
                }
            }
        }
        if let Some(path) = request {
            tiles.request(ui.ctx(), path, None);
        }
    }
}
