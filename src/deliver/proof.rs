//! Lightweight layout review. Reuses the bounded browser thumbnail pool.
use super::*;
impl Workspace {
    pub(super) fn proof(&mut self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let (cols, rows) = self.view.shape();
        let per_page = cols * rows;
        let pages = self.project.items.len().div_ceil(per_page);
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
            ui.weak("Order preview · Click a photo to arrange it.");
        });
        self.page = Some(page);
        let mut request = None;
        let size = ui.available_size();
        let mut paper = ui.available_rect_before_wrap();
        let sheet = matches!(self.view.base, 1 | 4);
        if sheet {
            let s = self.view.prefs;
            let mut dim = if s.letter {
                egui::vec2(612., 792.)
            } else {
                egui::vec2(595., 842.)
            };
            if s.landscape {
                dim = egui::vec2(dim.y, dim.x);
            }
            let scale = (size.x / dim.x).min(size.y / dim.y).max(0.);
            paper = egui::Rect::from_center_size(paper.center(), dim * scale);
            ui.painter().rect_filled(paper, 0., egui::Color32::WHITE);
            paper = paper.shrink(s.margin as f32 * scale);
        }
        let tile = egui::vec2(
            (paper.width() / cols as f32 - 4.).max(1.),
            (paper.height() / rows as f32 - 4.).max(1.),
        );
        let origin = paper.min;
        for (seat, item) in self
            .project
            .items
            .iter()
            .skip(per_page * page)
            .take(per_page)
            .enumerate()
        {
            let pos = origin
                + egui::vec2(
                    (seat % cols) as f32 * (tile.x + 4.),
                    (seat / cols) as f32 * (tile.y + 4.),
                );
            let rect = egui::Rect::from_min_size(pos, tile);
            if ui
                .allocate_rect(rect, egui::Sense::click())
                .on_hover_text(name(&item.path))
                .clicked()
            {
                self.page = None;
                self.reveal = Some(per_page * page + seat);
            }
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 3., egui::Color32::WHITE);
            let number = (!sheet || self.view.prefs.numbers) && tile.y > 34.;
            if number {
                p.text(
                    rect.center_bottom() - egui::vec2(0., 6.),
                    egui::Align2::CENTER_BOTTOM,
                    if sheet {
                        format!("{:03}", per_page * page + seat + 1)
                    } else {
                        format!("#{:05}", item.id)
                    },
                    egui::FontId::proportional(13.),
                    egui::Color32::BLACK,
                );
            }
            let mut area = rect.shrink(2.);
            if number {
                area.max.y -= 22.;
            }
            if !area.is_positive() {
                continue;
            }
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
