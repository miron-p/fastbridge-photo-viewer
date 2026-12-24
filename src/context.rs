use super::*;
use egui::{
    Button, Pos2, Rect, Sense, Ui,
    menu::{MenuRoot, MenuRootManager},
    vec2,
};

#[derive(Default)]
pub struct ImageMenu {
    workflows: Option<Result<Vec<String>, String>>,
    menu: MenuRootManager,
    target: Option<PathBuf>,
    opening: Option<Pos2>,
    background: bool,
    keyboard: bool,
    anchor: Option<Pos2>,
}
impl ImageMenu {
    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }
    pub fn grid_menu(&mut self, at: Pos2) {
        self.background = true;
        self.opening = Some(at);
    }
    pub fn keyboard(&mut self) {
        self.background = false;
        self.keyboard = true;
    }
    pub fn anchor(&mut self, p: Pos2) {
        self.anchor = Some(p);
    }
}

fn action(ui: &mut Ui, enabled: bool, title: &str, shortcut: &str) -> bool {
    if ui
        .add_enabled(
            enabled,
            Button::new(title).shortcut_text(crate::hotkeys::hint(ui.ctx(), false, shortcut)),
        )
        .clicked()
    {
        ui.close_menu();
        true
    } else {
        false
    }
}
pub(crate) fn reveal(file: &Path) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?)
            .join("explorer.exe"),
    );
    #[cfg(windows)]
    cmd.arg("/select,").arg(file);
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(target_os = "macos")]
    cmd.arg("-R").arg(file);
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    #[cfg(not(any(windows, target_os = "macos")))]
    cmd.arg(file.parent().unwrap_or(file));
    cmd.spawn().map(|_| ())
}

impl Browser {
    fn review_workflow(&mut self, ctx: &egui::Context, title: Option<&str>) {
        if let Some(title) = title
            && let Err(e) = self.desk.export_dialog.load_branch_recipe(title)
        {
            self.desk.message = e;
            return;
        }
        self.start_output();
        if self.desk.export_dialog.visible() {
            self.studio.show_workflow();
            ctx.request_repaint();
        }
    }

