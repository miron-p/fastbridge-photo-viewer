//! One import session, with independent scroll positions for each panel.
use super::*;
use egui::{Rect, Ui, Vec2};

pub(super) fn fits(screen: Vec2) -> bool {
    screen.x >= 760. && screen.y >= 420.
}

fn panel(parent: &mut Ui, rect: Rect, title: &str, center: bool, draw: impl FnOnce(&mut Ui)) {
    let mut ui = parent.new_child(
        egui::UiBuilder::new()
            .id_salt(title)
            .max_rect(rect.shrink(if rect.height() < 300. { 5. } else { 9. })),
    );
    ui.set_clip_rect(parent.clip_rect().intersect(rect));
    let bg = if center {
        ui.visuals().extreme_bg_color
    } else {
        ui.visuals().faint_bg_color
    };
    ui.painter().rect_filled(rect, 4., bg);
    ui.spacing_mut().item_spacing = egui::vec2(5., if rect.height() < 300. { 3. } else { 5. });
    ui.spacing_mut().text_edit_width = (ui.available_width() - 32.).max(90.);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    ui.label(egui::RichText::new(title).size(18.).strong());
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("options")
        .auto_shrink([false, false])
        .show(&mut ui, draw);
}

impl Dialog {
    pub(super) fn import_columns(&mut self, ui: &mut Ui, ready: &mut Option<bool>) {
        let w = ui.available_width();
        // Keep the preview still when Workflow is toggled. Leave one extra
        // line only when its controls need to wrap or display a warning.
        let reserve = if self.auto_review && (w < 900. || self.workflow_busy) {
            134.
        } else {
            110.
        };
        let h = (ui.available_height() - reserve).max(170.);
        let (_, area) = ui.allocate_space(egui::vec2(w, h));
        let left = (w * 0.19).clamp(170., 250.);
        let right = (w * 0.23).clamp(205., 310.);
        let source = Rect::from_min_size(area.min, egui::vec2(left, h));
        let destination = Rect::from_min_max(area.right_top() - egui::vec2(right, 0.), area.max);
        let center = Rect::from_min_max(
            source.right_top() + egui::vec2(5., 0.),
            destination.left_bottom() - egui::vec2(5., 0.),
        );
        panel(ui, source, "Source", false, |ui| {
            self.source_options(ui, true);
        });
        if self.job.is_some() {
            return;
        }
        // The folder preview needs this frame's selection. In Options, apply
        // naming changes before computing examples and transfer readiness.
        if self.files.is_empty() || self.settings.destination.as_os_str().is_empty() {
            self.folders = None;
        }
        let previewing = self.folders.is_some();
        if previewing {
            panel(ui, center, "Preview", true, |ui| {
                self.choose_files(ui, ready, false, true, None);
            });
            if self.job.is_some() {
                return;
            }
        }
        let mut repair = None;
        panel(ui, destination, "Destination", false, |ui| {
            if !self.files.is_empty() && !self.settings.destination.as_os_str().is_empty() {
                let mut show = previewing;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut show, false, "Options");
                    ui.selectable_value(&mut show, true, "Planned folders");
                });
                if show != previewing {
                    self.folders = show.then(Default::default);
                    ui.ctx().request_repaint();
                    return;
                }
                if let Some(tree) = self.folders.as_mut() {
                    if *ready == Some(false) {
                        tree.ui(ui, &self.settings, &self.files);
                    } else {
                        ui.label("Read shoot dates to preview these folders.");
                    }
                    return;
                }
            }
            self.destinations(ui);
            if !self.files.is_empty() && !self.settings.destination.as_os_str().is_empty() {
                ui.separator();
                repair = self.review_copies(ui);
            }
        });
        if previewing {
            return;
        }
        panel(ui, center, "Preview", true, |ui| {
            #[cfg(windows)]
            if self.camera_selected() {
                self.native.grid(ui);
                return;
            }
            if self.files.is_empty() {
                ui.add_space((h * 0.32).max(20.));
                ui.vertical_centered(|ui| {
                    ui.heading("Choose a camera, card or folder");
                    ui.label("Your photos will appear here.");
                    ui.label("Originals stay on the device.");
                });
            } else {
                self.choose_files(ui, ready, false, true, repair);
            }
        });
    }
}
