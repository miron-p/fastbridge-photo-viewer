//! Workspace routing and native viewports. No secondary renderer or browser process.
use super::*;
use std::collections::BTreeSet;
mod adobe_notice;
mod handoff;
mod hover;
mod layout;
// Leave room for window borders and the taskbar on 1366x768 at 150%.
pub(crate) const MIN_WORKSPACE: [f32; 2] = [760., 420.];
mod mirror;
mod module_trip;
mod strip_check;
pub(crate) use module_trip::ModuleTrip;
mod transfer;
mod versions;
mod views;
mod zoom;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Browse,
    Develop,
    Deliver,
    Workflow,
}
#[derive(Default)]
struct FollowState {
    last: Option<PathBuf>,
    error: Option<String>,
}
impl FollowState {
    fn needs_switch(&mut self, path: &Path) -> bool {
        if self.last.as_deref() == Some(path) {
            return false;
        }
        // A new selection re-arms a failed attempt even if it is only briefly highlighted.
        if self.error.is_some() {
            *self = Self::default();
        }
        true
    }
    fn failed(&self, path: &Path) -> bool {
        self.error.is_some() && self.last.as_deref() == Some(path)
    }
    fn record(&mut self, target: PathBuf, result: roll::Switch) {
        self.error = match result {
            roll::Switch::Ready => None,
            roll::Switch::Deferred => return,
            roll::Switch::Failed(reason) => Some(reason),
        };
        self.last = Some(target);
    }
}
#[derive(Default)]
pub(crate) struct Session {
    page: Page,
    views: views::Manager,
    after_editor: Option<Page>,
    copy_prompt: Option<Page>,
    copy_output: Option<Box<handoff::SavedCopy>>,
    clean_exit: bool,
    explicit_browse: bool,
    pub(crate) pending_zoom: Option<f32>,
    child: Option<Box<develop::Editor>>,
    child_multi: BTreeSet<PathBuf>,
    follow: bool,
    tracking: FollowState,
    mirror: bool,
    routing: mirror::Routing,
    hover: Option<Box<hover::Peek>>,
    linked_zoom: bool,
    root_busy: std::collections::BTreeMap<PathBuf, crate::metadata::PhotoId>,
    profile: colour::ViewportProfile,
    refresh_profile: bool,
    preview: Option<Box<colour::ViewportTexture>>,
    mirror_cache: Option<Box<Mirror>>,
    fits: [Option<layout::PendingFit>; 4],
    restoring: [Option<layout::Restore>; 4],
    pending_layout: Option<layout::Recall>,
    detach_requested: bool,
    adobe_notice: adobe_notice::Notice,
}
#[derive(Default)]
struct Mirror {
    profile: colour::ViewportProfile,
    source: std::sync::Weak<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
}
impl Mirror {
    fn image(
        &mut self,
        ctx: &egui::Context,
        source: &Arc<egui::ColorImage>,
    ) -> egui::TextureHandle {
        let (_restore, changed) = self.profile.enter(ctx);
        let weak = Arc::downgrade(source);
        if !changed
            && self.source.ptr_eq(&weak)
            && let Some(t) = &self.texture
        {
            return t.clone();
        }
        self.source = weak;
        // Convert once from sRGB using the preview monitor's profile. Never
        // transform the editor window's already monitor-corrected texture.
        let pixels = egui::ImageData::Color(
            colour::texture(source)
                .map(Arc::new)
                .unwrap_or_else(|| source.clone()),
        );
        if let Some(t) = self.texture.as_mut() {
            t.set(pixels, Default::default());
        } else {
            self.texture = Some(ctx.load_texture("Live preview", pixels, Default::default()));
        }
        self.texture.as_ref().unwrap().clone()
    }
}
fn viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("studio-develop")
}
impl Session {
    // A module click requests save/close during this frame. Only a committed
    // save waiting for its final preview can carry the request to another frame.
    fn retain_route(&mut self, saved: bool, finishing: bool) {
        if !(saved && finishing) {
            self.after_editor = None;
            self.copy_output = None;
        }
    }

    fn take_route(&mut self, saved: bool) -> Option<Page> {
        self.after_editor
            .take()
            .filter(|_| saved || self.clean_exit)
    }
    pub(crate) fn browse_active(&self) -> bool {
        self.page == Page::Browse
    }
    pub(crate) fn editing_elsewhere(&self) -> bool {
        self.child.is_some() || !self.root_busy.is_empty()
    }
    pub(crate) fn develop_views_linked(&self) -> bool {
        self.linked_zoom && self.editing_elsewhere()
    }
    pub(crate) fn show_workflow(&mut self) {
        self.page = Page::Workflow;
    }
    // Use identities already captured by Develop. Never stat every target
    // on the UI thread when the user confirms a large settings batch.
    pub(crate) fn editing_sources(
        &self,
    ) -> impl Iterator<Item = (&Path, crate::metadata::PhotoId)> + '_ {
        self.root_busy
            .iter()
            .map(|(p, id)| (p.as_path(), *id))
            .chain(self.child.iter().flat_map(|e| {
                std::iter::once((e.file.as_path(), e.photo_id))
                    .chain(e.roll.drafts.iter().map(|(p, d)| (p.as_path(), d.photo_id)))
                    .chain(e.sync.approved_sources())
            }))
    }
    pub(crate) fn reserved(&self, path: &Path) -> bool {
        if !self.editing_elsewhere() {
            return false;
        }
        if self.editing_sources().any(|(active, _)| active == path) {
            return true;
        }
        let Ok(id) = develop::file_id(path) else {
            return false;
        };
        self.editing_sources()
            .any(|(_, active)| develop::same_photo(active, id))
    }
}
impl Browser {
    pub(crate) fn open_working_copy(
        &mut self,
        ctx: &egui::Context,
        pick: &crate::working_set::Pick,
    ) {
        if pick.version.is_none() {
            return;
        }
        if self.editor.is_some() {
            self.desk.message =
                "Finish the current Develop session before opening a Working Set copy.".into();
            return;
        }
        if self.paths.get(self.selected) != Some(&pick.path) {
            self.desk.message = "Copy source is unavailable. Locate it before opening.".into();
            return;
        }
        self.working_pick = Some((
            pick.path.clone(),
            pick.version.as_ref().map(|v| v.id.clone()),
        ));
        self.raw_editor(ctx);
    }