    pub fn image_context(&mut self, i: usize, at: Pos2) {
        if self.settings || self.desk.rename.open || i >= self.paths.len() {
            return;
        }
        self.nav.target = None;
        // Selecting an existing member keeps the selection for group actions.
        if self.desk.multi.contains(&self.paths[i]) {
            if i != self.selected {
                self.select(i);
            }
        } else {
            self.choose(i, egui::Modifiers::NONE);
        }
        self.nav.reveal = false;
        self.desk.popup.background = false;
        self.desk.popup.opening = Some(at);
    }
    pub fn render_context(&mut self, ui: &mut Ui) {
        let mut popup = std::mem::take(&mut self.desk.popup);
        let anchor = popup.anchor.take();
        if self.settings || self.desk.rename.open || self.paths.is_empty() {
            return;
        }
        if std::mem::take(&mut popup.keyboard) {
            popup.opening = Some(anchor.unwrap_or_else(|| ui.max_rect().center()));
        }
        if popup.opening.is_none() && !popup.is_open() {
            return;
        }
        let hit = ui.interact(
            Rect::from_min_size(ui.max_rect().min, egui::Vec2::ZERO),
            egui::Id::new("image-actions"),
            Sense::hover(),
        );
        if let Some(at) = popup.opening.take() {
            popup.target = self.paths.get(self.selected).cloned();
            *popup.menu = Some(MenuRoot::new(at, hit.id));
        } else if popup.target.as_ref() != self.paths.get(self.selected) {
            return;
        } else {
            MenuRoot::context_click_interaction(&hit, &mut popup.menu);
        }
        popup.menu.show(&hit, |ui| {
            if popup.background {
                self.sort_button(ui, "Sort by");
                self.content_view_menu(ui);
            } else {
                self.image_actions(ui, &mut popup.workflows);
            }
        });
        if popup.is_open() {
            self.desk.popup = popup;
        }
    }
    fn image_actions(&mut self, ui: &mut Ui, workflows: &mut Option<Result<Vec<String>, String>>) {
        let path = self.paths[self.selected].clone();
        let n = self.desk.multi.len().max(1);
        ui.set_min_width(218.);
        ui.set_max_width(320.);
        ui.spacing_mut().item_spacing = vec2(4., 2.);
        ui.spacing_mut().button_padding = vec2(8., 4.);
        let title = if n > 1 {
            format!("{n} selected   ·   {}", name(&path))
        } else {
            name(&path)
        };
        ui.add(egui::Label::new(Text::new(title).small().color(accent())).truncate());
        ui.separator();
        if action(ui, true, "Add to Working Set", "") {
            let paths = self.working_selection();
            self.add_to_working_set(&paths);
        }
        if action(ui, true, "Develop", "Ctrl+R") {
            self.raw_editor(ui.ctx());
        }
        if action(ui, true, "Develop in New Window", "") {
            self.open_develop_window(ui.ctx());
        }
        if action(
            ui,
            true,
            if self.desk.external.is_some() {
                "Open originals in external editor…"
            } else {
                "Choose external editor…"
            },
            "",
        ) {
            self.launch_external();
        }
        if action(ui, true, "Export…", "Ctrl+S") {
            self.start_output();
        }
        ui.menu_button("Workflow", |ui| {
            if self.desk.export_dialog.retained() {
                ui.weak("Finish or dismiss the current export first.");
                return;
            }
            if self.fullscreen {
                ui.weak("Leave full screen to open Workflow.");
                return;
            }
            if action(ui, true, "Open selection in Workflow…", "") {
                self.review_workflow(ui.ctx(), None);
                return;
            }
            match workflows.get_or_insert_with(output::Dialog::workflow_names) {
                Ok(names) if !names.is_empty() => {
                    ui.separator();
                    ui.small("Review saved workflow");
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for name in names.iter() {
                                if action(ui, true, name, "") {
                                    self.review_workflow(ui.ctx(), Some(name));
                                    break;
                                }
                            }
                        });
                }
                Ok(_) => {
                    ui.weak("Save a recipe in Workflow to see it here.");
                }
                Err(e) => {
                    ui.weak(e.as_str());
                }
            }
        });
        self.sort_button(ui, "Sort by");
        if action(ui, true, "Review Mode", "Ctrl+B") {
            self.begin_review(ui.ctx());
        }
        if action(ui, !self.fullscreen, "Full Screen Preview", "Space") {
            self.desk.return_focus = self.nav.focus;
            self.fullscreen = true;
            self.nav.focus = true;
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
        if action(ui, self.paths.len() > 1, "Compare", "") {
            self.toggle_compare(ui.ctx());
        }
        ui.separator();
        if action(ui, self.is_edited(&path), "Copy editing settings", "") {
            self.copied = self.store.edits.get(&path);
        }
        if action(ui, self.copied.is_some(), "Paste editing settings…", "") {
            self.paste_plan = Some(Box::new(crate::develop::batch::Paste::new(
                self.copied.clone().unwrap(),
                self.selection(),
            )));
        }
        ui.menu_button("Develop Settings", |ui| self.recipe_menu(ui));
        ui.add_enabled_ui(self.org.ready, |ui| {
            ui.menu_button("Rating", |ui| {
                for i in 0..=5 {
                    let title = if i == 0 {
                        "No Rating".into()
                    } else {
                        "★".repeat(i)
                    };
                    if action(ui, true, &title, &format!("Ctrl+{i}")) {
                        self.label_action(i);
                    }
                }
                ui.separator();
                if action(ui, true, "Toggle Reject", "Alt+Delete") {
                    self.label_action(11);
                }
            });
            ui.menu_button("Label", |ui| {
                for (i, (text, key, rgb)) in [
                    ("Red", "Ctrl+6", [240, 105, 99]),
                    ("Yellow", "Ctrl+7", [240, 190, 70]),
                    ("Green", "Ctrl+8", [104, 201, 142]),
                    ("Blue", "Ctrl+9", [108, 169, 244]),
                    ("Purple", "V", [190, 141, 238]),
                ]
                .into_iter()
                .enumerate()
                {
                    if ui
                        .add(
                            Button::new(organize::label_text(
                                text,
                                C::from_rgb(rgb[0], rgb[1], rgb[2]),
                            ))
                            .shortcut_text(crate::hotkeys::hint(
                                ui.ctx(),
                                false,
                                key,
                            )),
                        )
                        .clicked()
                    {
                        self.label_action(i + 6);
                        ui.close_menu();
                    }
                }
            });
        });
        ui.menu_button("Stacks", |ui| {
            if action(
                ui,
                self.desk.manual.iter().any(|g| g.contains(&path)),
                "Promote to Top of Stack",
                "",
            ) {
                self.promote_manual(&path);
            }
            if action(ui, n > 1, "Group as Stack", "Ctrl+G") {
                self.stack(false);
            }
            if action(ui, n > 1, "Stack selected panorama segments", "") {
                self.stack(false);
            }
            if action(ui, true, "Auto-stack by capture time…", "") {
                self.begin_sequences();
            }
            if action(
                ui,
                self.desk.groups.contains_key(&path),
                "Expand / Collapse",
                "",
            ) {
                self.desk.toggle_group(&path);
                self.org.dirty = true;
            }
            if action(
                ui,
                self.desk.manual.iter().any(|g| g.contains(&path)),
                "Ungroup from Stack",
                "Ctrl+Shift+G",
            ) {
                self.stack(true);
            }
        });
        ui.separator();
        if action(ui, true, "File Info…", "Ctrl+Alt+Shift+I") {
            self.file_info();
        }
        ui.menu_button("Metadata and location", |ui| {
            if action(ui, true, "Map and GPS…", "") {
                self.show_places(ui.ctx());
            }
            if action(ui, true, "Adobe Migration Report…", "") {
                self.migration.open(self.selection(), ui.ctx());
            }
        });
        ui.menu_button("Folder cache", |ui| self.cache_menu(ui));
        if action(
            ui,
            self.org.pending == 0 && self.nav.scan.is_none() && !self.desk.export_dialog.busy(),
            "Manage Files…",
            "",
        ) {
            self.files.open(self.selection(), self.nav.folder.clone());
        }
        if action(ui, true, "Batch Rename…", "Ctrl+Shift+R") {
            self.start_rename();
        }
        if action(ui, true, if n > 1 { "Copy Paths" } else { "Copy Path" }, "") {
            ui.ctx().copy_text(
                self.selection()
                    .iter()
                    .map(|p| p.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        if action(
            ui,
            true,
            if cfg!(windows) {
                "Reveal in Explorer"
            } else {
                "Show in Folder"
            },
            "",
        ) && let Err(e) = reveal(&path)
        {
            self.desk.message = e.to_string();
        }
    }
}
