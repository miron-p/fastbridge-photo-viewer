use crate::{
    desk,
    develop::{Editor, Recipe},
    egui,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Library {
    items: BTreeMap<String, Recipe>,
    label: String,
    notice: String,
    unavailable: bool,
}
impl Library {
    pub fn load() -> Self {
        match desk::db()
            .and_then(|db| desk::get::<BTreeMap<String, Recipe>>(&db, "develop-presets08"))
        {
            Ok(items) if items.values().all(|v| v.validate().is_ok()) => Self {
                items,
                ..Default::default()
            },
            _ => Self {
                notice: "Cannot read adjustment presets".into(),
                unavailable: true,
                ..Default::default()
            },
        }
    }
    fn save(&mut self, recipe: Recipe) {
        let key = self.label.trim().to_owned();
        if key.is_empty() {
            return;
        }
        let mut next = self.items.clone();
        next.insert(key.clone(), recipe);
        match recipe
            .validate()
            .and_then(|_| desk::db())
            .and_then(|db| desk::put(&db, "develop-presets08", &next))
        {
            Ok(()) => {
                self.items = next;
                self.notice = format!("Saved {key}");
                self.label.clear();
            }
            Err(e) => self.notice = e,
        }
    }
}
impl Editor {
    pub fn preset_ui(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Adjustment presets", |ui| self.preset_controls(ui));
    }
    pub(crate) fn preset_controls(&mut self, ui: &mut egui::Ui) {
        ui.set_width(221.);
        ui.small("Apply tone, colour, optics and detail. Keeps geometry and local masks.");
        egui::ScrollArea::vertical()
            .max_height(190.)
            .show(ui, |ui| {
                let mono = Recipe {
                    saturation: -100.,
                    contrast: 12.,
                    ..Default::default()
                };
                let soft = Recipe {
                    contrast: -9.,
                    highlights: -24.,
                    shadows: 12.,
                    ..Default::default()
                };
                let noise = Recipe {
                    luminance: 32.,
                    chroma: 48.,
                    sharpening: 32.,
                    masking: 65.,
                    ..Default::default()
                };
                for (title, preset) in [
                    ("Monochrome", mono),
                    ("Soft contrast", soft),
                    ("High ISO", noise),
                ] {
                    if ui.button(title).clicked() {
                        self.recipe = self.recipe.merge(
                            preset,
                            match title {
                                "High ISO" => [false, false, false, false, true, false],
                                "Monochrome" => [true, true, false, false, false, false],
                                _ => [true, false, false, false, false, false],
                            },
                        );
                        self.before = false;
                        ui.close_menu();
                    }
                }
                ui.separator();
                for (name, preset) in &self.presets.items {
                    if ui.button(name).clicked() {
                        let advanced = self.recipe.advanced;
                        self.recipe = self
                            .recipe
                            .merge(*preset, [true, true, false, true, true, true]);
                        self.recipe.advanced.keep_masks(&advanced);
                        self.before = false;
                        ui.close_menu();
                    }
                }
            });
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut self.presets.label)
                .hint_text("New preset name")
                .char_limit(64),
        );
        let name = self.presets.label.trim();
        let title = if self.presets.items.contains_key(name) {
            "Replace named preset"
        } else {
            "Save current settings"
        };
        if ui
            .add_enabled(
                !name.is_empty() && !self.presets.unavailable,
                egui::Button::new(title),
            )
            .clicked()
        {
            self.presets.save(self.recipe);
        }
        ui.small(&self.presets.notice);
    }
}
