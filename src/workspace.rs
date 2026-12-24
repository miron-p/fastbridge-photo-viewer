#[path = "content_pane.rs"]
mod content_pane;
use super::*;
#[path = "rules.rs"]
pub(crate) mod rules;
use std::collections::BTreeMap;
#[derive(Default)]
pub struct Extras {
    search_draft: rules::Search,
    searches: Option<BTreeMap<String, rules::Search>>,
    pub second: bool,
    pub browse_detached: bool,
    pub detached: bool,
    pane: content_pane::Pane,
    preview: colour::ViewportTexture,
    pub(crate) panel_preview: colour::ViewportTexture,
    pub(crate) panel_loupe: colour::ViewportTexture,
    smart: BTreeMap<String, (PathBuf, bool, organize::Filter)>,
    title: String,
    loaded: bool,
}
impl Browser {
    /// Called from the root update, including when another workspace owns the canvas.
    pub(crate) fn detached_browse(&mut self, ctx: &egui::Context) {
        if !self.extra.browse_detached {
            if !self.extra.second
                || self.desk.hidden
                || self.fullscreen
                || self.editor.is_some()
                || !self.studio.browse_active()
            {
                self.extra.release_content_preview();
            }
            return;
        }
        self.extra.second = true;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("fastbridge-browse-2"),
            egui::ViewportBuilder::default()
                .with_title(format!(
                    "FastBridge · Browse 2 · {}",
                    crate::guidance::BUILD
                ))
                .with_inner_size([900., 650.])
                .with_min_inner_size([400., 380.]),
            |ctx, _| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.extra.browse_detached = false;
                    self.extra.second = false;
                    self.extra.pane = Default::default();
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                    return;
                }
                if ctx.input(|i| i.viewport().minimized == Some(true)) {
                    self.extra.release_content_preview();
                    return;
                }
                if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::F11)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                        !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                    ));
                }
                self.nav.tiles.poll(ctx);
                self.content_body(ctx, true);
                if !self.extra.second || !self.extra.browse_detached {
                    self.extra.browse_detached = false;
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            },
        );
    }
    pub fn extra_windows(&mut self, ctx: &egui::Context) {
        self.floating_panels(ctx);
        self.collection_smart_window(ctx);
        let w = &mut self.extra;
        if w.detached {
            if let Some(photo) = &self.photo {
                let title = self
                    .paths
                    .get(self.selected)
                    .map(|p| name(p))
                    .unwrap_or_default();
                ctx.show_viewport_immediate(
                    egui::ViewportId::from_hash_of("preview08"),
                    egui::ViewportBuilder::default()
                        .with_title(format!("Preview  ·  {title}"))
                        .with_inner_size([850., 640.]),
                    |ctx, _| {
                        let t = w.preview.get(ctx, &photo.img, self.generation, self.ev);
                        if ctx.input(|i| {
                            i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)
                        }) {
                            w.detached = false;
                        }
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.add(
                                    egui::Image::new(&t)
                                        .fit_to_exact_size(ui.available_size())
                                        .maintain_aspect_ratio(true),
                                );
                            });
                        });
                    },
                );
            }
        } else {
            w.preview = Default::default();
        }
        self.second_content(ctx);
    }
    pub fn smart_ui(&mut self, ui: &mut egui::Ui) {
        self.advanced_search(ui);
        let w = &mut self.extra;
        if !w.loaded {
            w.smart = desk::db()
                .and_then(|c| desk::get(&c, "smart08"))
                .unwrap_or_default();
            w.loaded = true;
        }
        let mut choice = None;
        ui.collapsing("Smart collections", |ui| {
            ui.small("Save this folder, subfolder scope and current filters. Reopen to refresh.");
            ui.text_edit_singleline(&mut w.title);
            let title = w.title.trim().to_owned();
            let mut changed = false;
            if ui
                .add_enabled(
                    !title.is_empty() && !w.smart.contains_key(&title),
                    egui::Button::new("Save search"),
                )
                .clicked()
            {
                w.smart.insert(
                    title,
                    (
                        self.nav.folder.clone(),
                        self.nav.recursive,
                        self.org.filter.clone(),
                    ),
                );
                w.title.clear();
                changed = true;
            }
            w.smart.retain(|name, v| {
                let mut keep = true;
                ui.horizontal(|ui| {
                    if ui
                        .button(name)
                        .on_hover_text(v.0.display().to_string())
                        .clicked()
                    {
                        choice = Some(v.clone());
                    }
                    if ui.small_button("×").clicked() {
                        keep = false;
                        changed = true;
                    }
                });
                keep
            });
            if changed && let Err(e) = desk::db().and_then(|c| desk::put(&c, "smart08", &w.smart)) {
                self.desk.message = e;
                w.loaded = false;
            }
        });
        if let Some((path, recursive, filter)) = choice {
            self.nav.recursive = recursive;
            self.open(path);
            self.org.filter = filter;
            self.org.dirty = true;
        }
    }
}
