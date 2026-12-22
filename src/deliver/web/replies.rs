use super::*;

struct Row {
    key: String,
    photo: Option<String>,
    previous: Option<String>,
    incoming: String,
    selected: bool,
}

impl Row {
    fn can_change(&self) -> bool {
        self.photo.is_some()
            && self
                .previous
                .as_ref()
                .is_none_or(|old| old != &self.incoming && !self.incoming.trim().is_empty())
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let photo = self.photo.as_deref().unwrap_or("Removed from project");
        ui.add(
            egui::Label::new(egui::RichText::new(format!("{} · {photo}", self.key)).strong())
                .truncate(),
        )
        .on_hover_text(photo);
        if let Some(old) = &self.previous {
            ui.label(format!("Saved · {}", note(old)));
        }
        ui.label(format!("Incoming · {}", note(&self.incoming)));
        if self.can_change() {
            let action = if self.previous.is_some() {
                "Update note"
            } else {
                "Add favourite"
            };
            ui.checkbox(&mut self.selected, action);
        } else if self.photo.is_none() {
            ui.weak("Skipped");
        } else if self.previous.as_ref() == Some(&self.incoming) {
            ui.weak("Already saved");
        } else {
            ui.weak("Keeping the saved note");
        }
        ui.separator();
    }
}

fn note(text: &str) -> &str {
    if text.trim().is_empty() {
        "No note"
    } else {
        text
    }
}

pub(in crate::deliver) struct ReplyReview {
    project: String,
    rows: Vec<Row>,
    page: usize,
}

impl ReplyReview {
    pub(super) fn new(project: &Project, reply: Reply) -> Self {
        let active: HashMap<_, _> = project
            .items
            .iter()
            .map(|item| (id(item.id), item))
            .collect();
        let mut rows: Vec<_> = reply
            .picks
            .into_iter()
            .map(|(key, incoming)| {
                let photo = active.get(&key).map(|item| item.display_label());
                let previous = project.web.picks.get(&key).cloned();
                let selected = photo.is_some() && previous.is_none();
                Row {
                    key,
                    photo,
                    previous,
                    incoming,
                    selected,
                }
            })
            .collect();
        // Bring conflicts and removed proofs to the front of a long reply.
        rows.sort_by_key(|r| (r.selected, r.photo.is_some() && !r.can_change()));
        Self {
            project: reply.project,
            rows,
            page: 0,
        }
    }

    pub(super) fn apply(self, project: &mut Project) -> Result<usize> {
        let active: HashSet<_> = project.items.iter().map(|item| id(item.id)).collect();
        let selected = self
            .rows
            .into_iter()
            .filter(|row| row.selected && row.can_change())
            .collect::<Vec<_>>();
        if self.project != project.web.id
            || selected.iter().any(|r| {
                !active.contains(&r.key) || project.web.picks.get(&r.key) != r.previous.as_ref()
            })
        {
            return Err("The project changed. Import the client list again.".into());
        }
        let count = selected.len();
        project
            .web
            .picks
            .extend(selected.into_iter().map(|r| (r.key, r.incoming)));
        Ok(count)
    }

    fn dialog(&mut self, ctx: &egui::Context) -> Option<bool> {
        const PAGE: usize = 32;
        let screen = ctx.screen_rect();
        let mut decision = None;
        let modal = egui::Modal::new("client-reply-review".into()).show(ctx, |ui| {
            ui.set_width((screen.width() - 52.).clamp(240., 600.));
            let top = ui.cursor().top();
            ui.heading("Review client favourites");
            let added = self
                .rows
                .iter()
                .filter(|r| r.selected && r.previous.is_none())
                .count();
            let updates = self
                .rows
                .iter()
                .filter(|r| r.selected && r.previous.is_some())
                .count();
            let removed = self.rows.iter().filter(|r| r.photo.is_none()).count();
            ui.label(format!(
                "{added} to add · {updates} notes to update · {removed} removed proofs skipped"
            ));
            ui.small("Saved notes stay unchanged unless you select Update note.");
            let pages = self.rows.len().div_ceil(PAGE);
            if pages > 1 {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.page > 0, egui::Button::new("Previous"))
                        .clicked()
                    {
                        self.page -= 1;
                    }
                    ui.label(format!("{} / {pages}", self.page + 1));
                    if ui
                        .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                        .clicked()
                    {
                        self.page += 1;
                    }
                });
            }
            let height = (screen.height() - (ui.cursor().top() - top) - 100.).clamp(60., 460.);
            egui::ScrollArea::vertical()
                .id_salt(("reply-rows", self.page))
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| {
                    for row in self.rows.iter_mut().skip(self.page * PAGE).take(PAGE) {
                        ui.push_id(&row.key.clone(), |ui| row.draw(ui));
                    }
                });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() {
                    decision = Some(false);
                }
                if ui
                    .add_enabled(added + updates > 0, egui::Button::new("Merge selected"))
                    .clicked()
                {
                    decision = Some(true);
                }
            });
        });
        if modal.should_close() {
            Some(false)
        } else {
            decision
        }
    }
}

