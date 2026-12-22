//! A settings review may watch one specific Develop session. Hold no source
//! images, editor or rendering jobs alive. Only the destination can apply.
use super::*;
use std::sync::{Arc, Weak, atomic::AtomicBool};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Status {
    Current,
    Changed,
    Busy,
    Ended,
}
pub(super) struct Peer {
    session: Weak<AtomicBool>,
    branch: Option<Weak<()>>,
    status: Status,
    follow: bool,
    refresh: bool,
    updated: bool,
}

impl Transfer {
    pub(crate) fn watch(&mut self, editor: &Editor) {
        self.peer = Some(Peer {
            session: Arc::downgrade(&editor.cancel),
            branch: editor
                .named
                .branch
                .as_ref()
                .map(|b| Arc::downgrade(&b.session)),
            status: Status::Current,
            follow: false,
            refresh: false,
            updated: false,
        });
    }

    pub(crate) fn observe(&mut self, editor: Option<&Editor>) {
        let Some(peer) = &mut self.peer else {
            return;
        };
        if peer.status == Status::Ended {
            return;
        }
        let Some(src) = editor.filter(|e| {
            self.origin.as_ref() == Some(&e.file)
                && peer.session.ptr_eq(&Arc::downgrade(&e.cancel))
                && match (&peer.branch, &e.named.branch) {
                    (None, None) => true,
                    (Some(id), Some(b)) => id.ptr_eq(&Arc::downgrade(&b.session)),
                    _ => false,
                }
        }) else {
            peer.status = Status::Ended;
            peer.refresh = false;
            peer.follow = false;
            return;
        };
        if !src.can_transfer_settings() {
            peer.status = Status::Busy;
            return;
        }
        let refresh = std::mem::take(&mut peer.refresh);
        if self.source == src.recipe {
            peer.status = Status::Current;
        } else if refresh || peer.follow {
            self.source.clone_from(&src.recipe);
            // Reuse a result only when the exact destination recipe stays the
            // same. A change to an unchecked group needs no RAW render.
            if let Some((previous, target, _)) = &mut self.plan.one
                && !(self.plan.fields.pick[10] && self.source.advanced.uses_depth())
                && self.plan.fields.merge(previous, target)
                    == self.plan.fields.merge(&self.source, target)
            {
                previous.clone_from(&self.source);
                peer.status = Status::Current;
                return;
            }
            // Keep the selected groups and offsets, invalidate any placement approval.
            if self.refresh_preview.is_some() || !self.showing_target && self.plan.one.is_some() {
                self.refresh_preview =
                    Some(std::time::Instant::now() + std::time::Duration::from_millis(180));
            }
            self.plan.one = None;
            self.showing_target = true;
            peer.status = Status::Current;
            peer.updated = true;
        } else {
            peer.status = Status::Changed;
        }
    }

    pub(super) fn source_bar(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(peer) = &mut self.peer else {
            return true;
        };
        let updated = std::mem::take(&mut peer.updated);
        ui.horizontal_wrapped(|ui| {
            if peer.status != Status::Ended
                && ui
                    .checkbox(&mut peer.follow, "Follow edits")
                    .on_hover_text(
                        "Refresh after each source edit. Apply settings commits the result here.",
                    )
                    .changed()
            {
                ui.ctx().request_repaint();
            }
            match peer.status {
                Status::Ended => {
                    ui.small("Source closed or switched. This review keeps the last snapshot.");
                }
                Status::Busy if peer.follow => {
                    ui.small("Waiting for the source edit to finish.");
                }
                Status::Busy => {
                    ui.small("Source busy. Reviewing a snapshot.");
                }
                Status::Changed => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Source changed. Reviewing a snapshot.",
                    );
                    if ui.small_button("Refresh source").clicked() {
                        peer.refresh = true;
                        ui.ctx().request_repaint();
                    }
                }
                Status::Current if peer.follow => {
                    ui.small("Following source edits until you apply or cancel.");
                }
                Status::Current => {
                    ui.small("Snapshot taken from the other Develop window.");
                }
            }
        });
        if updated {
            ui.ctx().request_repaint();
        }
        !updated && !peer.refresh && (!peer.follow || peer.status == Status::Current)
    }
}
