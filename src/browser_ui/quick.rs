//! Small, explicit relative edits. No catalog reads until an action is pressed.
use super::*;
use crate::develop::batch::Paste;

#[derive(Default)]
pub(super) struct Controls {
    open: bool,
    previous: Option<PathBuf>,
    notice: String,
}

impl Browser {
    pub(crate) fn remember_developed(&mut self, path: &Path) {
        self.nav.quick.previous = Some(path.to_owned());
    }

    fn previous_settings(&mut self) -> Result<String, String> {
        let source = self
            .nav
            .quick
            .previous
            .as_ref()
            .ok_or("Save an edit in Develop first.")?;
        let files = self
            .selection()
            .into_iter()
            .filter(|p| p != source)
            .collect::<Vec<_>>();
        if files.is_empty() {
            return Err("Select another photo to receive these settings.".into());
        }
        let recipe = develop::saved_recipe(source)?;
        self.paste_plan = Some(Box::new(Paste::globals(recipe, files)));
        Ok(format!("Previous settings from {}", name(source)))
    }

    pub(super) fn quick_toggle(&mut self, ui: &mut Ui) {
        let toggle = if self.nav.quick.open {
            "− Quick Develop"
        } else {
            "+ Quick Develop"
        };
        if ui.selectable_label(self.nav.quick.open, toggle).clicked() {
            self.nav.quick.open = !self.nav.quick.open;
            self.nav.quick.notice.clear();
        }
    }

    pub(super) fn quick_develop(&mut self, ui: &mut Ui) {
        if !self.nav.quick.open {
            return;
        }
        let n = self.desk.multi.len().max(1);
        let enabled = self.nav.scan.is_none()
            && self.paste_plan.is_none()
            && !self.desk.export_dialog.visible()
            && !self.settings
            && !self.ingest.visible()
            && !self.metadata.visible()
            && !self.files.visible()
            && !self.merge.visible
            && !self.migration.visible
            && !self.places.visible
            && !self.relink.visible();
        ui.horizontal_wrapped(|ui| {
            ui.strong(if n == 1 {
                "1 photo".into()
            } else {
                format!("{n} selected")
            });
            ui.weak(if !enabled {
                "Waiting for Browse"
            } else if n > 24 {
                "Review before applying"
            } else {
                "Relative · saved immediately"
            });
        });
        let mut delta = None;
        let mut previous = false;
        let mut undo = false;
        ui.add_enabled_ui(enabled,|ui|{
            ui.horizontal_wrapped(|ui|{
                for (title,minus,plus,index,step) in [
                    ("Exposure","−⅓ EV","+⅓ EV",0,1.0/3.0),
                    ("Warmth","−5","+5",2,5.0),
                ] {
                    ui.horizontal(|ui|{
                        ui.label(title);
                        for (label,sign) in [(minus,-1.),(plus,1.)] {
                            let change=step*sign;
                            let hint=if index==0 {format!("Add {change:+.2} EV to each of {n} photos")}
                                    else {format!("Add {change:+.0} temperature slider units to each of {n} photos")};
                            if ui.button(label).on_hover_text(hint).clicked(){
                                let mut values=[0.;3];
                                values[index]=change;
                                delta=Some(values);
                            }
                        }
                    });
                }
                let source=self.nav.quick.previous.as_deref();
                previous=ui.add_enabled(source.is_some(),egui::Button::new("Previous…"))
                    .on_disabled_hover_text("Save an edit in Develop first")
                    .on_hover_text(format!("Review global settings from {} before replacing selected edits",source.map(name).unwrap_or_default())).clicked();
                undo=ui.button("Undo batch…").on_hover_text("Review undo of the last settings batch across folders").clicked();
            });
        });
        if let Some(values) = delta {
            self.nav.quick.notice = self.quick_apply(values).unwrap_or_else(|e| e);
        } else if previous {
            self.nav.quick.notice = self.previous_settings().unwrap_or_else(|e| e);
        } else if undo {
            self.nav.quick.notice.clear();
            self.request_restore();
        }
        if !self.nav.quick.notice.is_empty() {
            ui.small(&self.nav.quick.notice);
        }
        ui.separator();
    }
}