impl Workspace {
    pub(in crate::deliver) fn show_reply_review(&mut self, ctx: &egui::Context) -> bool {
        if let Some(started) = self.reply_paste.take()
            && self.view.base == 3
            && self.reply_review.is_none()
        {
            // Only consume the requested reply. Never poll the clipboard while browsing.
            let pasted = ctx.input_mut(|input| {
                let index = input
                    .events
                    .iter()
                    .position(|event| matches!(event, egui::Event::Paste(_)))?;
                let egui::Event::Paste(text) = input.events.remove(index) else {
                    return None;
                };
                Some(text)
            });
            if let Some(text) = pasted {
                match self.project.web.read_reply(text.trim().as_bytes()) {
                    Ok(reply) => {
                        self.reply_review = Some(Box::new(ReplyReview::new(&self.project, reply)))
                    }
                    Err(e) => self.note = e,
                }
            } else if started.elapsed() < std::time::Duration::from_secs(1) {
                self.reply_paste = Some(started);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return true;
            } else {
                self.note =
                    "No text received. Copy the client’s choices or import their JSON file.".into();
            }
        }
        let Some(review) = self.reply_review.as_mut() else {
            return false;
        };
        if let Some(merge) = review.dialog(ctx) {
            let review = self.reply_review.take().unwrap();
            if merge {
                match review.apply(&mut self.project) {
                    Ok(n) => {
                        self.dirty |= n > 0;
                        self.note =
                            format!("Merged {n} client selections into the private project.");
                    }
                    Err(e) => self.note = e,
                }
            }
            ctx.request_repaint();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Project, ReplyReview) {
        let mut p = Project::default();
        p.web.id = "e".repeat(32);
        p.include(
            (1..=5)
                .map(|i| PathBuf::from(format!("photo-{i}.jpg")))
                .collect(),
            false,
        );
        p.items.remove(2);
        p.web.picks = BTreeMap::from([
            (id(1), "Existing note".into()),
            (id(4), "Keep me".into()),
            (id(5), "Earlier choice".into()),
        ]);
        let reply = Reply {
            project: p.web.id.clone(),
            revision: 1,
            picks: BTreeMap::from([
                (id(1), "New note".into()),
                (id(2), "".into()),
                (id(3), "Deleted".into()),
                (id(4), "".into()),
            ]),
        };
        let review = ReplyReview::new(&p, reply);
        (p, review)
    }

    #[test]
    fn only_selected_changes_apply_and_empty_notes_never_clear_saved_notes() {
        for update in [false, true] {
            let (mut p, mut review) = fixture();
            assert_eq!(review.rows.iter().filter(|r| r.selected).count(), 1);
            for row in &mut review.rows {
                if row.key == id(1) {
                    row.selected = update;
                }
                if row.key == id(3) || row.key == id(4) {
                    assert!(!row.can_change());
                }
            }
            assert_eq!(review.apply(&mut p).unwrap(), 1 + usize::from(update));
            assert_eq!(
                p.web.picked(1),
                Some(if update { "New note" } else { "Existing note" })
            );
            assert_eq!(p.web.picked(2), Some(""));
            assert_eq!(p.web.picked(3), None);
            assert_eq!(p.web.picked(4), Some("Keep me"));
            assert_eq!(p.web.picked(5), Some("Earlier choice"));
        }
    }

    #[test]
    fn changed_project_aborts_the_whole_merge() {
        let (mut p, mut review) = fixture();
        review
            .rows
            .iter_mut()
            .find(|r| r.key == id(1))
            .unwrap()
            .selected = true;
        p.web.picks.insert(id(1), "Other edit".into());
        let before = p.web.picks.clone();
        assert!(review.apply(&mut p).is_err());
        assert_eq!(before, p.web.picks);
    }

    #[test]
    fn compact_reply_review_allows_escape_without_committing() {
        let (project, review) = fixture();
        let before = project.web.picks.clone();
        let mut w = Workspace {
            project,
            reply_review: Some(Box::new(review)),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.));
        let frame = |w: &mut Workspace, key: Option<egui::Key>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: key
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        })
                        .collect(),
                    ..Default::default()
                },
                |ctx| {
                    w.show_reply_review(ctx);
                },
            )
        };
        frame(&mut w, None);
        frame(&mut w, None);
        let output = frame(&mut w, Some(egui::Key::Enter));
        assert!(w.reply_review.is_some());
        for label in ["Cancel", "Merge selected", "Update note"] {
            assert!(
                output.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                        screen.contains_rect(r) && s.clip_rect.contains_rect(r)
                    }
                    _ => false,
                }),
                "Missing {label}"
            );
        }
        frame(&mut w, Some(egui::Key::Escape));
        assert!(w.reply_review.is_none() && !w.dirty);
        assert_eq!(w.project.web.picks, before);
    }
}