    pub(crate) fn studio_allows_review(&self) -> bool {
        self.editor.is_none()
            && self.studio.browse_active()
            && self.studio.after_editor.is_none()
            && self.studio.copy_prompt.is_none()
            && self.studio.copy_output.is_none()
            && !self.studio.detach_requested
            && self.studio.pending_layout.is_none()
            && !self.studio.views.editing(false)
    }

    pub(crate) fn focus_existing_develop(&self, ctx: &egui::Context) -> bool {
        if self
            .paths
            .get(self.selected)
            .is_some_and(|p| self.studio.working_reserved(p))
        {
            ctx.send_viewport_cmd_to(viewport(), egui::ViewportCommand::Focus);
            return true;
        }
        false
    }

    pub(crate) fn guard_studio_close(&mut self, ctx: &egui::Context) -> bool {
        if self.desk.export_dialog.busy() || self.org.pending > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.desk.message =
                "Wait for pending writes or finish the export before quitting.".into();
            return true;
        }
        if self.studio.child.is_none() {
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.desk.message = "Finish or dock the other Develop window before quitting.".into();
        ctx.send_viewport_cmd_to(viewport(), egui::ViewportCommand::Focus);
        true
    }

    fn detach_editor(&mut self, ctx: &egui::Context) {
        if self.studio.child.is_some() {
            ctx.send_viewport_cmd_to(viewport(), egui::ViewportCommand::Focus);
            return;
        }
        if self.editor.is_none() {
            self.raw_editor(ctx);
        }
        if let Some(editor) = self.editor.take() {
            self.studio.tracking = FollowState {
                last: Some(editor.file.clone()),
                error: None,
            };
            self.studio.follow = true;
            self.studio.child_multi = self.desk.multi.clone();
            self.studio.views.detach();
            self.studio.child = Some(Box::new(editor));
            self.studio.refresh_profile = true;
            self.studio.page = Page::Browse;
            ctx.request_repaint();
        }
    }

