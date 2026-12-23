use super::*;
const MODES: [&str; 4] = ["Compact grid", "Thumbnails", "Details", "List"];
impl Browser {
    fn content_mode(&self) -> usize {
        if self.desk.details {
            2 + usize::from(self.desk.captions.list)
        } else {
            usize::from(!self.desk.captions.compact_grid)
        }
    }
    pub(crate) fn keep_grid_position(&mut self) {
        self.nav.focus = false;
        if self.nav.viewport.is_empty() || self.nav.viewport.contains(&self.selected) {
            self.nav.reveal = true;
            self.nav.resize_anchor = None;
        } else {
            self.nav.resize_anchor = Some(self.nav.viewport.start);
            self.nav.reveal = false;
        }
    }
    fn set_content_mode(&mut self, mode: usize) {
        self.desk.details = mode >= 2;
        if self.desk.details {
            self.desk.captions.list = mode == 3;
        } else {
            self.desk.captions.compact_grid = mode == 0;
        }
        self.keep_grid_position();
    }
    fn grid_options(&mut self, ui: &mut Ui) {
        let mut only = self.desk.captions.only && !self.desk.details;
        if ui
            .checkbox(&mut only, "Thumbnails Only")
            .on_hover_text("Hide captions and ratings")
            .changed()
        {
            self.desk.captions.only = only;
            self.desk.details = false;
            self.keep_grid_position();
        }
        ui.checkbox(&mut self.desk.captions.tiles, "Tiles")
            .on_hover_text("Draw a background behind each photo");
    }
    pub(crate) fn content_view_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Display", |ui| {
            for (mode, label) in MODES.iter().enumerate() {
                if ui
                    .selectable_label(self.content_mode() == mode, *label)
                    .clicked()
                {
                    self.set_content_mode(mode);
                    ui.close_menu();
                }
            }
            ui.separator();
            self.grid_options(ui);
        });
    }
    pub(super) fn content_footer(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 4.;
        if ui.available_width() > 560. && ui.small_button("Preferences").clicked() {
            self.settings = !self.settings;
        }
        if ui.available_width() > 475. {
            self.grid_options(ui);
            ui.separator();
        }
        if ui.available_width() > 260. {
            for mode in (0..4).rev() {
                if view_icon(ui, mode, self.content_mode() == mode && !self.nav.focus) {
                    self.set_content_mode(mode);
                }
            }
            ui.separator();
        } else if ui.available_width() > 205. {
            self.content_view_menu(ui);
        }
        if ui.available_width() < 115. {
            return;
        }
        let old = self.nav.edge;
        if ui
            .add_enabled(old < 300., egui::Button::new("+").min_size(vec2(24., 22.)))
            .on_hover_text("Larger thumbnails")
            .clicked()
        {
            self.nav.edge = step_size(old, 1.);
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 32.).clamp(50., 110.);
        ui.add(
            egui::Slider::new(&mut self.nav.edge, 90.0..=300.)
                .step_by(1.)
                .show_value(false),
        )
        .on_hover_text("Thumbnail size");
        if ui
            .add_enabled(old > 90., egui::Button::new("−").min_size(vec2(24., 22.)))
            .on_hover_text("Smaller thumbnails")
            .clicked()
        {
            self.nav.edge = step_size(old, -1.);
        }
        if self.nav.edge != old {
            self.keep_grid_position();
        }
    }
}
fn step_size(old: f32, direction: f32) -> f32 {
    let next = old + direction * 15.;
    if next < 97. { 90. } else if next > 293. { 300. } else { next }
}

fn view_icon(ui: &mut Ui, mode: usize, active: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(27., 24.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, MODES[mode])
    });
    let painter = ui.painter();
    if active || response.hovered() {
        painter.rect_filled(
            r,
            3.,
            if active {
                panel().lerp_to_gamma(accent(), 0.32)
            } else {
                raised()
            },
        );
    }
    let ink = if active { accent() } else { fg() };
    let origin = r.center() - vec2(9., 6.);
    if mode <= 1 {
        for row in 0..2 {
            for col in 0..3 {
                let cell = Rect::from_min_size(
                    origin + vec2(col as f32 * 6., row as f32 * 6.),
                    vec2(5., 5.),
                );
                if mode == 0 {
                    painter.rect_stroke(cell, 0., Stroke::new(1_f32, ink), StrokeKind::Inside);
                } else {
                    painter.rect_filled(cell, 0.5, ink);
                }
            }
        }
    } else {
        for row in 0..3 {
            let at = origin + vec2(0., row as f32 * 4.5);
            if mode == 2 {
                painter.rect_filled(
                    Rect::from_min_size(at + vec2(10., 0.), vec2(8., 2.)),
                    0.,
                    ink,
                );
            } else {
                painter.rect_filled(Rect::from_min_size(at, vec2(3., 3.)), 0., ink);
                painter.rect_filled(
                    Rect::from_min_size(at + vec2(5., 0.5), vec2(13., 2.)),
                    0.,
                    ink,
                );
            }
        }
        if mode == 2 {
            painter.rect_filled(
                Rect::from_min_size(origin + vec2(0., 1.), vec2(8., 9.)),
                1.,
                ink,
            );
        }
    }
    response.on_hover_text(MODES[mode]).clicked()
}
