//! Small, explicit relative edits. No catalog reads until an action is pressed.
use super::*;
use crate::develop::batch::Paste;

#[derive(Default)]
pub(super) struct Controls {
    open: bool,
    previous: Option<Box<Previous>>,
    notice: String,
}

// Keep only the last committed settings. No decoded image, live editor
// reference or database lookup is needed when the source goes offline.
struct Previous {
    file: PathBuf,
    version: Option<String>,
    recipe: develop::Recipe,
}

impl Previous {
    fn label(&self) -> String {
        format!(
            "{} · {}",
            name(&self.file),
            self.version.as_deref().unwrap_or("Working edit")
        )
    }

    fn review(&self, mut files: Vec<PathBuf>) -> Result<Box<Paste>, String> {
        files.retain(|p| p != &self.file);
        if files.is_empty() {
            return Err("Select another photo to receive these settings.".into());
        }
        let mut paste = Box::new(Paste::globals(self.recipe.clone(), files));
        paste.previous_label = Some(self.label());
        Ok(paste)
    }
}

impl Controls {
    fn remember(&mut self, file: &Path, version: Option<String>, recipe: develop::Recipe) {
        self.previous = Some(Box::new(Previous {
            file: file.to_owned(),
            version,
            recipe,
        }));
        self.notice.clear();
    }
}

impl Navigation {
    pub(crate) fn collect_saved_settings(&mut self, editor: &mut develop::Editor) {
        if let Some(copy) = editor.named.saved_for_quick.take() {
            let (label, recipe) = *copy;
            self.quick.remember(&editor.file, Some(label), recipe);
        }
        // Done also closes an unchanged master after Save version.
        if editor.saved
            && !editor.finishing
            && (editor.recipe != editor.initial_display || self.quick.previous.is_none())
        {
            self.quick
                .remember(&editor.file, None, editor.recipe.clone());
        }
    }

    pub(crate) fn check_previous(&self, file: &Path, label: &str, ev: f32) {
        let saved = self
            .quick
            .previous
            .as_ref()
            .expect("Missing saved settings");
        assert_eq!(saved.file, file);
        assert_eq!(saved.version.as_deref(), Some(label));
        assert_eq!(saved.recipe.exposure, ev);
    }
}

impl Browser {
    fn previous_settings(&mut self) -> Result<String, String> {
        let source = self
            .nav
            .quick
            .previous
            .as_ref()
            .ok_or("Save an edit in Develop first.")?;
        self.paste_plan = Some(source.review(self.selection())?);
        Ok(format!("Previous settings from {}", source.label()))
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
        match self.nav.quick.actions(ui, n, enabled) {
            Some(Action::Adjust(values)) => {
                self.nav.quick.notice = self.quick_apply(values).unwrap_or_else(|e| e)
            }
            Some(Action::Previous) => {
                self.nav.quick.notice = self.previous_settings().unwrap_or_else(|e| e)
            }
            Some(Action::Undo) => {
                self.nav.quick.notice.clear();
                self.request_restore();
            }
            None => {}
        }
        if !self.nav.quick.notice.is_empty() {
            ui.small(&self.nav.quick.notice);
        }
        ui.separator();
    }
}

#[test]
fn previous_uses_the_saved_copy_without_reopening_the_source() {
    let source = PathBuf::from("offline/portrait.NEF");
    let targets = [PathBuf::from("first.ARW"), PathBuf::from("second.CR2")];
    let mut quick = Controls::default();
    let mut recipe = develop::Recipe::default();
    recipe.exposure = 0.75;
    recipe.turns = 1;
    quick.remember(&source, Some("Warm".into()), recipe);
    let previous = quick.previous.unwrap();
    assert!(previous.review(vec![source.clone()]).is_err());
    let plan = previous
        .review(vec![targets[0].clone(), source, targets[1].clone()])
        .unwrap();
    assert_eq!(plan.previous_label.as_deref(), Some("portrait.NEF · Warm"));
    plan.check_previous_plan(&targets, 0.75);
}

#[derive(Debug, PartialEq)]
enum Action {
    Adjust([f32; 3]),
    Previous,
    Undo,
}

impl Controls {
    fn actions(&self, ui: &mut Ui, n: usize, enabled: bool) -> Option<Action> {
        let mut action = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (title, minus, plus, index, step) in [
                    ("Exposure", "−⅓ EV", "+⅓ EV", 0, 1.0 / 3.0),
                    ("Shadows", "−5", "+5", 1, 5.0),
                    ("Warmth", "−5", "+5", 2, 5.0),
                ] {
                    // Reserve the entire group before wrapping so the plus
                    // button stays beside its label even in a narrow grid.
                    let width = if index == 0 { 182. } else { 145. };
                    let size = vec2(width, ui.spacing().interact_size.y);
                    ui.allocate_ui_with_layout(
                        size,
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(title);
                            for (label, sign) in [(minus, -1.), (plus, 1.)] {
                                let change = step * sign;
                                let hint = if index == 0 {
                                    format!("Add {change:+.2} EV to each of {n} photos")
                                } else {
                                    format!("Adjust {title} by {change:+.0} on each of {n} photos")
                                };
                                if ui.button(label).on_hover_text(hint).clicked() {
                                    let mut values = [0.; 3];
                                    values[index] = change;
                                    action = Some(Action::Adjust(values));
                                }
                            }
                        },
                    );
                }
                let source = self.previous.as_deref();
                if ui
                    .add_enabled(source.is_some(), egui::Button::new("Previous…"))
                    .on_disabled_hover_text("Save an edit in Develop first")
                    .on_hover_text(format!(
                        "Review global settings from {} before replacing selected edits",
                        source.map(Previous::label).unwrap_or_default()
                    ))
                    .clicked()
                {
                    action = Some(Action::Previous);
                }
                if ui
                    .button("Undo batch…")
                    .on_hover_text("Review undo of the last settings batch across folders")
                    .clicked()
                {
                    action = Some(Action::Undo);
                }
            });
        });

        action
    }
}

#[test]
fn narrow_quick_controls_are_visible_and_target_the_right_slider() {
    use egui::{Context, Event, PointerButton, Pos2, RawInput};
    let mut quick = Controls::default();
    quick.remember(
        Path::new("source.NEF"),
        Some("Warm".into()),
        Default::default(),
    );
    for width in [228., 320., 460., 900.] {
        let ctx = Context::default();
        let frame = |events| {
            let mut action = None;
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(width, 230.));
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        action = quick.actions(ui, 3, true);
                    });
                },
            );
            (out, action)
        };
        frame(vec![]);
        for (text, index, expected) in [
            ("+⅓ EV", 0, Action::Adjust([1. / 3., 0., 0.])),
            ("+5", 0, Action::Adjust([0., 5., 0.])),
            ("−5", 1, Action::Adjust([0., 0., -5.])),
            ("Previous…", 0, Action::Previous),
            ("Undo batch…", 0, Action::Undo),
        ] {
            let pos = frame(vec![])
                .0
                .shapes
                .iter()
                .filter_map(|s| {
                    let egui::Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    if t.galley.text() != text {
                        return None;
                    }
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        s.clip_rect.contains_rect(rect) && rect.right() <= width,
                        "{width} {text} {rect:?}"
                    );
                    Some(rect.center())
                })
                .nth(index)
                .unwrap_or_else(|| panic!("Missing {text} at {width}"));
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![Event::PointerMoved(pos), click(true)]);
            assert_eq!(
                frame(vec![click(false)]).1,
                Some(expected),
                "{width} {text}"
            );
        }
    }
}