    pub(crate) fn reset_editor_view(&mut self) {
        self.studio.views.entering(Page::Develop)
    }
    pub(crate) fn browse_view_menu(&mut self, ui: &mut egui::Ui) {
        self.view_menu(ui, Page::Browse)
    }
    pub(crate) fn studio_menu(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(if self.studio.child.is_some() {
                "Show Develop window"
            } else {
                "Develop in New Window"
            })
            .clicked()
        {
            self.studio.detach_requested = true;
            ui.close_menu();
        }
        if let Some(editor) = self.editor.as_mut()
            && self.studio.child.is_none()
        {
            ui.menu_button("Open version in New Window", |ui| {
                editor.version_window_menu(ui)
            });
        }
        ui.checkbox(&mut self.studio.mirror, "Live preview");
        self.studio.routing.menu(ui, &mut self.studio.mirror);
        ui.checkbox(&mut self.extra.browse_detached, "Separate Browse window");
        self.layout_menu(ui);
        ui.separator();
    }
    pub(crate) fn open_develop_window(&mut self, ctx: &egui::Context) {
        self.detach_editor(ctx);
    }
    fn module_menu(
        &mut self,
        ctx: &egui::Context,
        current: Page,
        target: &mut Page,
        detach: &mut bool,
        blocked: Option<&str>,
        inline: &mut bool,
    ) {
        if current == Page::Browse {
            self.menu_bar(ctx, |ui| {
                *inline = module_tabs(ui, current, target, detach, blocked, false, true)
            });
            return;
        }
        egui::TopBottomPanel::top("menus")
            .frame(egui::Frame::NONE.fill(bg()).inner_margin(5.))
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    ui.colored_label(accent(), Text::new("FastBridge").strong().size(16.));
                    ui.menu_button("File", |ui| {
                        if ui.button("Return to Browse").clicked() {
                            *target = Page::Browse;
                            ui.close_menu()
                        }
                        if let Some(e) = self.editor.as_mut()
                            && ui.button("Export…").clicked()
                        {
                            e.roll.export = true;
                            ui.close_menu()
                        }
                        if let Some(editor) = self.editor.as_ref()
                            && editor.named.branch.is_some()
                        {
                            let ready = editor.can_send_copy() && editor.copy_unchanged();
                            if ui
                                .add_enabled(
                                    ready,
                                    egui::Button::new("Add saved version to Working Set"),
                                )
                                .on_disabled_hover_text(
                                    "Save the version first, then reopen it to add it.",
                                )
                                .clicked()
                            {
                                let path = editor.file.clone();
                                match editor.working_copy_identity() {
                                    Ok((label, id, digest)) => {
                                        if let Some(error) = self.working_set.unavailable() {
                                            self.desk.message = error.to_owned();
                                        } else {
                                            let added =
                                                self.working_set.add_copy(path, label, id, digest);
                                            self.desk.message = if added {
                                                "Saved version added to Working Set (saving)"
                                            } else {
                                                "Version already in Working Set"
                                            }
                                            .into();
                                        }
                                    }
                                    Err(why) => self.desk.message = why,
                                }
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button("Quit FastBridge").clicked() {
                            ui.close_menu();
                            self.request_app_quit(ctx);
                            ctx.request_repaint();
                        }
                    });
                    ui.menu_button("View", |ui| self.view_menu(ui, current));
                    let window = ui.menu_button("Window", |ui| self.studio_menu(ui));
                    guidance::anchor(ctx, "Windows", window.response.rect);
                    ui.menu_button("Help", |ui| guidance::help(ui));
                    *inline = module_tabs(
                        ui,
                        current,
                        target,
                        detach,
                        blocked,
                        self.editor
                            .as_ref()
                            .is_some_and(|e| e.named.branch.is_some()),
                        true,
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Displays", |ui| self.studio_menu(ui));
                        let panel_width = ctx.available_rect().width()
                            - egui::Frame::central_panel(&ctx.style())
                                .inner_margin
                                .sum()
                                .x;
                        if current == Page::Deliver && panel_width >= 920. {
                            ui.separator();
                            self.delivery.panel_bar(ui, panel_width);
                        }
                        if current == Page::Develop
                            && ui
                                .add_enabled(
                                    blocked.is_none()
                                        && self
                                            .editor
                                            .as_ref()
                                            .is_none_or(|e| e.named.branch.is_none()),
                                    egui::Button::new("Detach"),
                                )
                                .on_hover_text("Move Develop to a separate window")
                                .clicked()
                        {
                            *detach = true;
                        }
                    });
                });
            });
    }
    fn navigate_module(&mut self, target: Page, ctx: &egui::Context) {
        self.studio.page = match target {
            Page::Develop => {
                self.raw_editor(ctx);
                Page::Browse
            }
            Page::Workflow => {
                if self.working_set.picks().is_empty() || self.desk.export_dialog.retained() {
                    self.start_output();
                }
                self.studio.views.entering(target);
                target
            }
            page => page,
        };
        ctx.request_repaint();
    }
    pub(crate) fn select_after_develop(&mut self, target: &Path) {
        let old = self.selected;
        let index = done_index(&self.paths, old, &self.desk.multi, target);
        if index != old {
            self.desk.anchor = Some(index);
            if self.desk.multi.len() <= 1 {
                self.desk.multi.clear();
                self.desk.first = Some(target.to_owned());
            }
        }
        // Reload the committed preview even when the active file did not change.
        self.select(index);
        self.nav.reveal = index != old;
        self.nav.return_grid = self.nav.reveal;
    }

    pub(crate) fn editor_return(&mut self, ctx: &egui::Context, saved: bool, target: &Path) {
        let Some(next) = self.studio.take_route(saved) else {
            return;
        };
        if let Some(copy) = self.studio.copy_output.take() {
            if copy.path == target {
                self.open_saved_copy(ctx, next, *copy);
            } else {
                self.desk.message = "Saved copy changed. Reopen it before sending.".into();
            }
            return;
        }
        if matches!(next, Page::Deliver | Page::Workflow) {
            // Develop's filmstrip moves independently of the Browse cursor.
            // Never route an unrelated Browse selection into a fresh output.
            let Some((index, replace)) =
                output_selection(&self.paths, self.selected, &self.desk.multi, target)
            else {
                self.desk.message =
                    "Photo no longer in Browse. Select it before preparing output.".into();
                return;
            };
            if replace {
                self.choose(index, egui::Modifiers::NONE);
            } else if index != self.selected {
                self.select(index);
            }
        }
        self.navigate_module(next, ctx);
    }
    pub(super) fn workspace_frame(&mut self, ctx: &egui::Context) -> bool {
        let editor = self.editor.as_ref();
        self.studio.retain_route(
            editor.is_some_and(|e| e.saved),
            editor.is_some_and(|e| e.finishing),
        );
        let copy_test = self.smoke
            && editor.is_none()
            && self.review_frames >= 2
            && matches!(
                std::env::var("GRAINSTRIDE_RAW_TEST").as_deref(),
                Ok("copy-workflow" | "copy-deliver" | "copy-proof")
            );
        // Keep the full menu and module rows in laptop-size UI checks.
        if (self.smoke && !copy_test && std::env::var_os("GRAINSTRIDE_SMALL_TEST").is_none())
            || self.fullscreen
            || editor.is_some_and(|e| e.single_paste.is_some())
        {
            return false;
        }
        let copy = editor.is_some_and(|e| e.named.branch.is_some());
        if copy && let Some(page) = self.studio.copy_prompt {
            return self.copy_handoff_prompt(ctx, page);
        }
        self.studio.copy_prompt = None;
        let current = if self.editor.is_some() {
            Page::Develop
        } else {
            self.studio.page
        };
        if current == Page::Deliver && (self.gallery.is_some() || self.desk.export_dialog.visible())
        {
            return false;
        }
        if matches!(current, Page::Workflow | Page::Deliver) {
            self.receive_pages();
            self.update_facts(ctx);
            self.update_catalog(ctx);
        }
        if current == Page::Browse
            && (self.settings
                || self.files.visible()
                || self.relink.visible()
                || self.metadata.visible()
                || self.ingest.visible()
                || self.merge.visible
                || self.migration.visible
                || self.gallery.is_some()
                || self.places.visible
                || self.desk.export_dialog.visible()
                || self.desk.rename.open)
        {
            return false;
        }
        let mut target = current;
        let mut detach = false;
        self.ensure_views();
        let mut blocked = None;
        if let Some(e) = &self.editor {
            blocked = if e.output.visible() || e.exporting || e.finishing {
                Some("Finish the export first")
            } else if e.state.framing.is_some() {
                Some("Apply or cancel the crop first")
            } else if copy && !e.can_send_copy() {
                Some("Finish the current version review or wait for the preview first")
            } else if e.single_paste.is_some() || e.sync.approved() > 0 {
                Some("Review the settings and use Done or Cancel first")
            } else {
                None
            };
        }
        let mut inline = false;
        self.module_menu(ctx, current, &mut target, &mut detach, blocked, &mut inline);
        if let Some(run) = self.bench.as_mut().and_then(|b| b.endurance.as_mut())
            && let Some(trip) = run.trip.as_mut()
        {
            let path = &self.paths[self.selected];
            let ready = match current {
                Page::Deliver => self.delivery.cycle_preview(path),
                Page::Workflow => {
                    assert!(
                        self.desk
                            .export_job
                            .as_ref()
                            .is_some_and(|job| &job.0 == path)
                    );
                    true
                }
                Page::Browse => self.photo.is_some() && !self.pending,
                Page::Develop => unreachable!(),
            };
            if trip.advance(ctx, current, ready, &mut target) {
                run.trip = None;
            }
        }
        if current == Page::Browse && self.editor.is_some() {
            ctx.request_repaint();
            return true;
        }
        if !inline {
            egui::TopBottomPanel::top("studio-navigation")
                .frame(
                    egui::Frame::NONE
                        .fill(bg())
                        .inner_margin(egui::Margin::symmetric(4, 3)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        module_tabs(ui, current, &mut target, &mut detach, blocked, copy, false);
                    });
                });
        }
        detach |= std::mem::take(&mut self.studio.detach_requested);
        if blocked.is_none() && !self.studio.views.editing(false) && (target != current || detach) {
            if copy {
                if matches!(target, Page::Workflow | Page::Deliver) && !detach {
                    self.studio.copy_prompt = Some(target);
                    ctx.request_repaint();
                } else if let Some(e) = self.editor.as_mut() {
                    e.status = "Save or cancel this version before leaving Develop.".into();
                }
                return false;
            }
            if detach && self.studio.child.is_some() {
                ctx.send_viewport_cmd_to(viewport(), egui::ViewportCommand::Focus);
                return false;
            }
            if current == Page::Workflow {
                self.desk.export_dialog.leave_workflow();
            }
            if current == Page::Deliver {
                self.delivery.leave_view()
            }
            if detach {
                self.studio.page = Page::Browse;
                self.detach_editor(ctx);
                ctx.request_repaint();
                return true;
            }
            if let Some(e) = self.editor.as_mut() {
                let clean =
                    e.recipe == e.initial_display && e.roll.drafts.values().all(|d| !d.dirty());
                self.studio.clean_exit = clean;
                self.studio.after_editor = Some(target);
                if clean {
                    e.roll.close = true
                } else if e.texture.is_some() {
                    e.roll.done = true
                } else {
                    e.status = "Wait for the preview before saving changes".into()
                }
            } else {
                self.navigate_module(target, ctx);
                return true;
            }
        }
        self.view_bar(ctx, current, false);

        match current {
            Page::Browse | Page::Develop => return false,
            Page::Deliver => {
                if self.gallery.is_some() || self.desk.export_dialog.visible() {
                    return false;
                }
                egui::CentralPanel::default().show(ctx, |ui| self.deliver_ui(ui));
            }
            Page::Workflow => {
                if self.desk.export_dialog.flowchart_active() && self.desk.export_job.is_some() {
                    self.flow_inputs(ctx);
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some((path, others, recipe)) = &self.desk.export_job {
                        self.desk.export_dialog.workflow_workspace(
                            ui,
                            path,
                            others,
                            recipe.clone(),
                            &mut self.desk.message,
                            &self.org,
                        );
                    } else if !self.desk.export_dialog.workflow_empty(ui) {
                        ui.heading("Workflow");
                        ui.label("Choose inputs for this workflow.");
                        let selected_count = self.selection().len();
                        if ui
                            .add_enabled(
                                selected_count > 0,
                                egui::Button::new(format!("Use selected ({selected_count})")),
                            )
                            .clicked()
                        {
                            self.start_output();
                        }
                        let set_count = self.working_set.picks().len();
                        if ui
                            .add_enabled(
                                set_count > 0,
                                egui::Button::new(format!("Use Working Set ({set_count})")),
                            )
                            .clicked()
                        {
                            self.start_working_set_output(false);
                        }
                        if ui
                            .add_enabled(
                                set_count > 0,
                                egui::Button::new("Choose Working Set picks…"),
                            )
                            .clicked()
                        {
                            self.choose_working_set_output(false);
                        }
                        if ui.button("Return to Browse").clicked() {
                            self.studio.page = Page::Browse;
                        }
                    }
                });
                if let Some(draft) = self.desk.export_dialog.take_site() {
                    let proof = draft.proof;
                    match self.delivery.accept_site(draft, ctx) {
                        Ok(()) => {
                            self.desk.export_dialog.leave_workflow();
                            self.studio.site_view(proof);
                            ctx.request_repaint();
                        }
                        Err(why) => self.desk.export_dialog.site_error(why),
                    }
                }
            }
        }
        // Workflow can enter Deliver in this same frame. Wait for the new
        // view to activate before starting a review, just as a user would.
        if copy_test && current == self.studio.page {
            self.capture_copy_output(ctx);
        }
        true
    }

    fn flow_inputs(&mut self, ctx: &egui::Context) {
        let Some((first, rest, _)) = &self.desk.export_job else {
            return;
        };
        let count = 1 + rest.len();
        self.nav.tiles.poll(ctx);
        let tiles = &mut self.nav.tiles;
        let compact = ctx.screen_rect().height() < 680.;
        let mut pending = None;
        egui::TopBottomPanel::bottom("flow-inputs")
            .frame(egui::Frame::NONE.fill(panel()).inner_margin(5.))
            .show(ctx, |ui| {
                let id = ui.id().with("filmstrip");
                let mut shown = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(!compact);
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(shown, format!("Inputs ({count})"))
                        .on_hover_text("Show or hide the workflow filmstrip")
                        .clicked()
                    {
                        shown = !shown;
                        ui.data_mut(|d| d.insert_temp(id, shown));
                    }
                    if ui.button("Change in Browse").clicked() {
                        self.desk.export_dialog.leave_workflow();
                        self.studio.page = Page::Browse;
                        ctx.request_repaint();
                    }
                    let versions = self.desk.export_dialog.workflow_versions();
                    let active = match versions.get(&0) {
                        Some(copy) => format!("Active copy · {copy} · {}", name(first)),
                        None => format!("Active photo · {}", name(first)),
                    };
                    let heading = ui.add(egui::Label::new(&active).truncate());
                    if versions.is_empty() {
                        heading.on_hover_text(active);
                    } else {
                        heading.on_hover_text(format!(
                            "{active}\nThumbnails show source photos. Copy names identify saved edits."
                        ));
                    }
                });
                if !shown {
                    return;
                }
                let width = if compact { 71. } else { 98. };
                let versions = self.desk.export_dialog.workflow_versions();
                let caption = if versions.is_empty() { 0. } else { 16. };
                let height = width * 0.65 + caption;
                egui::ScrollArea::horizontal()
                    .id_salt(("workflow-strip", first))
                    .show_viewport(ui, |ui, visible| {
                        let origin = ui.min_rect().min;
                        ui.set_min_size(egui::vec2(width * count as f32, height));
                        let start = (visible.left() / width).floor().max(0.) as usize;
                        let end = ((visible.right() / width).ceil() as usize).min(count);
                        for i in start..end {
                            let path = if i == 0 { first } else { &rest[i - 1] };
                            let r = egui::Rect::from_min_size(
                                origin + egui::vec2(i as f32 * width, 0.),
                                egui::vec2(width, height),
                            )
                            .shrink(2.);
                            let paint = ui.painter();
                            paint.rect_filled(r, 2., raised());
                            if i == 0 {
                                paint.rect_stroke(r, 2., (1.5, accent()), egui::StrokeKind::Inside);
                            }
                            let mut image = r;
                            image.max.y -= caption;
                            match tiles.get(path) {
                                Some(Ok(t)) => {
                                    let size = t.size_vec2();
                                    let fit = ((image.width() - 4.) / size.x)
                                        .min((image.height() - 4.) / size.y);
                                    paint.image(
                                        t.id(),
                                        egui::Rect::from_center_size(image.center(), size * fit),
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1., 1.),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                }
                                None if pending.is_none() => pending = Some(path),
                                _ => {}
                            }
                            let hit = ui.interact(r, id.with(i), egui::Sense::hover());
                            if versions.is_empty() {
                                hit.on_hover_text(name(path));
                                continue;
                            }
                            // Two rows can use one source thumbnail but different saved edits.
                            let copy = versions.get(&i);
                            let label = copy.map_or("Working edit", String::as_str);
                            let color = ui.visuals().text_color();
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                format!("{} · {label}", i + 1),
                                egui::FontId::proportional(11.),
                                color,
                            );
                            job.wrap.max_width = r.width() - 6.;
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            let text = paint.layout_job(job);
                            let at = egui::pos2(r.left() + 3., image.bottom());
                            paint.with_clip_rect(r).galley(at, text, color);
                            hit.on_hover_ui(|ui| {
                                ui.strong(format!("{} · {}", i + 1, name(path)));
                                if let Some(copy) = copy {
                                    ui.label(format!("Virtual copy · {copy}"));
                                } else {
                                    ui.label("Working edit");
                                }
                                ui.weak("Thumbnail shows the source photo");
                            });
                        }
                    });
            });
        if !tiles.busy()
            && let Some(path) = pending
        {
            tiles.request(ctx, path.clone(), self.store.disk.clone());
        }
    }
    pub(super) fn observe_main_review(&mut self) {
        if let Some(review) = self.editor.as_mut().and_then(|e| e.single_paste.as_mut()) {
            review.observe(self.studio.child.as_deref());
        }
    }

    pub(super) fn studio_windows(&mut self, ctx: &egui::Context) {
        layout::fit_on_open(ctx);
        self.apply_layout(ctx);
        self.open_requested_copy(ctx);
        self.detached_browse(ctx);
        let mut detached_focus = false;
        if self.studio.child.is_some() {
            self.develop_window(ctx, &mut detached_focus);
        }
        if self.studio.mirror {
            use mirror::{Frame, Source};
            let route = self.studio.routing.resolve(
                self.editor.is_some(),
                self.studio.child.is_some(),
                ctx.input(|i| i.focused),
                detached_focus,
            );
            let peek = self.pointer_preview(ctx, route);
            let mut editor = match route {
                Source::Main => self.editor.as_mut(),
                Source::Detached => self.studio.child.as_deref_mut(),
                _ => None,
            };
            let source = self.studio.routing.frame(|| {
                if let Some((_, frame)) = &peek {
                    frame.clone()
                } else if route == Source::Browse {
                    self.photo
                        .as_ref()
                        .map(|p| Frame::Browse(p.img.clone(), self.generation, self.ev))
                } else {
                    editor
                        .as_deref()
                        .and_then(develop::Editor::mirror_source)
                        .map(Frame::Develop)
                }
            });
            let path = if route == Source::Browse {
                self.paths.get(self.selected).map(PathBuf::as_path)
            } else {
                editor.as_deref().map(|e| e.file.as_path())
            };
            let caption = self.studio.routing.caption(
                route,
                path,
                peek.as_ref().map(|(title, _)| title.as_str()),
            );
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("studio-live"),
                egui::ViewportBuilder::default()
                    .with_title(format!(
                        "FastBridge · Live preview · {} · {}",
                        caption,
                        crate::guidance::BUILD
                    ))
                    .with_inner_size([850., 640.])
                    .with_min_inner_size([540., 325.]),
                |ctx, _| {
                    layout::fit_on_open(ctx);
                    if ctx.input(|i| {
                        i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)
                    }) {
                        self.studio.mirror = false;
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                        return;
                    }
                    fullscreen_key(ctx);
                    let editing = self.studio.routing.show_controls(ctx, route, editor.as_deref_mut());
                    if self.smoke && editing && self.review_frames == 6 {
                        assert!(matches!(source, Some(Frame::Develop(_))));
                        bench::sample("shared-editor", 0.);
                    }
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(C::BLACK))
                        .show(ctx, |ui| {
                            if editing && let Some(Frame::Develop(image)) = source.as_ref() {
                                self.studio.preview = None;
                                let t = self.studio.mirror_cache.get_or_insert_with(Default::default).image(ctx, image);
                                self.studio.routing.zoom_image(ui, &t);
                                return;
                            }
                            self.studio.routing.shortcuts(ui);
                            ui.centered_and_justified(|ui| {
                                if let Some(Frame::Develop(image)) = source.as_ref() {
                                    self.studio.preview = None;
                                    let t = self
                                        .studio
                                        .mirror_cache
                                        .get_or_insert_with(Default::default)
                                        .image(ctx, image);
                                    ui.add(
                                        egui::Image::new(&t)
                                            .fit_to_exact_size(ui.available_size())
                                            .maintain_aspect_ratio(true),
                                    );
                                } else if let Some(Frame::Browse(image, generation, ev)) = source.as_ref() {
                                    self.studio.mirror_cache = None;
                                    let t = self
                                        .studio
                                        .preview
                                        .get_or_insert_with(Default::default)
                                        .get(ctx, image, *generation, *ev);
                                    ui.add(
                                        egui::Image::new(&t)
                                            .fit_to_exact_size(ui.available_size())
                                            .maintain_aspect_ratio(true),
                                    );
                                } else {
                                    self.studio.preview = None;
                                    self.studio.mirror_cache = None;
                                    if matches!(route, Source::NoMain | Source::NoDetached) {
                                        ui.colored_label(C::LIGHT_GRAY, format!(
                                            "{}\nOpen that editor or choose Window → Preview source.",
                                            route.label()
                                        ));
                                    } else {
                                        ui.colored_label(C::LIGHT_GRAY, if peek.is_some() { "Cannot preview this photo" } else { "Waiting for preview" });
                                    }
                                }
                            });
                        });
                },
            );
        }
        if !self.studio.mirror {
            self.studio.close_mirror();
        }
    }

    fn develop_window(&mut self, ctx: &egui::Context, detached_focus: &mut bool) {
        let Some(child) = self.studio.child.take() else {
            return;
        };
        let copy = child.named.separate;
        let batch_writing = self.paste_plan.as_ref().is_some_and(|p| p.writing());
        let title = match child.named.editing_name() {
            Some(label) => format!(
                "FastBridge · Develop · {} · {label} · {}",
                name(&child.file),
                crate::guidance::BUILD
            ),
            None => format!(
                "FastBridge · Develop · {} · {}",
                name(&child.file),
                crate::guidance::BUILD
            ),
        };
        let mut root = self.editor.replace(*child);
        if let Some(e) = &root {
            self.studio.root_busy.insert(e.file.clone(), e.photo_id);
            self.studio
                .root_busy
                .extend(e.roll.drafts.iter().map(|(p, d)| (p.clone(), d.photo_id)));
        }
        std::mem::swap(&mut self.desk.multi, &mut self.studio.child_multi);
        let mut dock = false;
        let mut closed = false;
        ctx.show_viewport_immediate(
            viewport(),
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([1152., 780.])
                .with_min_inner_size(MIN_WORKSPACE),
            |ctx, _| {
                layout::fit_on_open(ctx);
                *detached_focus = ctx.input(|i| i.focused);
                let (_restore, changed) = self.studio.profile.enter(ctx);
                let editor = self.editor.as_mut().unwrap();
                editor.browse_writing = batch_writing;
                if changed || std::mem::take(&mut self.studio.refresh_profile) {
                    editor.invalidate_display();
                }
                if editor.guard_window_close(ctx) {
                    return;
                }
                // Follow Browse must not switch away from the copy or photo the
                // user just chose to save/discard in this detached window.
                if editor.roll.close || editor.roll.done {
                    closed = editor.tick(ctx);
                    return;
                }
                if let Some(review) = editor.single_paste.as_mut() {
                    review.observe(root.as_ref());
                    closed = editor.tick(ctx);
                    return;
                }
                fullscreen_key(ctx);
                egui::TopBottomPanel::top("develop-link").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Develop");
                        if let Some(other) = root.as_mut() {
                            if ui
                                .toggle_value(&mut self.studio.linked_zoom, "Link zoom and pan")
                                .on_hover_text("Keep the same point in view when changing photos. At 100%, each screen shows native pixels.")
                                .changed()
                                && self.studio.linked_zoom
                            {
                                editor.state.link_view(&other.state);
                            }
                            transfer::buttons(ui, other, editor);
                        } else if !copy
                            && ui
                                .toggle_value(&mut self.studio.follow, "Follow Browse")
                                .on_hover_text("Turn off to pin this photo while browsing")
                                .changed()
                        {
                            self.studio.tracking = FollowState::default();
                        }
                        ui.checkbox(&mut self.studio.mirror, "Live preview");
                        self.studio.routing.menu(ui, &mut self.studio.mirror);
                        if ui
                            .add_enabled(
                                !copy && root.is_none() && self.studio.page == Page::Browse && self.paste_plan.is_none(),
                                egui::Button::new("Dock"),
                            )
                            .clicked()
                        {
                            dock = true;
                        }
                    });
                    if batch_writing {
                        ui.small("Browse is updating settings. Batch photos and Sync will be available when it finishes.");
                    }
                    if self.studio.follow && root.is_none() && !copy
                        && let Some(path) = self.paths.get(self.selected)
                        && self.studio.tracking.failed(path) {
                        ui.horizontal(|ui|{
                            if ui.button("Retry").clicked() {
                                self.studio.tracking = FollowState::default();
                            } else if let Some(reason) = &self.studio.tracking.error {
                                let message = format!("Still editing {} · Could not open {} · {reason}",name(&editor.file), name(path));
                                ui.add(egui::Label::new(egui::RichText::new(&message).color(ui.visuals().warn_fg_color)).truncate()).on_hover_text(message);
                            }
                        });
                    }
                });
                self.view_bar(ctx, Page::Develop, true);

                if !copy
                    && !batch_writing
                    && root.is_none()
                    && !self.studio.views.editing(true)
                    && self.studio.follow
                    && let Some(path) = self.paths.get(self.selected)
                    && self.studio.tracking.needs_switch(path)
                    && decode::supported(path)
                {
                    if self.nav.last_selection.elapsed().as_millis() >= 140 {
                        let target = path.clone();
                        let result = self.switch_editor(ctx, self.selected);
                        self.studio.tracking.record(target, result);
                        if self.studio.tracking.error.is_some() {
                            ctx.request_repaint();
                        }
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(145));
                    }
                }
                if !copy {
                    let pinned = !self.studio.follow || root.is_some() || self.studio.tracking.error.is_some();
                    self.editor.as_mut().unwrap().pin_strip(&self.paths,self.selected,pinned);
                }
                if self.smoke && batch_writing
                    && std::env::var_os("FASTBRIDGE_BATCH_DETACHED").is_some()
                    && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("done-strip")
                {
                    self.check_batch_child(ctx);
                }
                let previous = self.editor.as_ref().unwrap().file.clone();
                if self.studio.linked_zoom
                    && let Some(other) = &root
                    && !ctx.input(|i| i.focused)
                {
                    self.editor.as_mut().unwrap().state.link_view(&other.state);
                }
                if self.smoke && std::env::var("GRAINSTRIDE_DESK_TEST").as_deref() == Ok("pinned-strip") {
                    self.strip_check_frame(ctx);
                } else {
                    self.edit_film(ctx);
                }
                let e = self.editor.as_mut().unwrap();
                e.browse_writing = batch_writing;
                if e.file != previous {
                    self.studio.follow = false;
                    self.studio.tracking = FollowState::default();
                    e.pin_strip(&self.paths,self.selected,true);
                }
                closed = e.tick(ctx) || e.saved && !e.finishing;
                if self.studio.linked_zoom
                    && let Some(other) = &mut root
                    && ctx.input(|i| i.focused)
                    && other.state.link_view(&e.state)
                {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            },
        );
        self.editor.as_mut().unwrap().browse_writing = false;
        self.studio.root_busy.clear();
        std::mem::swap(&mut self.desk.multi, &mut self.studio.child_multi);
        if dock && !closed {
            self.studio.views.dock();
            self.editor.as_mut().unwrap().invalidate_display();
            self.studio.tracking = FollowState::default();
            ctx.request_repaint();
            return;
        }
        let mut child = Box::new(self.editor.take().unwrap());
        self.nav.collect_saved_settings(&mut child);
        self.editor = root;
        if !closed {
            self.studio.child = Some(child);
            return;
        }
        if copy && let Some(main) = &mut self.editor {
            main.named.set_peer(None);
            main.status = child.status.clone();
        }
        self.studio.child_multi.clear();
        self.studio.linked_zoom = false;
        self.studio.tracking = FollowState::default();
        if child.saved {
            let changed = child.changed_paths();
            let prime = child.browser_preview(self.store.edge);
            self.update_saved(&changed);
            self.nav.tiles.invalidate(&changed);
            self.ahead.cancel();
            if self
                .paths
                .get(self.selected)
                .is_some_and(|p| changed.contains(p))
            {
                self.select(self.selected);
                if let Some((path, recipe, photo)) = prime
                    && self.paths.get(self.selected) == Some(&path)
                    && self.store.edits.get(&path) == Some(recipe)
                {
                    self.pending = false;
                    self.photo = Some(photo);
                    self.refresh(ctx);
                }
            }
        }
        ctx.request_repaint();
    }
}
// The All strip may leave the original shortlist. Done preserves that
// shortlist, while an explicit Deliver or Workflow request follows the file.
fn done_index(
    paths: &[PathBuf],
    current: usize,
    multi: &BTreeSet<PathBuf>,
    target: &Path,
) -> usize {
    if multi.len() > 1 && !multi.contains(target) {
        return current;
    }
    output_selection(paths, current, multi, target).map_or(current, |(i, _)| i)
}

