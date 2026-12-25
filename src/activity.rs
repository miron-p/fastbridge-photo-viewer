//! Global transfer controls. Job lifetime is independent of the current workspace.
use crate::{Browser, egui, ingest};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Pause,
    Resume,
    Stop,
    Details,
    Dismiss,
    Retry,
}
pub(crate) struct Row {
    pub label: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub paused: bool,
    pub failed: bool,
    pub can_pause: bool,
    pub queued: bool,
    pub finished: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Id {
    Import(u64),
    Export(u64),
}

#[derive(Default)]
pub(crate) struct Jobs {
    imports: Vec<(u64, Box<ingest::Dialog>)>,
    serial: u64,
    show: bool,
    prompt: bool,
    scheduled: Option<Vec<Id>>,
    pub intercepted: bool,
    notice: String,
    clear: bool,
}

impl Jobs {
    fn rows(&self, exports: Vec<(u64, Row)>) -> Vec<(Id, Row)> {
        let mut rows: Vec<_> = self
            .imports
            .iter()
            .map(|(id, d)| (Id::Import(*id), d.row()))
            .chain(exports.into_iter().map(|(id, r)| (Id::Export(id), r)))
            .collect();
        rows.sort_by_key(|(_, r)| (r.finished, !r.failed));
        rows
    }
    fn running(&self) -> bool {
        self.imports.iter().any(|(_, d)| d.running())
    }
}
#[derive(PartialEq, Debug)]
enum Schedule {
    Wait,
    Close,
    Cancel,
}
fn schedule(ids: &[Id], rows: &[(Id, Row)]) -> Schedule {
    if rows.iter().any(|(id, r)| !r.finished && !ids.contains(id))
        || ids
            .iter()
            .any(|key| !rows.iter().any(|(id, r)| id == key && !r.failed))
    {
        Schedule::Cancel
    } else if rows.iter().any(|(_, r)| !r.finished) {
        Schedule::Wait
    } else {
        Schedule::Close
    }
}
impl Browser {
    fn active_ids(&self) -> Vec<Id> {
        self.activity
            .imports
            .iter()
            .filter(|(_, d)| d.running())
            .map(|(id, _)| Id::Import(*id))
            .chain(
                self.desk
                    .export_dialog
                    .rows()
                    .into_iter()
                    .filter(|(_, r)| !r.finished)
                    .map(|(id, _)| Id::Export(id)),
            )
            .collect()
    }
    pub(crate) fn detach_import(&mut self, ctx: &egui::Context) {
        if !self.ingest.detach_ready() {
            return;
        }
        let mut job = std::mem::take(&mut self.ingest);
        job.transfer_watcher(&mut self.ingest);
        self.ingest.defaults = job.defaults.clone();
        job.detach();
        self.activity.serial += 1;
        self.activity
            .imports
            .push((self.activity.serial, Box::new(job)));
        ctx.request_repaint();
    }
    pub(crate) fn request_app_quit(&mut self, ctx: &egui::Context) {
        if self.check_running_jobs(ctx) {
            return;
        }
        if let Some(editor) = self.editor.as_mut() {
            editor.request_quit();
        } else {
            self.close_window(ctx);
        }
        ctx.request_repaint();
    }
    pub(crate) fn check_running_jobs(&mut self, ctx: &egui::Context) -> bool {
        if !self.activity.running()
            && !self
                .desk
                .export_dialog
                .rows()
                .iter()
                .any(|(_, r)| !r.finished)
        {
            return false;
        }
        self.activity.prompt = true;
        self.activity.intercepted = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.request_repaint();
        true
    }
    pub(crate) fn activity_begin(&mut self, ctx: &egui::Context) {
        self.activity.intercepted = false;
        if self.activity.prompt {
            ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                    self.activity.prompt = false;
                }
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            });
        }
        #[cfg(windows)]
        if !self.smoke && self.bench.is_none() {
            let allow = self.editor.is_none()
                && self.studio_allows_review()
                && !self.settings
                && !self.activity.prompt
                && !self.desk.export_dialog.visible()
                && !self.ingest.visible()
                && !ctx.wants_keyboard_input()
                && !ctx.input(|i| i.pointer.is_decidedly_dragging());
            self.ingest.arrivals(ctx, allow);
        }
        self.desk.export_dialog.poll_background(ctx);
        for (_, job) in &mut self.activity.imports {
            if job.running() {
                job.poll_background(ctx);
            }
        }
        let rows = self.activity.rows(self.desk.export_dialog.rows());
        if self.editor.is_none() && ctx.input(|i| i.viewport().close_requested()) {
            self.check_running_jobs(ctx);
        }
        if rows.is_empty() && self.activity.scheduled.is_none() && self.activity.notice.is_empty() {
            return;
        }
        if let Some(ids) = &self.activity.scheduled {
            let finishing = self
                .editor
                .as_ref()
                .is_some_and(|e| e.saved || e.finishing || e.roll.close);
            let state = if (self.editor.is_some() && !finishing)
                || self.org.pending > 0
                || self.ingest.visible()
                || self.desk.export_dialog.visible()
            {
                Schedule::Cancel
            } else {
                match schedule(ids, &rows) {
                    Schedule::Close if finishing => Schedule::Wait,
                    state => state,
                }
            };
            if state != Schedule::Wait {
                self.activity.scheduled = None;
                if state == Schedule::Close {
                    self.close_window(ctx);
                } else {
                    self.activity.notice =
                        "Scheduled quit cancelled. Check your jobs before closing.".into();
                }
            }
        }
        let active = rows.iter().filter(|(_, r)| !r.finished).count();
        let failures = rows.iter().filter(|(_, r)| r.failed && r.finished).count();
        if active > 0 {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        let mut open = None;
        if self.editor.is_none()
            && !self.ingest.visible()
            && !self.desk.export_dialog.visible()
            && !self.settings
            && !self.activity.prompt
            && self.activity.scheduled.is_none()
            && self.studio_allows_review()
        {
            open = self
                .activity
                .imports
                .iter()
                .find(|(_, d)| !d.running() && d.wants_review())
                .map(|(id, _)| *id);
        }
        if let Some(id) = open {
            self.restore_import(id);
            ctx.request_repaint();
        }
        if active > 0 || self.activity.scheduled.is_some() {
            egui::TopBottomPanel::top("transfer_header").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(23.);
                    let title = if failures > 0 {
                        format!("Jobs · {failures} need attention")
                    } else if active > 0 {
                        format!("Jobs ({active})")
                    } else {
                        format!("Jobs · {} finished", rows.len())
                    };
                    if ui
                        .selectable_label(self.activity.show, egui::RichText::new(title).size(15.))
                        .clicked()
                    {
                        self.activity.show = !self.activity.show;
                    }
                    if self.activity.scheduled.is_some() {
                        if ui.button("Cancel scheduled quit").clicked() {
                            self.activity.scheduled = None;
                        }
                    } else if !self.activity.notice.is_empty() {
                        if ui.button(&self.activity.notice).clicked() {
                            self.activity.notice.clear();
                        }
                    }
                    if active == 0 && self.activity.scheduled.is_none() {
                        if ui.button("Dismiss finished").clicked() {
                            self.activity.clear = true;
                        }
                    } else {
                        let n = active.min(if ui.available_width() > 560. { 2 } else { 1 });
                        let w = ((ui.available_width() - 68.) / n.max(1) as f32 - 10.).clamp(96., 365.);
                        for (id, r) in rows.iter().take(n) {
                            ui.push_id(id, |ui| {
                                let fraction = r.progress.unwrap_or(0.).clamp(0., 1.);
                                let pct = if r.paused {
                                    "Paused".into()
                                } else if r.progress.is_some() {
                                    format!("{:.0}%", fraction * 100.)
                                } else {
                                    "Working".into()
                                };
                                let text = if let Id::Import(_) = id {
                                    "Import"
                                } else {
                                    "Export"
                                };
                                let bar = egui::ProgressBar::new(fraction)
                                    .desired_width(w)
                                    .desired_height(18.)
                                    .text(egui::RichText::new(format!("{text}   {pct}")).size(14.));
                                if ui
                                    .add(bar)
                                    .interact(egui::Sense::click())
                                    .on_hover_text(&r.detail)
                                    .clicked()
                                {
                                    self.activity.show = true;
                                }
                            });
                        }
                        if active > n && ui.button(format!("+{}", active - n)).clicked() {
                            self.activity.show = true;
                        }
                    }
                });
            });
        } else {
            egui::TopBottomPanel::bottom("finished_jobs_status")
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                    let title = if failures > 0 {
                        format!("Jobs · {failures} need attention")
                    } else if !self.activity.notice.is_empty() {
                        self.activity.notice.clone()
                    } else {
                        format!("Jobs · {} finished", rows.len())
                    };
                    if ui.button(title).clicked() {
                        if rows.is_empty() { self.activity.notice.clear(); }
                        else { self.activity.show = !self.activity.show; }
                    }
                    if rows.iter().any(|(_, row)| row.finished && !row.failed)
                        && ui.button("Dismiss finished").clicked()
                    {
                        self.activity.clear = true;
                    }
                    });
                });
        }
        if self.activity.clear {
            self.activity.clear = false;
            for (id, _) in rows.iter().filter(|(_, r)| r.finished && !r.failed) {
                self.job_action(*id, Action::Dismiss);
            }
            ctx.request_repaint();
        }
        if self.activity.show && !rows.is_empty() {
            let mut shown = true;
            let mut action = None;
            egui::Window::new("Jobs")
                .id(egui::Id::new("transfer_jobs"))
                .open(&mut shown)
                .default_width(430.)
                .default_pos(egui::pos2(12., 38.))
                .resizable(true)
                .collapsible(false)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((ctx.screen_rect().height() - 140.).max(120.))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let paused =
                                    rows.iter().filter(|(_, r)| !r.finished && r.paused).count();
                                let queued = rows.iter().filter(|(_, r)| r.queued).count();
                                ui.label(format!(
                                    "{} active   {queued} queued   {paused} paused",
                                    active.saturating_sub(paused + queued)
                                ));
                                for (pause, label) in [(true, "Pause all"), (false, "Resume all")] {
                                    let eligible =
                                        |r: &Row| !r.finished && r.can_pause && r.paused != pause;
                                    if ui
                                        .add_enabled(
                                            rows.iter().any(|(_, r)| eligible(r)),
                                            egui::Button::new(label),
                                        )
                                        .clicked()
                                    {
                                        for (id, r) in &rows {
                                            if eligible(r) {
                                                self.job_action(
                                                    *id,
                                                    if pause {
                                                        Action::Pause
                                                    } else {
                                                        Action::Resume
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            });
                            for (id, r) in &rows {
                                ui.push_id(id, |ui| {
                                    ui.heading(&r.label);
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(&r.detail).size(15.))
                                            .wrap(),
                                    );
                                    if !r.finished
                                        && let Some(p) = r.progress
                                    {
                                        ui.add(
                                            egui::ProgressBar::new(p.clamp(0., 1.))
                                                .show_percentage(),
                                        );
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        if r.finished {
                                            if matches!(id, Id::Import(_)) {
                                                if ui
                                                    .add_enabled(
                                                        !self.ingest.visible()
                                                            && self.editor.is_none(),
                                                        egui::Button::new("Details"),
                                                    )
                                                    .clicked()
                                                {
                                                    action = Some((*id, Action::Details));
                                                }
                                            } else if r.failed && ui.button("Retry").clicked() {
                                                action = Some((*id, Action::Retry));
                                            }
                                            if ui.button("Dismiss").clicked() {
                                                action = Some((*id, Action::Dismiss));
                                            }
                                        } else {
                                            if r.can_pause
                                                && ui
                                                    .button(if r.paused {
                                                        "Resume"
                                                    } else {
                                                        "Pause"
                                                    })
                                                    .clicked()
                                            {
                                                action = Some((
                                                    *id,
                                                    if r.paused {
                                                        Action::Resume
                                                    } else {
                                                        Action::Pause
                                                    },
                                                ));
                                            }
                                            if ui
                                                .button("Stop")
                                                .on_hover_text(
                                                    "Keep completed files and stop remaining work",
                                                )
                                                .clicked()
                                            {
                                                action = Some((*id, Action::Stop));
                                            }
                                        }
                                    });
                                    ui.separator();
                                });
                            }
                        });
                });
            self.activity.show = shown;
            if let Some((id, a)) = action {
                self.job_action(id, a);
                ctx.request_repaint();
            }
        }
    }
    fn restore_import(&mut self, id: u64) {
        if let Some(i) = self
            .activity
            .imports
            .iter()
            .position(|(key, d)| *key == id && !d.running())
        {
            let mut job = self.activity.imports.remove(i).1;
            job.transfer_watcher(&mut self.ingest);
            job.defaults = self.ingest.defaults.clone();
            self.ingest = *job;
            self.activity.show = false;
        }
    }
    fn job_action(&mut self, id: Id, action: Action) {
        match id {
            Id::Import(key) if action == Action::Details => self.restore_import(key),
            Id::Import(key) if action == Action::Dismiss => self
                .activity
                .imports
                .retain(|(n, d)| *n != key || d.running()),
            Id::Import(key) => {
                if let Some((_, d)) = self.activity.imports.iter_mut().find(|(n, _)| *n == key) {
                    d.control(action);
                }
            }
            Id::Export(key) => self.desk.export_dialog.control(key, action),
        }
    }
    pub(crate) fn activity_end(&mut self, ctx: &egui::Context) {
        if !self.activity.prompt {
            return;
        }
        let ids = self.active_ids();
        if ids.is_empty() {
            self.activity.prompt = false;
            return;
        }
        let dirty = self.editor.as_ref().is_some_and(|e| e.has_pending_edits());
        let mut schedule = false;
        let result = egui::Modal::new(egui::Id::new("quit_running")).show(ctx, |ui| {
            ui.set_width(365.);
            ui.heading(if ids.len() == 1 {
                "1 job still running".into()
            } else {
                format!("{} jobs still running", ids.len())
            });
            ui.label("Your photos are still being processed.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Keep working").clicked() {
                    self.activity.prompt = false;
                }
                if ui
                    .button(if dirty {
                        "Save and quit when finished"
                    } else {
                        "Quit when finished"
                    })
                    .clicked()
                {
                    schedule = true;
                }
            });
        });
        if result.should_close() {
            self.activity.prompt = false;
        }
        if schedule {
            self.activity.prompt = false;
            self.activity.scheduled = Some(ids);
            if let Some(e) = &mut self.editor
                && let Err(error) = e.schedule_save_and_return()
            {
                self.activity.scheduled = None;
                self.activity.notice = format!("Could not save edits: {error}");
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(finished: bool, failed: bool) -> Row {
        Row {
            label: String::new(),
            detail: String::new(),
            progress: None,
            paused: false,
            failed,
            can_pause: false,
            queued: false,
            finished,
        }
    }
    #[test]
    fn scheduled_quit_tracks_independent_transfers() {
        let a = Id::Import(1);
        let b = Id::Export(1);
        let c = Id::Export(2);
        let ids = [a, b];
        assert_eq!(
            schedule(&ids, &[(a, row(true, false)), (b, row(false, false))]),
            Schedule::Wait
        );
        assert_eq!(
            schedule(&ids, &[(a, row(true, false)), (b, row(true, false))]),
            Schedule::Close
        );
        assert_eq!(
            schedule(&ids, &[(a, row(true, true)), (b, row(true, false))]),
            Schedule::Cancel
        );
        assert_eq!(
            schedule(
                &ids,
                &[
                    (a, row(true, false)),
                    (b, row(false, false)),
                    (c, row(false, false))
                ]
            ),
            Schedule::Cancel
        );
        assert_eq!(schedule(&ids, &[(a, row(true, false))]), Schedule::Cancel);
    }
}
