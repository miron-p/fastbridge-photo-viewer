use crate::{
    desk,
    develop::{Editor, Recipe},
    egui,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Library {
    items: BTreeMap<String, Recipe>,
    amount: Option<u8>,
    label: String,
    notice: String,
    unavailable: bool,
}
impl Library {
    pub fn load() -> Self {
        match desk::db()
            .and_then(|db| desk::get::<BTreeMap<String, Recipe>>(&db, "develop-presets08"))
        {
            Ok(items) if items.values().all(|v| v.clone().validate().is_ok()) => Self {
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
    fn save(&mut self, mut recipe: Recipe) {
        let key = self.label.trim().to_owned();
        if key.is_empty() {
            return;
        }
        // Presets never apply local edits. Avoid retaining brush paths in every preset.
        recipe.advanced.keep_masks(&Default::default());
        let recipe = match recipe.validate() {
            Ok(recipe) => recipe,
            Err(error) => {
                self.notice = error;
                return;
            }
        };
        let mut next = self.items.clone();
        next.insert(key.clone(), recipe);
        match desk::db().and_then(|db| desk::put(&db, "develop-presets08", &next)) {
            Ok(()) => {
                self.items = next;
                self.notice = format!("Saved {key}");
                self.label.clear();
            }
            Err(e) => self.notice = e,
        }
    }
}
fn blend(base: &Recipe, target: Recipe, amount: u8) -> Recipe {
    if amount == 100 {
        return target;
    }
    let mut r = base.clone();
    let t = amount as f32 / 100.;
    macro_rules! mix{($($field:ident),*)=>{$(r.$field+=t*(target.$field-r.$field);)*}}
    mix!(
        temperature,
        tint,
        exposure,
        contrast,
        highlights,
        shadows,
        whites,
        blacks,
        vibrance,
        saturation,
        distortion,
        ca_red,
        ca_blue,
        vignette,
        luminance,
        chroma,
        sharpening,
        radius,
        detail,
        masking
    );
    r
}
#[test]
fn preset_amount_keeps_baseline() {
    let base = Recipe {
        exposure: -1.,
        ..Default::default()
    };
    let target = Recipe {
        exposure: 1.,
        process18: false,
        ..Default::default()
    };
    assert_eq!(blend(&base, target.clone(), 0), base);
    assert_eq!(blend(&base, target.clone(), 50), Recipe::default());
    assert_eq!(blend(&base, target.clone(), 100), target);
}
impl Editor {
    pub fn preset_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Adjustment presets")
            .id_salt("nested-adjustment-presets")
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("nested-preset-controls")
                    .max_height(230.).show(ui, |ui| self.preset_controls(ui));
            });
    }
    pub(crate) fn preset_controls(&mut self, ui: &mut egui::Ui) {
        ui.set_width(221.);
        let amount = self.presets.amount.get_or_insert(100);
        ui.add(
            egui::Slider::new(amount, 0..=100)
                .text("Amount")
                .suffix("%"),
        ).on_hover_text("Apply tone, colour, optics and detail; geometry and local masks are kept.");
        let amount = *amount;
        if amount < 100 {
            ui.small("Partial strength blends basic numeric controls only. Curves, effects and processing switches stay unchanged.");
        }
        crate::camera::reserve_scrollbar(ui);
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
                        self.recipe = blend(
                            &self.recipe,
                            self.recipe.clone().merge(
                                preset,
                                match title {
                                    "High ISO" => [false, false, false, false, true, false],
                                    "Monochrome" => [true, true, false, false, false, false],
                                    _ => [true, false, false, false, false, false],
                                },
                            ),
                            amount,
                        );
                        self.before = false;
                        ui.close_menu();
                    }
                }
                ui.separator();
                for (name, preset) in &self.presets.items {
                    if ui.button(name).clicked() {
                        let mut preset = preset.clone();
                        preset.advanced.keep_masks(&self.recipe.advanced);
                        self.recipe = blend(
                            &self.recipe,
                            self.recipe
                                .clone()
                                .merge(preset, [true, true, false, true, true, true]),
                            amount,
                        );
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
            self.presets.save(self.recipe.clone());
        }
        ui.small(&self.presets.notice);
    }
}