#[test]
fn done_follows_the_active_member_without_discarding_a_shortlist() {
    let paths = ["a.NEF", "b.NEF", "c.NEF", "d.NEF"].map(PathBuf::from);
    let group = BTreeSet::from([paths[0].clone(), paths[3].clone()]);
    assert_eq!(done_index(&paths, 0, &group, &paths[3]), 3);
    assert_eq!(done_index(&paths, 3, &group, &paths[1]), 3);
    assert_eq!(done_index(&paths, 0, &BTreeSet::new(), &paths[2]), 2);
    assert_eq!(
        done_index(&paths, 1, &BTreeSet::new(), Path::new("gone.NEF")),
        1
    );
    assert_eq!(
        done_index(&paths, 0, &BTreeSet::from([paths[0].clone()]), &paths[1]),
        1
    );
}

fn output_selection(
    paths: &[PathBuf],
    current: usize,
    multi: &BTreeSet<PathBuf>,
    target: &Path,
) -> Option<(usize, bool)> {
    let index = if paths.get(current).is_some_and(|p| p == target) {
        current
    } else {
        paths.iter().position(|p| p == target)?
    };
    Some((index, !multi.is_empty() && !multi.contains(target)))
}

#[test]
fn dirty_module_route_survives_preview_but_not_failed_save() {
    let mut session = Session::default();
    for page in [Page::Workflow, Page::Deliver] {
        session.after_editor = Some(page);
        for _ in 0..3 {
            session.retain_route(true, true);
        }
        assert_eq!(session.take_route(true), Some(page));
        assert_eq!(session.take_route(true), None);
        session.after_editor = Some(page);
        session.retain_route(false, false);
        assert_eq!(session.take_route(true), None);
        session.after_editor = Some(page);
        assert_eq!(session.take_route(false), None);
    }
    session.clean_exit = true;
    session.after_editor = Some(Page::Workflow);
    assert_eq!(session.take_route(false), Some(Page::Workflow));
}

