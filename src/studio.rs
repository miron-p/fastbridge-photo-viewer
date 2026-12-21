//! Workspace routing and native viewports. No secondary renderer or browser process.
use super::*;
use std::collections::BTreeSet;
mod layout;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Browse,
    Develop,
    Deliver,
    Workflow,
}
#[derive(Default)]
pub(crate) struct Session {
    page: Page,
    child: Option<Box<develop::Editor>>,
    child_multi: BTreeSet<PathBuf>,
    follow: bool,
    last: Option<PathBuf>,
    mirror: bool,
    linked_zoom: bool,
    root_busy: BTreeSet<PathBuf>,
    profile: colour::ViewportProfile,
    refresh_profile: bool,
    preview: Option<Box<colour::ViewportTexture>>,
    mirror_cache: Option<Box<Mirror>>,
    pending_layout: Option<(layout::Layout, u8)>,
    detach_requested: bool,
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
    pub(crate) fn browse_active(&self) -> bool {
        self.page == Page::Browse
    }
    pub(crate) fn editing_elsewhere(&self) -> bool {
        self.child.is_some() || !self.root_busy.is_empty()
    }
    pub(crate) fn show_workflow(&mut self) {
        self.page = Page::Workflow;
    }
    pub(crate) fn reserved(&self, path: &Path) -> bool {
        self.root_busy.contains(path)
            || self
                .child
                .as_ref()
                .is_some_and(|e| e.file == path || e.roll.drafts.contains_key(path))
    }
}
impl Browser {
    pub(crate) fn focus_existing_develop(&self, ctx: &egui::Context) -> bool {
        if self
            .paths
            .get(self.selected)
            .is_some_and(|p| self.studio.reserved(p))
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
            self.studio.last = self.paths.get(self.selected).cloned();
            self.studio.follow = true;
            self.studio.child_multi = self.desk.multi.clone();
            self.studio.child = Some(Box::new(editor));
            self.studio.refresh_profile = true;
            self.studio.page = Page::Browse;
            ctx.request_repaint();
        }
    }

    pub(super) fn workspace_frame(&mut self, ctx: &egui::Context) -> bool {
        if self.smoke || self.fullscreen {
            return false;
        }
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
        egui::TopBottomPanel::top("studio-navigation")
            .frame(
                egui::Frame::NONE
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.spacing_mut().button_padding = egui::vec2(12., 4.);
                    for (page, label) in [
                        (Page::Browse, "Browse"),
                        (Page::Develop, "Develop"),
                        (Page::Deliver, "Deliver"),
                        (Page::Workflow, "Workflow"),
                    ] {
                        let enabled = current != Page::Develop
                            || page == current
                            || self.studio.child.is_none();
                        let r = ui
                            .add_enabled(
                                enabled,
                                egui::Button::new(Text::new(label).strong())
                                    .selected(current == page),
                            )
                            .on_disabled_hover_text("Finish one Develop window first");
                        guidance::anchor(ctx, label, r.rect);
                        if current == page {
                            guidance::active(ctx, label);
                        }
                        if r.clicked() {
                            target = page;
                        }
                        if page == Page::Develop {
                            r.context_menu(|ui| {
                                if ui.button("Open Develop in a separate window").clicked() {
                                    detach = true;
                                    ui.close_menu();
                                }
                            });
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let windows = ui.menu_button("Windows", |ui| {
                            if ui
                                .button(if self.studio.child.is_some() {
                                    "Show Develop window"
                                } else {
                                    "Detach Develop"
                                })
                                .clicked()
                            {
                                detach = true;
                                ui.close_menu();
                            }
                            ui.checkbox(&mut self.studio.mirror, "Live preview");
                            if current == Page::Browse {
                                ui.checkbox(&mut self.extra.second, "Second content panel");
                            }
                            ui.checkbox(&mut self.extra.browse_detached, "Separate Browse window");
                            self.layout_menu(ui);
                        });
                        guidance::anchor(ctx, "Windows", windows.response.rect);
                        if current == Page::Develop && self.studio.child.is_none() {
                            ui.weak("Switching keeps edits in a separate window");
                        } else if current == Page::Browse && !self.paths.is_empty() {
                            ui.weak(format!("{} selected", self.desk.multi.len().max(1)));
                        }
                    });
                });
            });
        detach |= std::mem::take(&mut self.studio.detach_requested);
        if target != current || detach {
            if current == Page::Workflow {
                self.desk.export_dialog.leave_workflow();
            }
            if current == Page::Develop || detach {
                self.detach_editor(ctx);
                if detach {
                    target = Page::Browse;
                }
            }
            self.studio.page = match target {
                Page::Develop => {
                    self.raw_editor(ctx);
                    Page::Browse
                }
                Page::Workflow => {
                    self.start_output();
                    Page::Workflow
                }
                page => page,
            };
            ctx.request_repaint();
            return true;
        }
        match current {
            Page::Browse | Page::Develop => return false,
            Page::Deliver => {
                if self.gallery.is_some() || self.desk.export_dialog.visible() {
                    return false;
                }
                egui::CentralPanel::default().show(ctx, |ui| self.deliver_ui(ui));
            }
            Page::Workflow => {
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
                    } else {
                        ui.heading("Workflow");
                        ui.label("Select photos in Browse to prepare a workflow.");
                        if ui.button("Return to Browse").clicked() {
                            self.studio.page = Page::Browse;
                        }
                    }
                });
            }
        }
        true
    }

    pub(super) fn studio_windows(&mut self, ctx: &egui::Context) {
        self.apply_layout(ctx);
        self.detached_browse(ctx);
        if self.studio.child.is_some() {
            self.develop_window(ctx);
        }
        if self.studio.mirror {
            let editor = self.editor.as_ref().or(self.studio.child.as_deref());
            let editing = editor.is_some();
            let source = editor.and_then(develop::Editor::mirror_source);
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("studio-live"),
                egui::ViewportBuilder::default()
                    .with_title("FastBridge · Live preview")
                    .with_inner_size([850., 640.]),
                |ctx, _| {
                    if ctx.input(|i| {
                        i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)
                    }) {
                        self.studio.mirror = false;
                    }
                    fullscreen_key(ctx);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(C::BLACK))
                        .show(ctx, |ui| {
                            ui.centered_and_justified(|ui| {
                                if let Some(image) = source.as_ref() {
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
                                } else if !editing && let Some(photo) = &self.photo {
                                    self.studio.mirror_cache = None;
                                    let t = self
                                        .studio
                                        .preview
                                        .get_or_insert_with(Default::default)
                                        .get(ctx, &photo.img, self.generation, self.ev);
                                    ui.add(
                                        egui::Image::new(&t)
                                            .fit_to_exact_size(ui.available_size())
                                            .maintain_aspect_ratio(true),
                                    );
                                } else {
                                    ui.weak("Waiting for preview");
                                }
                            });
                        });
                },
            );
        } else {
            self.studio.mirror_cache = None;
            self.studio.preview = Default::default();
        }
    }

    fn develop_window(&mut self, ctx: &egui::Context) {
        let Some(child) = self.studio.child.take() else {
            return;
        };
        let mut root = self.editor.replace(*child);
        if let Some(e) = &root {
            self.studio.root_busy.insert(e.file.clone());
            self.studio.root_busy.extend(e.roll.drafts.keys().cloned());
        }
        std::mem::swap(&mut self.desk.multi, &mut self.studio.child_multi);
        let mut dock = false;
        let mut closed = false;
        ctx.show_viewport_immediate(
            viewport(),
            egui::ViewportBuilder::default()
                .with_title("FastBridge · Develop")
                .with_inner_size([1152., 780.])
                .with_min_inner_size([860., 530.]),
            |ctx, _| {
                let (_restore, changed) = self.studio.profile.enter(ctx);
                let editor = self.editor.as_mut().unwrap();
                if changed || std::mem::take(&mut self.studio.refresh_profile) {
                    editor.invalidate_display();
                }
                if editor.guard_window_close(ctx) {
                    return;
                }
                fullscreen_key(ctx);
                egui::TopBottomPanel::top("develop-link").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Develop");
                        if let Some(other) = root.as_ref() {
                            if ui
                                .toggle_value(&mut self.studio.linked_zoom, "Link zoom and pan")
                                .changed()
                                && self.studio.linked_zoom
                            {
                                editor.state.link_view(&other.state);
                            }
                            ui.add_enabled_ui(
                                editor.texture.is_some()
                                    && editor.single_paste.is_none()
                                    && !editor.exporting
                                    && editor.state.framing.is_none()
                                    && !editor.output.visible()
                                    && other.texture.is_some(),
                                |ui| {
                                    if ui
                                        .button("Sync from main…")
                                        .on_hover_text(format!(
                                            "Review settings from {}",
                                            name(&other.file)
                                        ))
                                        .clicked()
                                    {
                                        editor.copied = Some(other.recipe.clone());
                                        editor.single_paste = Some(Box::default());
                                    }
                                },
                            );
                        } else if ui
                            .toggle_value(&mut self.studio.follow, "Follow Browse")
                            .on_hover_text("Turn off to pin this photo while browsing")
                            .changed()
                        {
                            self.studio.last = None;
                        }
                        ui.checkbox(&mut self.studio.mirror, "Live preview");
                        if ui
                            .add_enabled(
                                root.is_none() && self.studio.page == Page::Browse,
                                egui::Button::new("Dock"),
                            )
                            .clicked()
                        {
                            dock = true;
                        }
                    });
                });
                if root.is_none()
                    && self.studio.follow
                    && let Some(path) = self.paths.get(self.selected)
                    && self.studio.last.as_ref() != Some(path)
                    && decode::supported(path)
                {
                    if self.nav.last_selection.elapsed().as_millis() >= 140 {
                        let target = path.clone();
                        self.switch_editor(ctx, self.selected);
                        if self.editor.as_ref().is_some_and(|e| e.file == target) {
                            self.studio.last = Some(target);
                        }
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(145));
                    }
                }
                let previous = self.editor.as_ref().unwrap().file.clone();
                if self.studio.linked_zoom
                    && let Some(other) = &root
                    && !ctx.input(|i| i.focused)
                {
                    self.editor.as_mut().unwrap().state.link_view(&other.state);
                }
                self.edit_film(ctx);
                let e = self.editor.as_mut().unwrap();
                if e.file != previous {
                    self.studio.follow = false;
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
        self.studio.root_busy.clear();
        std::mem::swap(&mut self.desk.multi, &mut self.studio.child_multi);
        if dock && !closed {
            self.editor.as_mut().unwrap().invalidate_display();
            self.studio.last = None;
            ctx.request_repaint();
            return;
        }
        let mut child = Box::new(self.editor.take().unwrap());
        self.editor = root;
        if !closed {
            self.studio.child = Some(child);
            return;
        }
        self.studio.child_multi.clear();
        self.studio.linked_zoom = false;
        self.studio.last = None;
        if child.saved {
            let changed = child.changed_paths();
            let prime = child.browser_preview(self.store.edge);
            self.update_saved(&changed);
            self.remember_developed(&child.file);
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
fn fullscreen_key(ctx: &egui::Context) {
    if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
            !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
        ));
    }
}
