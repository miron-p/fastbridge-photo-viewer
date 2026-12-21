use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    Rename,
    Metadata,
    Export,
}
type Chain = Vec<(Step, Defaults)>;
#[derive(Default)]
pub(super) struct Workflows {
    title: String,
    draft: Chain,
    library: Option<BTreeMap<String, Chain>>,
    pub(super) preview: Option<Review>,
}
fn compile(chain: &Chain) -> Result<Vec<Defaults>> {
    if chain.len() > 64 {
        return Err("Limit workflows to 64 steps".into());
    }
    let mut rename: Option<&Defaults> = None;
    let mut metadata: Option<&Defaults> = None;
    let mut jobs = Vec::new();
    for (step, settings) in chain {
        match step {
            Step::Rename => rename = Some(settings),
            Step::Metadata => metadata = Some(settings),
            Step::Export => {
                let mut out = settings.clone();
                if let Some(s) = rename {
                    out.prefix.clone_from(&s.prefix);
                    out.suffix.clone_from(&s.suffix);
                    out.numbering = s.numbering;
                    out.start = s.start;
                    out.uppercase = s.uppercase;
                }
                if let Some(s) = metadata {
                    out.keep = s.keep;
                    out.fields = s.fields;
                    out.copyright = s.copyright;
                    out.override_credits.clone_from(&s.override_credits);
                }
                jobs.push(out);
            }
        }
    }
    if !matches!(chain.last(), Some((Step::Export, _))) {
        return Err("End the workflow with Export".into());
    }
    if jobs.len() > 32 {
        return Err("Limit workflows to 32 exports".into());
    }
    Ok(jobs)
}
impl Dialog {
    pub(super) fn saved_outputs() -> Result<BTreeMap<String, Vec<Defaults>>> {
        let chains: BTreeMap<String, Chain> = desk::get(&desk::db()?, "chains10")?;
        chains
            .into_iter()
            .map(|(name, chain)| Ok((name, compile(&chain)?)))
            .collect()
    }