#[test]
fn output_uses_filmstrip_target_without_leaking_unrelated_selection() {
    let paths = ["a.NEF", "b.NEF", "c.NEF"].map(PathBuf::from);
    let multi = BTreeSet::from([paths[0].clone(), paths[1].clone()]);
    assert_eq!(
        output_selection(&paths, 0, &multi, &paths[1]),
        Some((1, false))
    );
    assert_eq!(
        output_selection(&paths, 0, &multi, &paths[2]),
        Some((2, true))
    );
    assert_eq!(
        output_selection(&paths, 2, &multi, &paths[2]),
        Some((2, true))
    );
    assert_eq!(
        output_selection(&paths, 0, &BTreeSet::new(), &paths[2]),
        Some((2, false))
    );
    assert_eq!(
        output_selection(&paths, 0, &multi, Path::new("gone.NEF")),
        None
    );
}

fn fullscreen_key(ctx: &egui::Context) {
    if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
            !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
        ));
    }
}

// Keep the modules stationary when the menus or the selection change.
// Reserve matching gutters on both sides. A large font can force a second row.
fn tab_geometry(total: f32, menu_end: f32, inline: bool) -> Option<(f32, f32)> {
    let gutter = if !inline {
        0.
    } else if total >= 1220. {
        420.
    } else {
        309.
    };
    let width = ((total - 2. * gutter - 15.) / 4.).min(112.);
    let start = (total - 4. * width - 15.) * 0.5;
    if inline && (width < 78. || menu_end + 2. > start) {
        return None;
    }
    Some((start, width.max(72.)))
}
fn module_tabs(
    ui: &mut egui::Ui,
    current: Page,
    target: &mut Page,
    detach: &mut bool,
    blocked: Option<&str>,
    copy: bool,
    inline: bool,
) -> bool {
    let ctx = &ui.ctx().clone();
    let bounds = ui.max_rect();
    let used = ui.next_widget_position().x - bounds.left();
    let Some((start, width)) = tab_geometry(bounds.width(), used, inline) else {
        return false;
    };
    ui.add_space((start - used).max(0.));
    let old = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 5.;
    for page in [Page::Browse, Page::Develop, Page::Deliver, Page::Workflow] {
        let blocked = blocked.or_else(|| {
            (copy && page == Page::Browse).then_some("Save or cancel this version first")
        });
        let r = ui
            .add_enabled_ui(blocked.is_none() || current == page, |ui| {
                ui.add_sized(
                    [width, 25.],
                    egui::Button::new(Text::new(page.title()).strong().size(15.))
                        .selected(page == current)
                        .frame(page == current),
                )
            })
            .inner
            .on_disabled_hover_text(blocked.unwrap_or_default());
        guidance::anchor(ctx, page.title(), r.rect);
        if page == current {
            guidance::active(ctx, page.title());
            ui.painter().hline(
                r.rect.x_range(),
                r.rect.bottom() + 1.,
                egui::Stroke::new(2_f32, accent()),
            );
        }
        if r.clicked() {
            *target = page;
        }
        if copy && matches!(page, Page::Workflow | Page::Deliver) {
            r.on_hover_text("Review and send this virtual copy");
        } else if page == Page::Develop && !copy {
            r.on_hover_text("Develop selected photos   D / Ctrl+R")
                .context_menu(|ui| {
                    if ui.button("Develop in New Window").clicked() {
                        *detach = true;
                        ui.close_menu()
                    }
                });
        }
    }

    ui.spacing_mut().item_spacing.x = old;
    true
}
#[test]
fn modules_have_equal_gutters_and_never_overlap_long_menus() {
    for size in [950., 1010., 1200., 1280., 1440., 1920.] {
        let menu = if size < 1220. { 294. } else { 410. };
        let (start, width) = tab_geometry(size, menu, true).unwrap();
        assert!(start > menu && width >= 78.);
        assert_eq!(2. * start + 4. * width + 15., size);
    }
    assert!(tab_geometry(950., 410., true).is_none());
    assert!(tab_geometry(950., 0., false).is_some());
}

