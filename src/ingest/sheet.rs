use super::*;
#[derive(Default)]
pub(super) struct Sheet {
    pub enabled: bool,
    order: Vec<usize>,
    preview: Option<crate::colour::Preview>,
    zoom: f32,
    tile: Option<f32>,
    from: String,
    until: String,
    sessions: Vec<Session>,
    current: usize,
    isolate: bool,
    gap: usize,
}
struct Session {
    start: (u64, i32),
    end: i32,
    files: std::ops::Range<usize>,
}
fn sessions(times: impl Iterator<Item = Option<(u64, i32)>>, gap: i32) -> Vec<Session> {
    let mut groups: Vec<Session> = Vec::new();
    for (i, t) in times.enumerate() {
        let Some((day, m)) = t else {
            continue;
        };
        if let Some(last) = groups.last_mut()
            && last.files.end == i
            && last.start.0 == day
            && m - last.end <= gap
        {
            last.end = m;
            last.files.end = i + 1;
        } else {
            groups.push(Session {
                start: (day, m),
                end: m,
                files: i..i + 1,
            })
        }
    }
    groups
}
impl Sheet {
    pub(super) fn size_control(&mut self, ui: &mut egui::Ui) {
        let default_size = if ui.ctx().screen_rect().height() < 500. {
            115.
        } else if ui.ctx().screen_rect().width() >= 1200. {
            190.
        } else {
            135.
        };
        if ui.max_rect().width() < 405. {
            ui.spacing_mut().slider_width = 64.;
        }
        ui.label("Size");
        ui.add(
            egui::Slider::new(self.tile.get_or_insert(default_size), 115.0..=250.)
                .show_value(false),
        )
        .on_hover_text("Thumbnail size");
    }

