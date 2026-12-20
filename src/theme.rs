//! UI-thread palette. Never apply interface brightness to image data.
use super::{C, egui};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Dark,
    Light,
    System,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: Mode,
    pub brightness: i16,
    pub larger_targets: bool,
}
impl Appearance {
    fn dark(self, system: Option<egui::Theme>) -> bool {
        match self.mode {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::System => system != Some(egui::Theme::Light),
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Interface theme");
            for (mode, label) in [
                (Mode::Dark, "Dark"),
                (Mode::Light, "Light"),
                (Mode::System, "System default"),
            ] {
                ui.selectable_value(&mut self.mode, mode, label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::Slider::new(&mut self.brightness, -100..=100).text("Interface brightness"),
            );
            if ui.small_button("Reset brightness").clicked() {
                self.brightness = 0;
            }
        });
        ui.small("Preview changes live. Photo brightness stays unchanged.");
        ui.checkbox(&mut self.larger_targets, "Larger controls for touchscreens");
        ui.small("Pinch thumbnails to resize. In Review, swipe at Fit or pinch to zoom. Double-tap to switch between Fit and 100%.");
        ui.separator();
    }
}
#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    base: i16,
}
impl Palette {
    fn new(a: Appearance, dark: bool) -> Self {
        let b = a.brightness.clamp(-100, 100);
        let base = if dark {
            42 + if b < 0 { b * 23 / 100 } else { b * 37 / 100 }
        } else {
            230 + if b < 0 { b * 42 / 100 } else { b * 19 / 100 }
        };
        Self { dark, base }
    }
    fn tone(self, offset: i16) -> C {
        C::from_gray((self.base + if self.dark { offset } else { -offset }).clamp(0, 255) as u8)
    }
}
thread_local! {static CURRENT:Cell<Palette>=const{Cell::new(Palette{dark:true,base:42})};}
fn palette() -> Palette {
    CURRENT.with(Cell::get)
}
pub fn bg() -> C {
    palette().tone(-13)
}
pub fn panel() -> C {
    palette().tone(0)
}
pub fn raised() -> C {
    palette().tone(12)
}
pub fn fg() -> C {
    if palette().dark {
        C::from_rgb(228, 231, 236)
    } else {
        C::from_rgb(24, 28, 34)
    }
}
pub fn muted() -> C {
    if palette().dark {
        C::from_gray(188)
    } else {
        C::from_gray(67)
    }
}
pub fn accent() -> C {
    if palette().dark {
        C::from_rgb(146, 202, 255)
    } else {
        C::from_rgb(0, 64, 126)
    }
}

pub fn apply(ctx: &egui::Context, a: Appearance) {
    let dark = a.dark(ctx.system_theme());
    let id = egui::Id::new("grainstride-theme");
    if ctx.data(|d| d.get_temp::<(Appearance, bool)>(id)) == Some((a, dark)) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, (a, dark)));
    let p = Palette::new(a, dark);
    CURRENT.with(|c| c.set(p));
    ctx.set_theme(match a.mode {
        Mode::Dark => egui::ThemePreference::Dark,
        Mode::Light => egui::ThemePreference::Light,
        Mode::System => egui::ThemePreference::System,
    });
    let mut style = egui::Style::default();
    style.spacing.item_spacing = egui::vec2(7., 6.);
    if a.larger_targets {
        style.spacing.interact_size.y = 34.;
        style.spacing.button_padding.y = 6.;
        style.spacing.slider_rail_height = 12.;
        style.spacing.scroll.bar_width = 16.;
        style.interaction.resize_grab_radius_side = 9.;
    }
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(fg());
    v.panel_fill = panel();
    v.window_fill = panel();
    v.extreme_bg_color = bg();
    v.faint_bg_color = p.tone(-5);
    v.code_bg_color = bg();
    v.hyperlink_color = accent();
    v.selection.bg_fill = if dark {
        C::from_rgb(55, 74, 96)
    } else {
        C::from_rgb(176, 209, 244)
    };
    v.selection.stroke.color = accent();
    for (widget, offset) in [
        (&mut v.widgets.noninteractive, 0),
        (&mut v.widgets.inactive, 10),
        (&mut v.widgets.hovered, 21),
        (&mut v.widgets.active, 26),
        (&mut v.widgets.open, 17),
    ] {
        widget.weak_bg_fill = p.tone(offset);
        widget.bg_fill = p.tone(offset + 8);
        widget.bg_stroke.color = p.tone(31);
        widget.fg_stroke.color = fg();
    }
    style.visuals = v;
    ctx.set_style(style);
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_system_and_bounds_brightness() {
        let a = Appearance {
            mode: Mode::System,
            brightness: 0,
            larger_targets: false,
        };
        assert!(a.dark(Some(egui::Theme::Dark)));
        assert!(!a.dark(Some(egui::Theme::Light)));
        for dark in [true, false] {
            let level = |brightness| {
                Palette::new(Appearance { brightness, ..a }, dark)
                    .tone(0)
                    .r()
            };
            assert!(level(-100) < level(0) && level(0) < level(100));
            assert_eq!(level(i16::MAX), level(100));
            assert_eq!(level(i16::MIN), level(-100));
        }
    }
}
