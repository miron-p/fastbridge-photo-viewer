//! Client picks follow proof numbers across reordering and named edits.
use super::*;

impl Workspace {
    pub(super) fn favourite_controls(&mut self, ui: &mut egui::Ui) -> bool {
        if self.project.web.picks.is_empty() {
            ui.weak("No client favourites yet");
            return false;
        }
        let current = self.page.unwrap_or(0);
        let mut count = 0;
        let mut first = None;
        let mut last = None;
        let mut previous = None;
        let mut next = None;
        let mut position = None;
        for (index, item) in self.project.items.iter().enumerate() {
            if self.project.web.picked(item.id).is_none() {
                continue;
            }
            count += 1;
            first.get_or_insert(index);
            last = Some(index);
            if index < current {
                previous = Some(index);
            } else if index > current {
                next.get_or_insert(index);
            } else {
                position = Some(count);
            }
        }
        ui.separator();
        ui.strong(match position {
            Some(i) => format!("Client favourite {i} of {count}"),
            None => format!("{count} client favourites"),
        });
        let excluded = self.project.web.picks.len().saturating_sub(count);
        if excluded > 0 {
            ui.weak(format!("{excluded} removed from this project and excluded"));
        }
        if count == 0 {
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            let can_move = count > 1 || position.is_none();
            for (label, target) in [
                ("Previous pick", previous.or(last)),
                ("Next pick", next.or(first)),
            ] {
                if ui.add_enabled(can_move, egui::Button::new(label)).clicked()
                    && let Some(index) = target
                {
                    self.choose_frame(index);
                    self.view.prefs.pages = false;
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.button("Favourites to Workflow…")
            .on_hover_text("Use only the chosen versions in project order. The first favourite is the active edit. Private notes stay in Deliver.")
            .clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};

    #[test]
    fn favourites_follow_proof_numbers_in_compact_settings() {
        let ctx = egui::Context::default();
        let mut w = Workspace::default();
        w.include(
            vec!["first.jpg".into(), "second.jpg".into(), "last.jpg".into()],
            false,
        );
        w.project
            .choose(1, Some(("Print".into(), 23, "d".repeat(32))), true)
            .unwrap();
        w.project.web.picks.extend([
            ("P0004".into(), "Private note".into()),
            ("P0003".into(), String::new()),
            ("P0009".into(), "Removed".into()),
        ]);
        w.view.prefs.pages = true;
        w.dirty = false;
        let frame = |w: &mut Workspace, events: Vec<Event>| {
            let mut workflow = false;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 460.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::right("favourites-test")
                        .exact_width(206.)
                        .show(ctx, |ui| {
                            workflow |= w.favourite_controls(ui);
                        });
                },
            );
            (out, workflow)
        };
        let click = |w: &mut Workspace, label: &str| {
            let (out, _) = frame(w, vec![]);
            let pos = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let center = t.pos + t.galley.size() * 0.5;
                        s.clip_rect.contains(center).then_some(center)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing visible {label}"));
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(w, vec![Event::PointerMoved(pos), button(true)]);
            frame(w, vec![button(false)]).1
        };
        frame(&mut w, vec![]);
        click(&mut w, "Next pick");
        assert_eq!(w.page, Some(2));
        assert_eq!(w.reveal, w.page);
        assert!(!w.view.prefs.pages);
        click(&mut w, "Previous pick");
        assert_eq!(w.page, Some(3));
        click(&mut w, "Next pick");
        assert_eq!(w.page, Some(2));
        assert!(click(&mut w, "Favourites to Workflow…"));
        assert!(!w.dirty);
        let rows = w.project.workflow_rows(true);
        assert_eq!(
            rows.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            [4, 3]
        );
        let slots = rows.workflow_copies();
        let (version, check) = slots[0].as_ref().unwrap();
        assert_eq!(version, "Print");
        assert_eq!(check.as_ref().unwrap().digest, 23);
        assert!(slots[1].is_none());
        assert_eq!(w.project.items.len(), 4);
        w.move_frame(3, 0);
        assert_eq!(w.project.workflow_rows(true).items[0].id, 3);
        w.project.web.picks.clear();
        assert!(w.project.workflow_rows(true).workflow_source().is_err());
    }
}