    fn group(&mut self, files: &[Entry], s: &Settings) {
        self.sessions = sessions(
            self.order.iter().map(|&i| s.shoot_time(&files[i])),
            [60, 30, 120, 240][self.gap],
        );
        self.current = 0;
    }
    pub fn sort(&mut self, files: &[Entry], s: &Settings) {
        self.order = (0..files.len()).collect();
        self.order.sort_by_cached_key(|&i| {
            let time = s.shoot_time(&files[i]);
            (
                time.map(|t| t.0).or_else(|| s.date_for(&files[i])),
                time.map(|t| t.1),
            )
        });
        self.group(files, s);
        self.isolate = false;
        self.preview = None;
    }
    pub fn preview(&mut self, ctx: &egui::Context, img: egui::ColorImage) {
        self.preview = Some(crate::colour::Preview::new(ctx, "import_inspect", img));
        self.zoom = 0.35;
    }
}
impl Dialog {
    pub(super) fn contact(&mut self, ui: &mut egui::Ui, columns: bool) {
        let settings = &self.settings;
        if let Some(preview) = &mut self.sheet.preview {
            let texture = preview.get();
            let mut close = false;
            ui.horizontal(|ui| {
                close = ui.button("Back to photos").clicked();
                ui.add(egui::Slider::new(&mut self.sheet.zoom, 0.2..=2.).text("Preview zoom"));
            });
            egui::ScrollArea::both()
                .id_salt("import_zoom")
                .max_height(if columns {
                    ui.available_height().clamp(120., 760.)
                } else {
                    380.
                })
                .show(ui, |ui| {
                    ui.add(
                        egui::Image::new(texture)
                            .fit_to_exact_size(texture.size_vec2() * self.sheet.zoom),
                    );
                });
            if close {
                self.sheet.preview = None;
            }
            return;
        }
        let mut inspect = None;
        let dates_id = ui.make_persistent_id("import_dates");
        let mut dates = |ui: &mut egui::Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("From");
                ui.add(
                    egui::TextEdit::singleline(&mut self.sheet.from)
                        .hint_text("YYYY-MM-DD")
                        .desired_width(100.),
                );
                ui.label("Through");
                ui.add(
                    egui::TextEdit::singleline(&mut self.sheet.until)
                        .hint_text("YYYY-MM-DD")
                        .desired_width(100.),
                );
                if ui.button("Select range").clicked() {
                    match (
                        super::shoot::calendar(&self.sheet.from),
                        super::shoot::calendar(&self.sheet.until),
                    ) {
                        (Some(a), Some(b)) if a <= b => {
                            for f in &mut self.files {
                                f.selected =
                                    settings.date_for(f).is_some_and(|d| (a..=b).contains(&d));
                            }
                        }
                        _ => self.status = "Choose a valid inclusive date range".into(),
                    }
                }
            });
            if !self.sheet.sessions.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Split after");
                    if egui::ComboBox::from_id_salt("shoot gap")
                        .width(74.)
                        .show_index(ui, &mut self.sheet.gap, 4, |i| {
                            ["1 hour", "30 min", "2 hours", "4 hours"][i]
                        })
                        .changed()
                    {
                        self.sheet.group(&self.files, settings);
                    }
                    let groups = &self.sheet.sessions;
                    let label = |i: usize| {
                        let g = &groups[i];
                        let (d, m) = g.start;
                        format!(
                            "{}  {:02}:{:02} - {:02}:{:02}  ({} file{})",
                            date(d),
                            m / 60,
                            m % 60,
                            g.end / 60,
                            g.end % 60,
                            g.files.len(),
                            if g.files.len() == 1 { "" } else { "s" }
                        )
                    };
                    egui::ComboBox::from_id_salt("shoot groups")
                        .width(246.)
                        .selected_text(label(self.sheet.current))
                        .show_ui(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(186.).show_rows(
                                ui,
                                20.,
                                groups.len(),
                                |ui, range| {
                                    for i in range {
                                        ui.selectable_value(&mut self.sheet.current, i, label(i));
                                    }
                                },
                            );
                        });
                    ui.checkbox(&mut self.sheet.isolate, "Show shoot only")
                        .on_hover_text("Other checked files remain selected for import.");
                    let only = ui.button("Select shoot").clicked();
                    if only || ui.button("Add shoot").clicked() {
                        if only {
                            for f in &mut self.files {
                                f.selected = false;
                            }
                        }
                        for &index in &self.sheet.order[groups[self.sheet.current].files.clone()] {
                            let f = &mut self.files[index];
                            if f.existing.is_none() {
                                f.selected = true;
                            }
                        }
                    }
                    ui.small("Capture times only");
                });
            }
        };
        if columns {
            egui::CollapsingHeader::new("Dates and shoots")
                .id_salt("import_dates")
                .show(ui, dates);
        } else {
            dates(ui);
        }
        let visible = if self.sheet.isolate
            && let Some(group) = self.sheet.sessions.get(self.sheet.current)
        {
            ui.small("Showing one shoot. Check the total selected before importing. Other shoots can still be selected.");
            &self.sheet.order[group.files.clone()]
        } else {
            &self.sheet.order[..]
        };
        let width = if columns {
            self.sheet.tile.unwrap_or(135.)
        } else {
            135.
        };
        let cols = ((ui.available_width() - 8.) / (width + 8.)).floor().max(1.) as usize;
        let image_height = ((width - 7.) * 2. / 3.).round();
        let tile_height = image_height + 60.;
        egui::ScrollArea::vertical()
            .id_salt("import_contact")
            .max_height(if columns { ui.available_height().clamp(145.,760.) } else { 330. })
            .show_rows(ui, tile_height + 4., visible.len().div_ceil(cols), |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        for &index in visible.iter().skip(row * cols).take(cols) {
                            let file = &mut self.files[index];
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.set_height(tile_height);
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut file.selected, "");
                                    if let Some(d) = settings.date_for(file) {
                                        let text = date(d);
                                        if ui
                                            .add(egui::Button::new(egui::RichText::new(&text).size(13.)).small().truncate())
                                            .on_hover_text("Use this shoot date for the range")
                                            .clicked()
                                        {
                                            self.sheet.from = text.clone();
                                            self.sheet.until = text;
                                            if columns {
                                                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                                                    ui.ctx(), dates_id, false
                                                );
                                                state.set_open(true);
                                                state.store(ui.ctx());
                                            }
                                        }
                                    }
                                });
                                let area = egui::vec2(width - 7., image_height);
                                if let Some(Ok(tile)) = self.thumbs.get(&file.src) {
                                    if ui
                                        .add(
                                            egui::Image::new(tile)
                                                .fit_to_exact_size(area)
                                                .maintain_aspect_ratio(true)
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text("Inspect preview")
                                        .clicked()
                                    {
                                        inspect = Some(file.src.clone());
                                    }
                                } else {
                                    if decode::supported(&file.src) {
                                        self.thumbs.request(ui.ctx(), file.src.clone(), None);
                                    }
                                    ui.add_sized(
                                        area,
                                        egui::Label::new(decode::extension(&file.src)),
                                    );
                                }
                                ui.add(egui::Label::new(crate::name(&file.src)).truncate())
                                    .on_hover_text(file.src.display().to_string());
                                if let Some(reason) = file.existing {
                                    ui.small(reason);
                                }
                            });
                        }
                    });
                }
            });
        if let Some(path) = inspect {
            self.run("Loading frame", move |work| {
                let frame = decode::browse(&path, 1600, &work.stop, &mut None)?
                    .0
                    .to_rgba8();
                Ok(Outcome::Preview(egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width() as usize, frame.height() as usize],
                    frame.as_raw(),
                )))
            })
        }
    }
}

#[test]
fn separate_sessions_preserve_pairs_and_skip_untimed() {
    let times = [
        None,
        Some((1, 10)),
        Some((1, 10)),
        Some((1, 70)),
        Some((1, 131)),
        Some((2, 0)),
    ];
    let groups = sessions(times.into_iter(), 60);
    assert_eq!(
        groups.iter().map(|g| g.files.clone()).collect::<Vec<_>>(),
        [1..4, 4..5, 5..6]
    );
    assert_eq!(sessions(times.into_iter(), 30).len(), 4);
}
