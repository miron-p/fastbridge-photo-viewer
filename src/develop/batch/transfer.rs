//! Keep the placement preview and actions in view while scrolling adjustment groups.
use super::*;

pub(crate) enum Decision {
    Pending,
    Cancel,
    Apply(Box<Recipe>),
}

pub(super) fn check_target(path: &Path, id: crate::metadata::PhotoId) -> Result<()> {
    if file_id(path).ok() != Some(id) {
        return Err(
            "Destination changed or is offline. Restore the original file or cancel and reopen."
                .into(),
        );
    }
    Ok(())
}

impl Transfer {
    #[cfg(test)]
    pub(crate) fn result_size(&mut self) -> Option<[usize; 2]> {
        self.plan.one.as_mut()?.2.loaded_size()
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        id: crate::metadata::PhotoId,
        target: &Recipe,
        texture: Option<&egui::TextureHandle>,
    ) -> Decision {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return Decision::Cancel;
        }
        egui::CentralPanel::default()
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(if self.peer.is_some() {
                        "Sync editing settings"
                    } else {
                        "Paste editing settings"
                    });
                    ui.separator();
                    let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
                    for (i, (label, file)) in [("From", self.origin.as_deref()), ("To", Some(path))]
                        .into_iter()
                        .enumerate()
                    {
                        ui.allocate_ui(egui::vec2(w, ui.spacing().interact_size.y), |ui| {
                            ui.weak(label);
                            let title = file.map(name).unwrap_or_else(|| "Copied settings".into());
                            let version = self.versions[i].as_deref();
                            let title = match version {
                                Some(v) => format!("{v} · {title}"),
                                None => title,
                            };
                            let response = ui.add(egui::Label::new(title).truncate());
                            if let Some(p) = file {
                                response.on_hover_text(format!(
                                    "{}{}",
                                    version.map(|v| format!("{v}\n")).unwrap_or_default(),
                                    p.display()
                                ));
                            }
                        });
                    }
                });
                let can_apply = self.source_bar(ui);
                ui.separator();
                let body = ui.available_rect_before_wrap();
                let split = body.left() + (body.width() * 0.43).clamp(265., 355.);
                let mut groups =
                    ui.new_child(egui::UiBuilder::new().id_salt("transfer-groups").max_rect(
                        egui::Rect::from_min_max(body.min, egui::pos2(split, body.bottom())),
                    ));
                groups.set_clip_rect(groups.max_rect().intersect(ui.clip_rect()));
                crate::camera::reserve_scrollbar(&mut groups);
                egui::ScrollArea::vertical().show(&mut groups, |ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 184.).clamp(54., 112.);
                    self.plan.controls(ui, &self.source);
                });
                let right = egui::Rect::from_min_max(egui::pos2(split + 12., body.top()), body.max);
                let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(right));
                self.panel(&mut panel, path, id, target, texture, can_apply)
            })
            .inner
    }

    fn panel(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        id: crate::metadata::PhotoId,
        target: &Recipe,
        texture: Option<&egui::TextureHandle>,
        can_apply: bool,
    ) -> Decision {
        let candidate = self.plan.candidate(&self.source, target);
        let next = candidate
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .filter(|r| *r != target);
        let spatial = self.plan.fields.spatial();
        if let Some(at) = self.refresh_preview {
            if let Some(recipe) = next {
                let wait = at.saturating_duration_since(std::time::Instant::now());
                if wait.is_zero() {
                    self.plan
                        .preview(ui.ctx(), path, &self.source, target, recipe, Some(id));
                    self.showing_target = false;
                    self.refresh_preview = None;
                } else {
                    ui.ctx().request_repaint_after(wait);
                }
            } else {
                self.refresh_preview = None;
            }
        }
        if self.plan.one.is_none() {
            self.showing_target = true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    next.is_some() && self.plan.one.is_none(),
                    egui::Button::new("Preview result"),
                )
                .clicked()
                && let Some(recipe) = next
            {
                self.refresh_preview = None;
                self.plan
                    .preview(ui.ctx(), path, &self.source, target, recipe, Some(id));
                self.showing_target = false;
            }
            if ui
                .selectable_value(&mut self.showing_target, true, "Current")
                .clicked()
            {
                self.refresh_preview = None;
            }
            ui.add_enabled_ui(self.plan.one.is_some(), |ui| {
                ui.selectable_value(&mut self.showing_target, false, "Result");
            });
        });
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), (ui.available_height() - 94.).max(40.)),
            egui::Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, 3., ui.visuals().extreme_bg_color);
        let mut canvas = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
            egui::Layout::top_down(egui::Align::Center).with_main_align(egui::Align::Center),
        ));
        canvas.set_clip_rect(rect.intersect(ui.clip_rect()));
        let displayed = if self.showing_target {
            texture
        } else {
            self.plan
                .one
                .as_mut()
                .and_then(|(_, _, p)| p.texture(&mut canvas))
        };
        let seen = !self.showing_target && displayed.is_some();
        if let Some(texture) = displayed {
            let size = texture.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            egui::Image::new(texture).paint_at(
                &canvas,
                egui::Rect::from_center_size(rect.center(), size * scale),
            );
        }
        let mut decision = Decision::Pending;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    can_apply
                        && self.refresh_preview.is_none()
                        && next.is_some()
                        && (!spatial || seen),
                    egui::Button::new("Apply settings"),
                )
                .clicked()
                && let Ok(Some(recipe)) = candidate.as_ref()
            {
                match check_target(path, id) {
                    Ok(()) => decision = Decision::Apply(Box::new(recipe.clone())),
                    Err(error) => {
                        self.plan.one = None;
                        self.plan.error = error;
                        self.showing_target = true;
                    }
                }
            }
            if ui.button("Cancel").clicked() {
                decision = Decision::Cancel;
            }
        });
        if !self.plan.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.plan.error);
            return decision;
        }
        match candidate {
            Err(why) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
            Ok(None) => {
                ui.small("Select groups or add an offset. Unchecked groups stay unchanged.");
            }
            Ok(Some(ref recipe)) if recipe == target => {
                ui.small("These settings already match.");
            }
            _ if spatial => {
                ui.small("Check crop, mask and repair placement in Result before applying.");
            }
            _ => {
                ui.small("Only the selected groups and offsets will change.");
            }
        }
        decision
    }
}
