//! The second view edits the owner directly. No second decoder, save path,
//! revision queue or mirrored undo stack.
use super::*;

impl develop::Editor {
    pub(crate) fn shared_adjustments(&mut self, ui: &mut Ui, gesture: &mut bool) {
        let held = ui.input(|i| i.pointer.primary_down());
        if !self.can_edit_shared() || self.before || self.state.advanced_ui.eyes.target.is_some() {
            *gesture = false;
            ui.label("Finish the current tool or comparison in Develop to resume editing.");
            return;
        }
        let mut step = None;
        if !ui.ctx().wants_keyboard_input() && !held {
            ui.input(|i| {
                if i.modifiers.command {
                    if i.key_pressed(Key::Z) {
                        step = Some(i.modifiers.shift);
                    } else if i.key_pressed(Key::Y) {
                        step = Some(true);
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.state.undo.is_empty(), egui::Button::new("Undo"))
                .clicked()
            {
                step = Some(false);
            }
            if ui
                .add_enabled(!self.state.redo.is_empty(), egui::Button::new("Redo"))
                .clicked()
            {
                step = Some(true);
            }
            ui.small("Shared history");
        });
        if let Some(redo) = step {
            self.state.step(&mut self.recipe, redo);
            *gesture = false;
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            ui.ctx().request_repaint();
        }
        ui.separator();
        reserve_scrollbar(ui);
        let next = egui::ScrollArea::vertical()
            .show(ui, |ui| self.state.view.shared_sliders(ui, &self.recipe))
            .inner;
        self.state.second_alt = ui.ctx().data_mut(|d| {
            let id = egui::Id::new("camera-alt");
            let mode = d.get_temp::<Diagnostic>(id);
            d.remove::<Diagnostic>(id);
            mode
        });
        if let Some(next) = next {
            let previous = std::mem::replace(&mut self.recipe, next);
            self.sync_chart(&previous);
            if !*gesture {
                self.state.record(previous, false);
            }
            *gesture = held;
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        if !held && *gesture {
            *gesture = false;
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        self.state.second_drag = *gesture;
    }
}