    pub(super) fn workflow_ui(
        &mut self,
        ui: &mut egui::Ui,
        file: &Path,
        others: &[PathBuf],
    ) -> Option<Vec<Defaults>> {
        if self.sheet_job.is_some() {
            return None;
        }
        ui.collapsing("Workflows • rename, apply metadata and export", |ui| {
            self.workflow_form(ui, file, others)
        })
        .body_returned
        .flatten()
    }
    fn workflow_form(
        &mut self,
        ui: &mut egui::Ui,
        file: &Path,
        others: &[PathBuf],
    ) -> Option<Vec<Defaults>> {
        let mut run = None;
        let w = &mut self.workflows;
        let library = w.library.get_or_insert_with(|| {
            desk::db()
                .and_then(|db| desk::get(&db, "chains10"))
                .unwrap_or_default()
        });
        ui.small("Each step captures the current settings below. Rename and Metadata affect subsequent Export steps. Each Export creates a fresh copy from the original.");
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("workflow-name")
                .selected_text("Load workflow")
                .show_ui(ui, |ui| {
                    for (title, chain) in library.iter() {
                        if ui.button(title).clicked() {
                            w.title.clone_from(title);
                            w.draft.clone_from(chain);
                            w.preview = None;
                            ui.close_menu();
                        }
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut w.title)
                    .hint_text("Workflow name")
                    .desired_width(140.)
                    .char_limit(64),
            );
            if ui.button("New").clicked() {
                w.title.clear();
                w.draft.clear();
                w.preview = None;
            }
        });
        ui.add_enabled_ui(w.draft.len() < 64, |ui| {
            ui.horizontal_wrapped(|ui| {
                for step in [Step::Rename, Step::Metadata, Step::Export] {
                    if ui.button(format!("+ {step:?}")).clicked() {
                        w.draft.push((step, self.settings.clone()));
                    }
                }
            });
        });
        let mut remove = None;
        for i in 0..w.draft.len() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (step, s) = &w.draft[i];
                    let desc = match step {
                        Step::Rename => format!("{}{:?}{}", s.prefix, s.numbering, s.suffix),
                        Step::Metadata => format!("{:?}", s.keep),
                        Step::Export => s.summary(),
                    };
                    ui.label(format!("{}. {step:?}  {desc}", i + 1));
                    if ui
                        .small_button("Load")
                        .on_hover_text("Load this step's settings into Save Options")
                        .clicked()
                    {
                        self.settings = s.clone();
                    }
                    if ui
                        .small_button("Replace")
                        .on_hover_text("Capture current settings for this step")
                        .clicked()
                    {
                        w.draft[i].1 = self.settings.clone();
                    }
                    if ui.small_button("↑").clicked() && i > 0 {
                        w.draft.swap(i, i - 1);
                    }
                    if ui.small_button("↓").clicked() && i + 1 < w.draft.len() {
                        w.draft.swap(i, i + 1);
                    }
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            w.draft.remove(i);
        }
        let title = w.title.trim().to_owned();
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !title.is_empty() && compile(&w.draft).is_ok(),
                    egui::Button::new(if library.contains_key(&title) {
                        "Update workflow"
                    } else {
                        "Save workflow"
                    }),
                )
                .clicked()
            {
                change = Some(true);
            }
            if ui
                .add_enabled(
                    library.contains_key(&title),
                    egui::Button::new("Remove saved workflow"),
                )
                .clicked()
            {
                change = Some(false);
            }
        });
        if let Some(save) = change {
            let mut next = library.clone();
            if save {
                next.insert(title, w.draft.clone());
            } else {
                next.remove(&title);
            }
            match desk::db().and_then(|db| desk::put(&db, "chains10", &next)) {
                Ok(()) => {
                    *library = next;
                    self.notice = "Workflow library updated".into();
                }
                Err(e) => self.notice = e,
            }
        }
        let jobs = match compile(&w.draft) {
            Ok(jobs) => jobs,
            Err(e) => {
                w.preview = None;
                ui.small(e);
                return None;
            }
        };
        let key = PlanKey {
            range: self.range,
            folder: self.folder.clone(),
            custom: String::new(),
            selection: self.selection,
            settings: jobs[0].clone(),
            workflow: jobs.clone(),
        };
        if w.preview.as_ref().is_some_and(|p| p.key != key) {
            w.preview = None;
        }
        ui.small("Uses the destination and photo range below. Individual base-name overrides are ignored. Save runs the single preset only.");
        if ui.button("Dry run workflow").clicked() {
            let files = self.job_files(file, others);
            match Review::new(key, files, self) {
                Ok(review) => self.workflows.preview = Some(review),
                Err(e) => self.notice = e,
            }
        }
        if let Some(review) = &mut self.workflows.preview {
            if review.rows.is_none() {
                review.rows = review.rx.try_recv().ok();
            }
            if let Some((rows, conflicts)) = &review.rows {
                ui.label(format!(
                    "{} output files • {conflicts} conflicts",
                    rows.len()
                ));
                egui::ScrollArea::vertical()
                    .id_salt("workflow-rows")
                    .max_height(130.)
                    .show_rows(ui, 18., rows.len(), |ui, range| {
                        for row in &rows[range] {
                            ui.add(egui::Label::new(row).truncate()).on_hover_text(row);
                        }
                    });
                if ui
                    .add_enabled(
                        *conflicts == 0 && self.queue.len() + jobs.len() <= 32,
                        egui::Button::new(format!(
                            "{} workflow • {} export jobs",
                            if self.running.is_some() {
                                "Queue"
                            } else {
                                "Run"
                            },
                            jobs.len()
                        )),
                    )
                    .clicked()
                {
                    run = Some(jobs);
                    self.workflows.preview = None;
                }
            } else {
                ui.spinner();
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
        run
    }
}
#[test]
fn chain_scopes_and_duplicate_detection() {
    let initial = Defaults {
        suffix: "-share".into(),
        ..Default::default()
    };
    let private = Defaults {
        keep: Keep::None,
        ..Default::default()
    };
    let second = Defaults {
        suffix: "-print".into(),
        keep: Keep::Copyright,
        ..Default::default()
    };
    let mut chain = vec![
        (Step::Rename, initial),
        (Step::Metadata, private),
        (Step::Export, second.clone()),
        (Step::Rename, second.clone()),
        (Step::Export, second.clone()),
    ];
    let steps = compile(&chain).unwrap();
    assert_eq!(steps[0].suffix, "-share");
    assert_eq!(steps[1].suffix, "-print");
    assert_eq!(steps[1].keep, Keep::None);
    chain.push((Step::Metadata, second));
    assert!(compile(&chain).is_err());
    let key = PlanKey {
        folder: std::env::temp_dir(),
        custom: String::new(),
        selection: false,
        settings: steps[0].clone(),
        range: (1, 1),
        workflow: vec![steps[0].clone(), steps[0].clone()],
    };
    let review = Review::new(
        key,
        vec![PathBuf::from(format!(
            "grainstride-check-{}.NEF",
            std::process::id()
        ))],
        &Dialog::default(),
    )
    .unwrap();
    let (rows, conflicts) = review.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((rows.len(), conflicts), (2, 1));
}
