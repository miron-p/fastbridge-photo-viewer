//! Source lists belong to the export dialog, independently of browser navigation.
use super::*;

pub(super) enum Pick {
    Folder(PathBuf),
    Files(Vec<PathBuf>),
}

impl Pick {
    fn read(self) -> Result<Vec<PathBuf>> {
        let files = match self {
            Self::Folder(dir) => decode::files(&dir)?,
            Self::Files(paths) => {
                let mut seen = std::collections::HashSet::new();
                let mut files = Vec::new();
                for path in paths {
                    if !decode::supported(&path) || !path.is_file() {
                        return Err(format!(
                            "Unsupported or unavailable photo: {}",
                            path.display()
                        ));
                    }
                    if seen.insert(path.clone()) {
                        files.push(path);
                    }
                }
                files
            }
        };
        if files.is_empty() {
            return Err("No supported photos found. The previous source is unchanged.".into());
        }
        Ok(files)
    }
}

impl Dialog {
    fn change_source(&mut self, files: Option<Vec<PathBuf>>) {
        self.local = files.map(Arc::new);
        self.selection = self.local.as_ref().is_some_and(|v| v.len() > 1);
        self.same = false;
        self.custom.clear();
        self.plan = None;
        self.workflows.preview = None;
        self.range = (1, usize::MAX);
        self.notice.clear();
    }
    pub(super) fn edits(&self, first: &Path, active: &Path, recipe: Recipe) -> Option<Recipe> {
        (self.local.is_none() && (first == active || self.same)).then_some(recipe)
    }
    pub(super) fn sources_ui(&mut self, ui: &mut egui::Ui) -> bool {
        if let Some(rx) = &self.scanning {
            match rx.try_recv() {
                Ok(Ok(files)) => self.change_source(Some(files)),
                Ok(Err(reason)) => self.notice = reason,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Source scan interrupted".into()
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading photos…");
                        if ui.button("Cancel scan").clicked() {
                            self.scanning = None;
                        }
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return false;
                }
            }
            self.scanning = None;
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Source");
            if ui
                .selectable_label(self.local.is_none(), "Original selection")
                .clicked()
                && self.local.is_some()
            {
                self.change_source(None);
            }
            if ui.button("Choose files…").clicked() {
                pick = rfd::FileDialog::new().pick_files().map(Pick::Files);
            }
            if ui
                .button("Choose folder…")
                .on_hover_text("Photos directly in this folder, sorted by path")
                .clicked()
            {
                pick = rfd::FileDialog::new().pick_folder().map(Pick::Folder);
            }
        });
        if let Some(input) = pick {
            let (tx, rx) = mpsc::channel();
            let ctx = ui.ctx().clone();
            match std::thread::Builder::new()
                .name("export-sources".into())
                .spawn(move || {
                    let _ = tx.send(input.read());
                    ctx.request_repaint();
                }) {
                Ok(_) => {
                    self.scanning = Some(rx);
                    ui.ctx().request_repaint();
                    return false;
                }
                Err(e) => self.notice = err(e),
            }
        }
        if let Some(list) = &self.local {
            let first = &list[0];
            ui.add(
                egui::Label::new(format!(
                    "{} local photos • saved edits only • first: {}",
                    list.len(),
                    name(first)
                ))
                .truncate(),
            )
            .on_hover_text(first.display().to_string());
        }
        true
    }
    pub(super) fn waiting_ui(&mut self, ui: &mut egui::Ui) {
        if self.queue.is_empty() {
            return;
        }
        let queue_view = self.view.base == 3;
        egui::CollapsingHeader::new("Manage waiting jobs")
            .id_salt(("waiting", queue_view))
            .default_open(queue_view)
            .show(ui, |ui| {
                let mut action = None;
                let len = self.queue.len();
                egui::ScrollArea::vertical()
                    .id_salt("waiting-exports")
                    .max_height(if queue_view {
                        (ui.available_height() * 0.65).max(90.)
                    } else {
                        90.
                    })
                    .show(ui, |ui| {
                        for (i, batch) in self.queue.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                                    action = Some((i, Some(i - 1)));
                                }
                                if ui
                                    .add_enabled(i + 1 < len, egui::Button::new("Down"))
                                    .clicked()
                                {
                                    action = Some((i, Some(i + 1)));
                                }
                                if ui.small_button("Remove").clicked() {
                                    action = Some((i, None));
                                }
                                let source = &batch.files[0];
                                ui.add(
                                    egui::Label::new(format!(
                                        "{} • {} photos • {} -> {}",
                                        if batch.pdf.is_some() {
                                            "PDF"
                                        } else {
                                            batch.prefs.format.title()
                                        },
                                        batch.files.len(),
                                        name(source),
                                        batch.pdf.as_ref().unwrap_or(&batch.folder).display()
                                    ))
                                    .truncate(),
                                )
                                .on_hover_text(format!(
                                    "{}\n{}\n{}",
                                    source.display(),
                                    if batch.pdf.is_some() {
                                        "PDF contact sheet".into()
                                    } else {
                                        batch.prefs.summary()
                                    },
                                    batch.pdf.as_ref().unwrap_or(&batch.folder).display()
                                ));
                            });
                        }
                    });
                if let Some((i, to)) = action {
                    if let Some(j) = to {
                        self.queue.swap(i, j);
                    } else {
                        self.queue.remove(i);
                        self.plan = None;
                        self.workflows.preview = None;
                    }
                }
            });
    }
}
#[test]
fn local_sources_are_independent_even_when_first_is_active() {
    let p = PathBuf::from("first.ARW");
    let q = PathBuf::from("second.NEF");
    let r = Recipe {
        exposure: 2.0,
        ..Default::default()
    };
    let mut d = Dialog {
        same: true,
        custom: "stale".into(),
        ..Default::default()
    };
    assert_eq!(d.edits(&q, &p, r.clone()).unwrap().exposure, 2.);
    d.change_source(Some(vec![p.clone(), q.clone()]));
    assert!(!d.same && d.custom.is_empty() && d.selection);
    assert!(d.edits(&p, &p, r.clone()).is_none());
    let frozen = d.local.clone().unwrap();
    d.change_source(None);
    assert!(d.edits(&q, &p, r.clone()).is_none());
    assert_eq!(d.edits(&p, &p, r).unwrap().exposure, 2.);
    assert_eq!(frozen.as_slice(), [p, q]);
}
#[test]
fn read_sources_sort_folders_and_preserve_explicit_order() {
    let dir =
        std::env::temp_dir().join(format!("grainstride-export-sources-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let a = dir.join("a.ARW");
    let b = dir.join("b.jpg");
    let x = dir.join("x.txt");
    for path in [&a, &b, &x] {
        fs::write(path, []).unwrap();
    }
    let nested = dir.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("c.dng"), []).unwrap();
    assert_eq!(
        Pick::Folder(dir.clone()).read().unwrap(),
        [a.clone(), b.clone()]
    );
    assert!(Pick::Files(vec![x]).read().is_err());
    assert_eq!(
        Pick::Files(vec![b.clone(), a.clone(), b.clone()])
            .read()
            .unwrap(),
        [b, a]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn review_checks_waiting_jobs_in_same_folder() {
    let folder = std::env::temp_dir();
    let input = PathBuf::from(format!("grainstride-waiting-{}.NEF", std::process::id()));
    let mut d = Dialog::default();
    let b = Batch::benchmark_fixture(folder.clone(), input.clone(), Recipe::default());
    let key = PlanKey {
        folder,
        custom: String::new(),
        selection: false,
        settings: b.prefs.clone(),
        range: (1, 1),
        workflow: vec![],
    };
    d.queue.push_back(b);
    let review = Review::new(key, vec![input], &d).unwrap();
    let (rows, n) = review.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(n, 1);
    assert!(rows[0].contains("running or queued"));
}