#[test]
fn reservations_follow_file_aliases_until_editor_releases_document() {
    let dir = std::env::temp_dir().join(format!("fb-alias-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let photo = dir.join("a.jpg");
    let alias = dir.join("b.jpg");
    let copy = dir.join("c.jpg");
    std::fs::write(&photo, b"photo").unwrap();
    let alias = match std::fs::hard_link(&photo, &alias) {
        Ok(()) => alias,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) =>
        {
            // Some sandboxes forbid hard links. Exercise an alternate path to
            // the same file there without skipping the reservation checks.
            std::fs::create_dir(dir.join("sub")).unwrap();
            dir.join("sub").join("..").join("a.jpg")
        }
        Err(e) => panic!("{e}"),
    };
    assert_ne!(photo, alias);
    std::fs::copy(&photo, &copy).unwrap();
    let mut session = Session::default();
    session
        .root_busy
        .insert(photo.clone(), develop::file_id(&photo).unwrap());
    assert!(session.reserved(&photo) && session.reserved(&alias));
    assert!(!session.reserved(&copy));
    std::fs::write(&alias, b"changed").unwrap();
    assert!(session.reserved(&alias));
    session.root_busy.clear();
    assert!(!session.reserved(&alias));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn follow_retries_after_a_new_selection_or_explicit_retry_only() {
    let path = Path::new("offline.nef");
    let mut follow = FollowState::default();
    follow.record(path.into(), roll::Switch::Deferred);
    assert!(follow.needs_switch(path));
    follow.record(
        path.into(),
        roll::Switch::Failed("Drive unavailable".into()),
    );
    for _ in 0..100 {
        assert!(!follow.needs_switch(path));
        assert!(follow.failed(path));
    }
    assert!(follow.needs_switch(Path::new("other.dng")));
    assert!(follow.needs_switch(path));
    follow.record(
        path.into(),
        roll::Switch::Failed("Drive unavailable".into()),
    );
    assert!(follow.failed(path));
    follow = FollowState::default();
    assert!(follow.needs_switch(path));
    follow.record(path.into(), roll::Switch::Ready);
    assert!(!follow.needs_switch(path));
    assert!(!follow.failed(path));
}
