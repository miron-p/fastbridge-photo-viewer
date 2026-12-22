//! Verify interruption, history and Done against a disposable photo and catalog.
use crate::{
    Photo,
    develop::{self, Editor, Recipe},
    egui::{self, Event, Key, Modifiers},
};
use std::{path::Path, sync::Arc};

enum Step {
    Undo,
    Redo,
    Paint(u8),
    Escape,
    Release,
    Restore,
    Done,
    Saving,
}

pub(super) struct Check {
    area: egui::Rect,
    recipe: Recipe,
    pixels: Arc<egui::ColorImage>,
    step: Step,
    sent: bool,
}

impl Check {
    pub(super) fn new(editor: &Editor, area: egui::Rect) -> Self {
        let home = std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("Isolated profile required");
        assert_eq!(
            editor.file.parent().unwrap().canonicalize().unwrap(),
            Path::new(&home).join("photos").canonicalize().unwrap()
        );
        assert_eq!(editor.state.undo.len(), 1);
        Self {
            area,
            recipe: editor.recipe.clone(),
            pixels: editor.mirror_source().unwrap(),
            step: Step::Undo,
            sent: false,
        }
    }

    fn key(input: &mut egui::RawInput, key: Key) {
        let modifiers = if matches!(key, Key::Z | Key::Y | Key::S) {
            Modifiers::COMMAND | Modifiers::CTRL
        } else {
            Modifiers::NONE
        };
        input.modifiers = modifiers;
        for pressed in [true, false] {
            input.events.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }

    pub(super) fn input(&mut self, input: &mut egui::RawInput) {
        if self.sent {
            return;
        }
        self.sent = true;
        match self.step {
            Step::Paint(_) | Step::Release => {
                let i = if let Step::Paint(i) = self.step {
                    i
                } else {
                    12
                };
                let pos = self.area.min + self.area.size() * egui::vec2(0.2 + 0.04 * i as f32, 0.4);
                input.events.push(Event::PointerMoved(pos));
                if i == 4 {
                    Self::key(input, Key::Enter);
                }
                if i == 8 {
                    Self::key(input, Key::S);
                }
                if i == 0 || matches!(self.step, Step::Release) {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: i == 0,
                        modifiers: Default::default(),
                    });
                }
            }
            Step::Restore | Step::Saving => {}
            _ => {
                let key = match self.step {
                    Step::Undo => Key::Z,
                    Step::Redo => Key::Y,
                    Step::Escape => Key::Escape,
                    Step::Done => Key::Enter,
                    _ => unreachable!(),
                };
                Self::key(input, key);
            }
        }
    }

    pub(super) fn frame(&mut self, editor: &Editor) {
        if !self.sent {
            return;
        }
        let matches = || {
            assert!(editor.recipe == self.recipe, "Wrong recipe");
            assert_eq!(editor.state.undo.len(), 1);
            assert!(editor.state.redo.is_empty());
            assert!(
                editor.mirror_source().unwrap() == self.pixels,
                "Wrong restored pixels"
            );
        };
        self.step = match self.step {
            Step::Undo => {
                assert_eq!(editor.recipe.advanced.mask_at(0).strokes(), 8);
                assert_eq!(editor.state.redo.len(), 1);
                if !editor.settled_for_test() {
                    return;
                }
                assert!(
                    editor.mirror_source().unwrap() != self.pixels,
                    "No visible adjustment to undo"
                );
                Step::Redo
            }
            Step::Redo => {
                if !editor.settled_for_test() {
                    return;
                }
                matches();
                Step::Paint(0)
            }
            Step::Paint(i) => {
                assert!(
                    !editor.saved && !editor.output.visible(),
                    "Partial stroke dispatched"
                );
                assert!(editor.state.mask_gesture().is_some());
                assert_eq!(editor.recipe.advanced.mask_at(0).strokes(), 10);
                if i < 12 {
                    Step::Paint(i + 1)
                } else {
                    Step::Escape
                }
            }
            Step::Escape => {
                assert!(editor.state.mask_gesture().is_none());
                assert!(
                    editor.recipe == self.recipe,
                    "Escape retained a partial stroke"
                );
                Step::Release
            }
            Step::Release => Step::Restore,
            Step::Restore => {
                if !editor.settled_for_test() {
                    return;
                }
                matches();
                Step::Done
            }
            Step::Done | Step::Saving => {
                assert!(editor.saved, "Done failed: {}", editor.status);
                Step::Saving
            }
        };
        self.sent = false;
    }

    pub(super) fn done(&self, file: &Path, photo: &Photo) {
        assert!(matches!(self.step, Step::Done | Step::Saving));
        assert!(
            develop::saved_recipe(file).unwrap() == self.recipe,
            "Saved recipe changed"
        );
        assert_eq!(photo.detail, "ADJUSTED");
        let mut expected = image::RgbaImage::from_fn(
            self.pixels.width() as u32,
            self.pixels.height() as u32,
            |x, y| image::Rgba(self.pixels[(x as usize, y as usize)].to_array()),
        );
        if expected.dimensions() != photo.img.dimensions() {
            let edge = photo.img.width().max(photo.img.height());
            expected = image::DynamicImage::ImageRgba8(expected)
                .thumbnail(edge, edge)
                .into_rgba8();
        }
        assert!(
            &expected == photo.img.as_ref(),
            "Browse received different pixels"
        );
        println!("BRUSH_RECOVERED");
    }
}
