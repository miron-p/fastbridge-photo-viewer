//! A temporary comparison is display state, never a recipe edit.
use super::{Recipe, egui};
use egui::{Ui, vec2};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Layer,
    Tone,
    Color,
    Effects,
    Detail,
    Curve,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Basic(usize),
    Advanced(usize),
    Wheel(usize),
    Local(u64, Part),
}
impl Target {
    pub fn preview(self, source: &Recipe) -> Recipe {
        let mut r = source.clone();
        match self {
            Self::Basic(i) => {
                r = super::reset_group(r, i);
                // Sensor decoding and the processing version are not slider adjustments.
                // Keep the loaded source and avoid a second full RAW decode on every hold.
                r.recover = source.recover;
                r.camera_colour = source.camera_colour;
                r.process18 = source.process18;
                r.soft_tone = source.soft_tone;
                r.refined_detail = source.refined_detail;
                r.display_chroma = source.display_chroma;
            }
            Self::Advanced(i) => crate::advanced::reset(&mut r.advanced, i),
            Self::Wheel(i) => crate::advanced::reset_wheel(&mut r.advanced, i),
            Self::Local(id, part) => crate::advanced::bypass_local(&mut r.advanced, id, part),
        }
        r
    }
    fn name(self) -> &'static str {
        match self {
            Self::Basic(i) => super::PANELS[i],
            Self::Advanced(i) => match i {
                0 => "Curve",
                1 => "Color Mixer",
                2 => "Color Grading",
                3 => "Effects",
                4 => "Masks",
                7 => "Split Toning",
                _ => "Corrections",
            },
            Self::Wheel(i) => [
                "Shadows grading",
                "Midtones grading",
                "Highlights grading",
                "Global grading",
            ][i],
            Self::Local(_, part) => match part {
                Part::Layer => "Mask or component",
                Part::Tone => "Local tone",
                Part::Color => "Local color",
                Part::Effects => "Local effects",
                Part::Detail => "Local detail",
                Part::Curve => "Local curve",
            },
        }
    }
}
#[derive(Default)]
pub(crate) struct Eyes {
    pub target: Option<Target>,
    pinned: bool,
}
impl Eyes {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn update(&mut self, focused: bool, down: bool, escape: bool) {
        if !focused || escape || (!down && !self.pinned) {
            self.clear();
        }
    }
    pub fn banner(&mut self, ui: &mut Ui, visible: bool) {
        let Some(target) = self.target else {
            return;
        };
        let area = ui.max_rect();
        // Float over the canvas to keep the photograph registered during comparison.
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("comparison-hint")
                .max_rect(area),
        );
        egui::Frame::popup(ui.style()).show(&mut overlay, |ui| {
            ui.set_max_width((area.width() - 24.).clamp(64., 340.));
            ui.horizontal_wrapped(|ui| {
                let message = if visible { "bypassed" } else { "updating…" };
                ui.colored_label(
                    crate::accent(),
                    format!("Preview only · {} {message}", target.name()),
                );
                if self.pinned
                    && ui
                        .button("Restore")
                        .on_hover_text("End comparison · Esc")
                        .clicked()
                {
                    self.clear();
                    ui.ctx().request_repaint();
                }
            });
        });
    }
    pub fn button(&mut self, ui: &mut Ui, target: Target, active: bool, can_reset: bool) -> bool {
        let (r, response) = ui.allocate_exact_size(vec2(22., 20.), egui::Sense::click());
        self.paint(ui, r, response, target, active, can_reset)
    }
    // Return true only on an explicit reset menu action.
    pub fn paint(
        &mut self,
        ui: &Ui,
        r: egui::Rect,
        response: egui::Response,
        target: Target,
        active: bool,
        can_reset: bool,
    ) -> bool {
        let (alt, down, focus) =
            ui.input(|i| (i.modifiers.alt, i.pointer.primary_down(), i.focused));
        if active
            && focus
            && response.is_pointer_button_down_on()
            && down
            && !alt
            && ui.input(|i| i.pointer.primary_pressed())
        {
            self.target = Some(target);
            self.pinned = false;
        }
        if active && focus && alt && response.clicked() {
            if self.target == Some(target) && self.pinned {
                self.clear();
            } else {
                self.target = Some(target);
                self.pinned = true;
            }
        }
        let bypass = self.target == Some(target);
        let c = if response.hovered() || bypass {
            crate::accent()
        } else if active {
            crate::fg()
        } else {
            crate::fg().gamma_multiply(0.35)
        };
        let p = ui.painter();
        let mid = r.center();
        if alt {
            p.rect_stroke(
                egui::Rect::from_center_size(mid, vec2(16., 9.)),
                5.,
                (1.3, c),
                egui::StrokeKind::Inside,
            );
            p.circle_filled(mid + vec2(if bypass { -3.5 } else { 3.5 }, 0.), 2.5, c);
        } else {
            for sign in [-1., 1.] {
                p.add(egui::Shape::line(
                    (-4..=4)
                        .map(|i| {
                            let x = i as f32 * 0.25;
                            mid + vec2(x * 7.5, sign * (1. - x * x) * 4.3)
                        })
                        .collect(),
                    (1.35, c),
                ));
            }
            p.circle_filled(mid, 2.4, c);
            if bypass {
                p.line_segment([mid - vec2(6., 7.), mid + vec2(6., 7.)], (2., c));
            }
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                active,
                format!("Compare {}", target.name()),
            )
        });
        let mut reset = false;
        if can_reset {
            response.context_menu(|ui| {
                if ui
                    .add_enabled(
                        active,
                        egui::Button::new(format!("Reset {}", target.name())),
                    )
                    .clicked()
                {
                    self.clear();
                    reset = true;
                    ui.close_menu();
                }
            });
        }
        let hint = if !active {
            "No active adjustments"
        } else if can_reset {
            "Hold to bypass · Alt/Option-click to pin preview only · right-click to reset"
        } else {
            "Hold to bypass · Alt/Option-click to pin preview only"
        };
        response.on_hover_text(hint);
        reset
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_and_focus_loss_restore_preview() {
        let mut e = Eyes {
            target: Some(Target::Basic(0)),
            pinned: false,
        };
        e.update(true, true, false);
        assert!(e.target.is_some());
        e.update(true, false, false);
        assert!(e.target.is_none());
        e.target = Some(Target::Advanced(4));
        e.pinned = true;
        e.update(true, false, false);
        assert!(e.target.is_some());
        e.update(false, true, false);
        assert!(e.target.is_none());
    }
    #[test]
    fn bypass_preserves_sensor_settings_and_other_panels() {
        let r = Recipe {
            recover: true,
            camera_colour: false,
            temperature: 21.,
            exposure: 1.75,
            process18: false,
            ..Default::default()
        };
        let light = Target::Basic(0).preview(&r);
        assert_eq!(light.exposure, 0.);
        assert_eq!(light.temperature, 21.);
        assert!(light.recover && !light.process18);
        let color = Target::Basic(1).preview(&r);
        assert_eq!(color.temperature, 0.);
        assert!(!color.camera_colour);
        assert_eq!(color.exposure, 1.75);
        assert_eq!((r.exposure, r.temperature), (1.75, 21.));
    }
    #[test]
    fn press_drag_release_and_alt_pin_follow_pointer_events() {
        let ctx = egui::Context::default();
        let mut eyes = Eyes::default();
        let target = Target::Advanced(4);
        let mut run = |x: f32, pressed: Option<bool>, alt: bool| {
            let pos = egui::pos2(x, 17.);
            let modifiers = egui::Modifiers {
                alt,
                ..Default::default()
            };
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    eyes.update(true, ctx.input(|i| i.pointer.primary_down()), false);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!eyes.button(ui, target, true, true));
                    });
                },
            );
            eyes.target
        };
        run(17., None, false);
        assert_eq!(run(17., Some(true), false), Some(target));
        assert_eq!(run(200., None, false), Some(target));
        assert_eq!(run(200., Some(false), false), None);
        run(17., Some(true), true);
        assert_eq!(run(17., Some(false), true), Some(target));
        assert_eq!(run(17., None, false), Some(target));
        run(17., Some(true), true);
        assert_eq!(run(17., Some(false), true), None);
    }
}
