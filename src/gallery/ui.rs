use super::*;
use eframe::egui;
use std::sync::mpsc::{self, Receiver};
enum Event {
    Progress(usize),
    Built(Result<Built>),
    Imported(Result<(Picks, Vec<String>)>),
}
#[derive(Default)]
pub struct Dialog {
    paths: Vec<PathBuf>,
    s: Settings,
    token: speed::Cancel,
    rx: Option<Receiver<Event>>,
    status: String,
    report: Vec<String>,
    picks: Option<Picks>,
    pub filter: Option<Picks>,
    paste: String,
    import: bool,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        speed::stop(&self.token)
    }
}
impl Dialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut dialog = Self::default();
        dialog.import = paths.is_empty();
        dialog.paths = paths;
        dialog.s = Settings {
            title: "Selected photographs".into(),
            mark: "PROOF".into(),
            individual: true,
            part: 1000,
            ..Default::default()
        };
        dialog
    }
    fn start(&mut self, ctx: &egui::Context, root: Option<PathBuf>) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = "Working…".into();
        self.token = Default::default();
        let token = self.token.clone();
        let paths = self.paths.clone();
        let s = self.s.clone();
        let text = self.paste.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let event = if let Some(root) = root {
                Event::Built(build(&s, &paths, &root, &token, |n| {
                    let _ = tx.send(Event::Progress(n));
                    ctx.request_repaint();
                }))
            } else {
                Event::Imported(returned(&text, &token))
            };
            let _ = tx.send(event);
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Event::Progress(n)) => {
                    self.status = format!("Rendered {n} of {}", self.paths.len());
                    continue;
                }
                Ok(Event::Built(Ok(v))) => {
                    self.s.previous = v.previous;
                    self.status = v.message;
                }
                Ok(Event::Imported(Ok((p, report)))) => {
                    self.status = format!(
                        "{} of {} matched. Open the source folder before filtering.",
                        p.len(),
                        report.len()
                    );
                    self.picks = Some(p);
                    self.report = report;
                }
                Ok(Event::Built(Err(e)) | Event::Imported(Err(e))) => self.status = e,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => self.status = "Gallery worker stopped".into(),
            }
            self.rx = None;
        }
    }
    fn configure(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.s;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut s.mode, Mode::Portfolio, "Portfolio");
            ui.selectable_value(&mut s.mode, Mode::Proof, "Client proofs");
            ui.selectable_value(&mut s.mode, Mode::Delivery, "Final downloads");
        });
        ui.separator();
        egui::Grid::new("web-gallery-details").show(ui, |ui| {
            for (label, v) in [
                ("Title", &mut s.title),
                ("Photographer", &mut s.artist),
                ("Contact email (public)", &mut s.email),
            ] {
                ui.label(label);
                ui.text_edit_singleline(v);
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose logo…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Logo", &["png", "jpg"])
                    .pick_file()
            {
                s.logo = Some(p);
            }
            if let Some(p) = &s.logo {
                ui.label(p.file_name().unwrap_or_default().to_string_lossy());
                if ui.small_button("Remove logo").clicked() {
                    s.logo = None;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, t) in ["Grid", "Story", "Contact sheet"].into_iter().enumerate() {
                ui.selectable_value(&mut s.layout, i, t);
            }
            ui.checkbox(&mut s.dark, "Dark theme");
        });
        match s.mode {
            Mode::Proof => {
                ui.horizontal(|ui| {
                    ui.label("Watermark");
                    ui.text_edit_singleline(&mut s.mark);
                });
                ui.add(
                    egui::Slider::new(&mut s.limit, 0..=self.paths.len())
                        .text("Favourites limit • 0 for unlimited"),
                );
                ui.small("1600 px watermarked previews. Clients can still save visible images. Keep this FastBridge profile to import returned choices.");
            }
            Mode::Portfolio => {
                ui.small("1600 px previews. No download buttons.");
            }
            Mode::Delivery => {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut s.full, "Full resolution instead of 2400 px");
                    ui.checkbox(&mut s.individual, "Individual JPEGs");
                    ui.checkbox(&mut s.zip, "ZIP");
                });
                if s.zip {
                    ui.add(
                        egui::Slider::new(&mut s.part, 250..=2000).text("MB per ZIP • approximate"),
                    );
                }
                ui.label("Every photo listed below will be delivered without a watermark. Review the selection first.");
            }
        }
        ui.separator();
        ui.strong(format!(
            "{} photos • first image is the cover",
            self.paths.len()
        ));
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("gallery-inventory")
            .max_height(155.)
            .show_rows(ui, 23., self.paths.len(), |ui, range| {
                for i in range {
                    ui.horizontal(|ui| {
                        for (label, to) in [
                            ("Cover", 0),
                            ("↑", i.saturating_sub(1)),
                            ("↓", (i + 1).min(self.paths.len() - 1)),
                            ("×", usize::MAX),
                        ] {
                            if ui.small_button(label).clicked() {
                                action = Some((i, to))
                            }
                        }
                        ui.label(format!(
                            "P{:04}   {}",
                            i + 1,
                            self.paths[i]
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                        ))
                        .on_hover_text(self.paths[i].display().to_string());
                    });
                }
            });
        if let Some((i, to)) = action {
            if to == usize::MAX {
                self.paths.remove(i);
            } else {
                let p = self.paths.remove(i);
                self.paths.insert(to, p);
            }
        }
        ui.small("Choose a parent folder. FastBridge creates a new website with saved edits, no original metadata and no uploads. Protect private files through your host.");
        let ready = !self.paths.is_empty()
            && (s.mode != Mode::Proof || !s.mark.trim().is_empty())
            && (s.mode != Mode::Delivery || s.individual || s.zip);
        if ui
            .add_enabled(ready, egui::Button::new("Build website…"))
            .clicked()
            && let Some(root) = rfd::FileDialog::new().pick_folder()
        {
            self.start(ui.ctx(), Some(root));
        }
    }
    fn receive(&mut self, ui: &mut egui::Ui) {
        ui.label("Open the client’s favourites.json or paste the returned text.");
        if ui.button("Open choices…").clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("Choices", &["json"])
                .pick_file()
        {
            self.report.clear();
            self.picks = None;
            self.paste.clear();
            match fs::metadata(&p).and_then(|m| {
                if m.len() <= 8 * 1024 * 1024 {
                    fs::read_to_string(p)
                } else {
                    Err(std::io::Error::other("File too large"))
                }
            }) {
                Ok(t) => self.paste = t,
                Err(e) => self.status = e.to_string(),
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("paste")
            .max_height(88.)
            .show(ui, |ui| {
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.paste)
                            .desired_width(f32::INFINITY)
                            .desired_rows(3),
                    )
                    .changed()
                {
                    self.report.clear();
                    self.picks = None;
                }
            });
        if ui.button("Review matches").clicked() {
            self.report.clear();
            self.picks = None;
            self.start(ui.ctx(), None);
        }
        if let Some(p) = &self.picks
            && !p.is_empty()
        {
            if ui
                .button("Filter current folder to these choices")
                .clicked()
            {
                self.filter = Some(p.clone());
            }
            if ui.button("Review delivery of matched files only").clicked() {
                self.paths = p.keys().cloned().collect();
                self.paths.sort_by_key(|path| p.get(path).cloned());
                self.import = false;
                self.s.mode = Mode::Delivery;
                self.status="Delivery uses the latest saved edits. Check every listed file before building.".into();
            }
            ui.small("Notes appear in Filters. Clear removes the temporary filter. Existing stars and labels are unchanged.");
        }
        egui::ScrollArea::vertical()
            .id_salt("notes")
            .max_height(240.)
            .show(ui, |ui| {
                for row in &self.report {
                    ui.label(row);
                    ui.separator();
                }
            });
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        self.poll();
        let mut open = true;
        egui::Window::new("Web Gallery and Client Proofs")
            .default_width(620.)
            .collapsible(false)
            .open(&mut open)
            .vscroll(true)
            .show(ctx, |ui| {
                if self.rx.is_some() {
                    ui.spinner();
                    if ui.button("Cancel").clicked() {
                        speed::stop(&self.token);
                    }
                } else {
                    ui.horizontal(|ui| {
                        let create = ui.selectable_value(&mut self.import, false, "Create website");
                        if !self.import {
                            crate::guidance::first_use(ctx, "Gallery", create.rect);
                        }
                        ui.selectable_value(&mut self.import, true, "Import client choices");
                    });
                    ui.separator();
                    if self.import {
                        self.receive(ui)
                    } else {
                        self.configure(ui)
                    }
                }
                if !self.status.is_empty() {
                    ui.separator();
                    ui.label(&self.status);
                }
            });
        open && self.filter.is_none()
    }
}
