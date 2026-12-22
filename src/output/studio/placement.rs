//! Approvals belong to a single frozen dry run. The review holds one target with an
//! optional comparison preview and indices into the same batches used by the queue.
use super::*;
#[derive(Clone, Copy, PartialEq)]
enum Stamp {
    Edited(crate::metadata::PhotoId),
    Imported(crate::metadata::PhotoId),
}
mod identity;
use identity::stamp;

// Keep only file identities. The actual recipe and branch adjustments already
// live in the immutable Batch, shared with the review, queue and retry path.
pub(in crate::output) struct PlacementGuard {
    active: PathBuf,
    source: Stamp,
    stamps: Vec<Stamp>,
    directory: PathBuf,
    directory_id: (u64, u64),
}
impl PlacementGuard {
    pub(super) fn capture(active: &Path, files: &[PathBuf], directory: PathBuf) -> Result<Self> {
        Ok(Self {
            active: active.to_owned(),
            source: stamp(active)?,
            stamps: files.iter().map(|p| stamp(p)).collect::<Result<_>>()?,
            directory_id: crate::ingest::directory_id(&directory).map_err(err)?,
            directory,
        })
    }
    pub(super) fn imported(
        active: &Path,
        files: &[PathBuf],
        directory: PathBuf,
        ids: &BTreeMap<&Path, crate::metadata::PhotoId>,
    ) -> Result<Self> {
        let receipt = |path: &Path| {
            ids.get(path)
                .copied()
                .map(Stamp::Imported)
                .ok_or_else(|| format!("Missing import receipt for {}", name(path)))
        };
        Ok(Self {
            active: active.to_owned(),
            source: receipt(active)?,
            stamps: files.iter().map(|p| receipt(p)).collect::<Result<_>>()?,
            directory_id: crate::ingest::directory_id(&directory).map_err(err)?,
            directory,
        })
    }
    fn check_path(path: &Path, original: Stamp) -> Result<()> {
        if let Stamp::Imported(expected) = original {
            return check_import(path, expected);
        }
        if stamp(path)? != original {
            return Err(format!(
                "{} changed. Repeat the dry run and review placement again.",
                name(path)
            ));
        }
        Ok(())
    }
    pub(in crate::output) fn check_file(&self, batch: &Batch, index: usize) -> Result<()> {
        Self::check_path(&self.active, self.source)?;
        Self::check_path(&batch.files[index], self.stamps[index])
    }
    fn check_directory(&self, folder: &Path) -> Result<()> {
        let current = folder.canonicalize().map_err(|e| {
            format!(
                "Destination unavailable. Reconnect it and repeat the dry run. {} ({e})",
                folder.display()
            )
        })?;
        if current != self.directory
            || crate::ingest::directory_id(&current).ok() != Some(self.directory_id)
        {
            return Err("Destination changed. Repeat the dry run.".into());
        }
        Ok(())
    }
    pub(in crate::output) fn check(&self, batch: &Batch, index: usize) -> Result<()> {
        self.check_directory(&batch.folder)?;
        if batch.pdf.is_some() {
            Self::check_path(&self.active, self.source)?;
            for (p, s) in batch.files.iter().zip(&self.stamps) {
                Self::check_path(p, *s)?;
            }
            Ok(())
        } else {
            self.check_file(batch, index)
        }
    }
}

pub(super) fn check_import(path: &Path, expected: crate::metadata::PhotoId) -> Result<()> {
    let actual = crate::metadata::safe_id(path).map_err(|e| {
        format!(
            "Cannot verify {}. Check the import drive and repeat the dry run. {e}",
            name(path)
        )
    })?;
    if actual != expected {
        return Err(format!(
            "{} changed since import. Inspect it in Browse before exporting.",
            name(path)
        ));
    }
    Ok(())
}

pub(super) fn verify(batches: &VecDeque<Batch>, stop: &speed::Cancel) -> Result<()> {
    for batch in batches {
        // A reviewed workflow can also contain global-only or saved-edit jobs.
        // Check those destinations before any of the approved jobs can write.
        let guard = batch
            .placement
            .as_ref()
            .ok_or("Missing workflow checks. Repeat the dry run.")?;
        guard.check_directory(&batch.folder)?;
        PlacementGuard::check_path(&guard.active, guard.source)?;
        for (i, p) in batch.files.iter().enumerate() {
            if speed::cancelled(stop) {
                return Err("Cancelled".into());
            }
            PlacementGuard::check_path(p, guard.stamps[i])?;
            if batch.pdf.is_some() && i > 0 {
                continue;
            }
            let out = match &batch.pdf {
                Some(pdf) => pdf.clone(),
                None => batch.prefs.target(p, &batch.folder, &batch.custom, i)?,
            };
            if out.try_exists().map_err(err)? {
                return Err(format!(
                    "{} already exists. Repeat the dry run.",
                    name(&out)
                ));
            }
        }
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Review {
    targets: Vec<(usize, usize)>,
    approved: usize,
    stale: Option<String>,
    open: bool,
    preview: Option<develop::batch::Preview>,
    global: Option<develop::batch::Preview>,
    comparing: bool,
}
impl Review {
    pub(super) fn add(&mut self, batch: usize, file: usize) {
        self.targets.push((batch, file));
    }
    pub(super) fn ready(&self) -> bool {
        self.stale.is_none() && self.approved == self.targets.len()
    }
    #[cfg(test)]
    pub(super) fn required(&self) -> bool {
        !self.targets.is_empty()
    }
    fn approve(&mut self, batches: &VecDeque<Batch>) {
        if self.stale.is_some() {
            return;
        }
        let Some(&(batch, file)) = self.targets.get(self.approved) else {
            return;
        };
        let job = &batches[batch];
        match job
            .placement
            .as_ref()
            .ok_or_else(|| "Repeat the dry run.".to_string())
            .and_then(|guard| guard.check_file(job, file))
        {
            Ok(()) => self.approved += 1,
            Err(e) => self.stale = Some(e),
        }
    }
    fn clear_preview(&mut self) {
        self.preview = None;
        self.global = None;
        self.comparing = false;
    }
    fn rewind(&mut self) {
        self.clear_preview();
        self.approved = self.approved.saturating_sub(1);
        self.open = true;
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, batches: &VecDeque<Batch>) {
        if let Some(e) = &self.stale {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return;
        }
        let total = self.targets.len();
        if self.ready() {
            if total > 0
                && ui
                    .small_button(format!("Undo last placement approval ({total}/{total})"))
                    .clicked()
            {
                self.rewind();
                ui.ctx().request_repaint();
            }
            return;
        }
        let (batch, file) = self.targets[self.approved];
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("Review placement…  {} / {total}", self.approved))
                .clicked()
            {
                self.open = true;
            }
            ui.small("Check crops, masks and repairs or choose Active global edits only.");
        });
        if !self.open {
            return;
        }
        let ctx = ui.ctx();
        let job = &batches[batch];
        let path = &job.files[file];
        let mut close = false;
        let modal = egui::Modal::new("workflow-placement".into()).show(ctx, |ui| {
            let size = ctx.screen_rect().size();
            ui.set_width((size.x - 64.).clamp(160., 660.));
            ui.heading(format!("Placement   {} / {total}", self.approved + 1));
            ui.add(egui::Label::new(name(path)).truncate())
                .on_hover_text(path.display().to_string());
            let output = if let Some(pdf) = &job.pdf {
                pdf.clone()
            } else {
                job.prefs
                    .target(path, &job.folder, &job.custom, file)
                    .unwrap_or_else(|_| job.folder.clone())
            };
            let destination = format!(
                "Output {} · Photo {} · {}",
                batch + 1, file + 1, output.display()
            );
            ui.add(egui::Label::new(&destination).truncate())
                .on_hover_text(&destination);
            if self.preview.is_none() {
                match job.recipe_for(file) {
                    Ok(recipe) => {
                        self.preview = Some(develop::batch::Preview::new(
                            path.clone(),
                            recipe,
                            ctx.clone(),
                        ))
                    }
                    Err(e) => {
                        ui.label(e);
                    }
                }
            }
            // Keep the controls stationary as async renders arrive, including portrait crops.
            let height = (size.y - 218.).clamp(60., 460.);
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
            let mut canvas = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
                egui::Layout::top_down(egui::Align::Center).with_main_align(egui::Align::Center)
            ));
            canvas.set_clip_rect(rect.intersect(ui.clip_rect()));
            let preview = if self.comparing { &mut self.global } else { &mut self.preview };
            let shown = preview.as_mut().is_some_and(|p| p.show_fitted(&mut canvas, height));
            let comparing = self.comparing;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.comparing, false, "All edits");
                // Never start a second decoder while the first is running.
                ui.add_enabled_ui(shown || comparing, |ui| {
                    if ui.selectable_label(comparing, "Globals only").on_hover_text(
                        "Compare without the active crop, geometry, masks or repairs. Output stays on All edits."
                    ).clicked() && !comparing {
                        if self.global.is_none() {
                            if let Some(source) = job.recipe.as_ref() {
                                let recipe = job.adjust.apply(develop::batch::global_only(source));
                                self.global = Some(develop::batch::Preview::new(path.clone(), recipe, ctx.clone()));
                            }
                        }
                        self.comparing = self.global.is_some();
                    }
                });
                ui.small(if comparing { "Comparison only" } else { "Placement preview" });
            });
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.approved > 0, egui::Button::new("Previous")).on_hover_text("Reopen the previous placement for approval").clicked() {
                    self.rewind();
                    ctx.request_repaint();
                } else if ui
                    .add_enabled(shown && !comparing && !self.comparing, egui::Button::new("Approve placement"))
                    .clicked()
                {
                    self.approve(batches);
                    self.clear_preview();
                    close = self.ready() || self.stale.is_some();
                    ctx.request_repaint();
                }
                close |= ui.button("Back to workflow").clicked();
            });
        });
        if close || modal.should_close() {
            self.open = false;
            self.clear_preview();
        }
    }
}

#[test]
fn global_and_local_workflow_branches_require_different_review() {
    let dir = std::env::temp_dir().join(format!("fastbridge-placement-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let active = dir.join("source.png");
    let other = dir.join("target.png");
    let mut inputs = vec![];
    for (path, w, h) in [(&active, 64, 32), (&other, 32, 64)] {
        image::RgbImage::new(w, h).save(path).unwrap();
        inputs.push(Input {
            path: path.clone(),
            stars: 0,
            label: String::new(),
            version: None,
        });
    }
    let mut local = Branch::proof();
    local.edits = flow::Edits::Active;
    let mut global = local.clone();
    global.edits = flow::Edits::Global;
    global.pdf = Some("Globals".into());
    let recipe = Recipe {
        exposure: 0.75,
        turns: 1,
        crop: [0.1, 0.2, 0.08, 0.09],
        ..Default::default()
    };
    recipe.check_ranges().unwrap();
    let mut plan = inspect(
        inputs,
        vec![global, local],
        dir.clone(),
        active,
        recipe.clone(),
        &Default::default(),
    )
    .unwrap();
    assert!(plan.conflicts.is_empty());
    assert_eq!(plan.placement.targets, [(1, 1)]);
    assert!(!plan.placement.ready());
    let clean = plan.batches[0].recipe_for(1).unwrap();
    assert_eq!(clean.exposure, 0.75);
    assert_eq!(clean.crop, Recipe::default().crop);
    assert_eq!(clean.turns, 0);
    assert_eq!(plan.batches[1].recipe_for(1).unwrap(), recipe);
    check_comparison(&mut plan.placement, &plan.batches, false);
    assert!(plan.placement.ready());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn placement_is_per_output_and_rejects_replaced_files_before_run_and_retry() {
    let dir = std::env::temp_dir().join(format!(
        "fastbridge-placement-stamps-{}",
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();
    let print = dir.join("Print");
    let web = dir.join("Web");
    fs::create_dir(&print).unwrap();
    fs::create_dir(&web).unwrap();
    let files = ["active.png", "portrait.png", "landscape.png"].map(|p| dir.join(p));
    let token = speed::Cancel::default();
    for advanced in [
        serde_json::json!({"masks":[{"kind":"Luminance","center":45,"exposure":40},{}]}),
        serde_json::json!({"spots":[{"from":[11000,13000],"to":[15000,17000]}, {}, {}, {}, {}, {}]}),
    ] {
        for (i, p) in files.iter().enumerate() {
            image::RgbImage::new(32 + i as u32, 64).save(p).unwrap();
        }
        let source = Recipe {
            advanced: serde_json::from_value(advanced).unwrap(),
            ..Default::default()
        };
        source.check_ranges().unwrap();
        let inputs = || {
            files
                .iter()
                .enumerate()
                .map(|(i, path)| Input {
                    path: path.clone(),
                    version: None,
                    stars: i as u8,
                    label: String::new(),
                })
                .collect()
        };
        let jobs = || {
            vec![
                Branch {
                    folder: Some(web.clone()),
                    edits: flow::Edits::Active,
                    ..Default::default()
                },
                Branch {
                    folder: Some(print.clone()),
                    edits: flow::Edits::Active,
                    stars: 1,
                    ..Branch::proof()
                },
            ]
        };
        let review = || {
            inspect(
                inputs(),
                jobs(),
                dir.clone(),
                files[0].clone(),
                source.clone(),
                &token,
            )
            .unwrap()
        };
        let mut plan = review();
        assert_eq!(plan.placement.targets, [(0, 1), (0, 2), (1, 0), (1, 1)]);
        for _ in 0..4 {
            assert!(!plan.placement.ready());
            plan.placement.approve(&plan.batches);
        }
        assert!(plan.placement.ready());
        verify(&plan.batches, &token).unwrap();
        let mut stale = review();
        assert!(!stale.placement.ready());
        fs::write(&files[1], b"replacement").unwrap();
        stale.placement.approve(&stale.batches);
        assert!(stale.placement.stale.is_some());
        assert_eq!(stale.placement.approved, 0);
        assert!(verify(&plan.batches, &token).is_err());
        assert!(plan.batches[0].one(1, &token).is_err());
        assert!(plan.batches[1].one(0, &token).is_err());
        fs::write(&files[0], b"changed active source").unwrap();
        assert!(plan.batches[0].one(2, &token).is_err());
        assert!(
            plan.batches[1]
                .placement
                .as_ref()
                .unwrap()
                .check_file(&plan.batches[1], 1)
                .is_err()
        );
        assert_eq!(fs::read_dir(&print).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&web).unwrap().count(), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
fn check_comparison(review: &mut Review, batches: &VecDeque<Batch>, interrupt: bool) {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.));
    let frame = |r: &mut Review, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| r.ui(ui, batches));
            },
        )
    };
    let click = |r: &mut Review, label: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let pos = loop {
            let output = frame(r, vec![]);
            let mut found = None;
            let mut loading = false;
            for shape in output.shapes {
                match shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                        assert!(screen.contains_rect(rect), "{label} {rect:?}");
                        found = Some(rect.center());
                    }
                    _ => (),
                }
            }
            if r.open {
                let p = if r.comparing {
                    &mut r.global
                } else {
                    &mut r.preview
                };
                loading = p.as_mut().and_then(|p| p.loaded_size()).is_none();
            }
            if let Some(pos) = found
                && !loading
            {
                break pos;
            }
            assert!(
                std::time::Instant::now() < until,
                "{label} loading={loading}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        for _ in 0..4 {
            frame(r, vec![egui::Event::PointerMoved(pos)]);
        }
        for pressed in [true, false] {
            frame(
                r,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    };
    review.open = true;
    for _ in 0..5 {
        frame(review, vec![]);
    }
    assert!(review.global.is_none());
    click(review, "Globals only");
    assert!(review.comparing);
    click(review, "Approve placement");
    assert!(review.open && review.comparing && !review.ready());
    let [pw, ph] = review.preview.as_mut().unwrap().loaded_size().unwrap();
    let [gw, gh] = review.global.as_mut().unwrap().loaded_size().unwrap();
    assert!(
        pw > ph && gw < gh,
        "rotation should only affect the full preview"
    );
    click(review, "All edits");
    assert!(!review.comparing);
    click(review, "Approve placement");
    if interrupt {
        assert_eq!(review.approved, 1);
        assert!(!review.ready() && review.open);
        click(review, "Back to workflow");
        assert!(!review.ready() && !review.open);
        assert!(review.preview.is_none() && review.global.is_none());
        for _ in 0..5 {
            frame(review, vec![]);
        }
        click(review, "Review placement…  1 / 3");
        assert!(review.open && review.approved == 1);
        click(review, "Previous");
        assert_eq!(review.approved, 0);
        for i in 1..=3 {
            assert!(!review.ready());
            click(review, "Approve placement");
            assert_eq!(review.approved, i);
        }
        assert!(review.ready() && !review.open);
        return;
    }
    assert!(review.ready() && review.preview.is_none() && review.global.is_none());
    click(review, "Undo last placement approval (1/1)");
    assert!(!review.ready() && review.open);
    for _ in 0..5 {
        frame(review, vec![]);
    }
    click(review, "Approve placement");
}

#[test]
fn interrupted_review_rechecks_three_targets_source_and_mixed_outputs() {
    let dir = std::env::temp_dir().join(format!("fb-interrupted-{}", std::process::id()));
    let print = dir.join("Print");
    let web = dir.join("Web");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&print).unwrap();
    fs::create_dir(&web).unwrap();
    let files =
        ["active", "portrait", "square", "landscape"].map(|stem| dir.join(format!("{stem}.png")));
    for (p, (w, h)) in files.iter().zip([(72, 36), (32, 64), (48, 48), (64, 32)]) {
        image::RgbImage::new(w, h).save(p).unwrap();
    }
    let token = speed::Cancel::default();
    let recipe = Recipe {
        exposure: 0.75,
        turns: 1,
        crop: [0.1, 0.2, 0.08, 0.09],
        advanced: serde_json::from_value(serde_json::json!({
            "masks":[{"kind":"Luminance","center":45,"exposure":40},{}],
            "spots":[{"from":[11000,13000],"to":[15000,17000]}, {}, {}, {}, {}, {}]
        }))
        .unwrap(),
        ..Default::default()
    };
    recipe.check_ranges().unwrap();
    let dry_run = || {
        inspect(
            files
                .iter()
                .map(|path| Input {
                    path: path.clone(),
                    stars: 0,
                    label: String::new(),
                    version: None,
                })
                .collect(),
            vec![
                Branch {
                    folder: Some(print.clone()),
                    edits: flow::Edits::Active,
                    ..Branch::proof()
                },
                Branch {
                    folder: Some(web.clone()),
                    edits: flow::Edits::Global,
                    ..Branch::proof()
                },
            ],
            dir.clone(),
            files[0].clone(),
            recipe.clone(),
            &token,
        )
        .unwrap()
    };
    let mut plan = dry_run();
    assert!(plan.conflicts.is_empty());
    assert_eq!(plan.placement.targets, [(0, 1), (0, 2), (0, 3)]);
    for i in 1..=3 {
        assert_eq!(plan.batches[0].recipe_for(i).unwrap(), recipe);
        assert_eq!(
            plan.batches[1].recipe_for(i).unwrap(),
            Recipe {
                exposure: 0.75,
                ..Default::default()
            }
        );
    }
    check_comparison(&mut plan.placement, &plan.batches, true);
    verify(&plan.batches, &token).unwrap();
    let collision = plan.batches[1].pdf.as_ref().unwrap();
    fs::write(collision, b"existing").unwrap();
    assert!(verify(&plan.batches, &token).is_err());
    assert_eq!(fs::read(collision).unwrap(), b"existing");
    fs::remove_file(collision).unwrap();
    fs::rename(&web, dir.join("old-web")).unwrap();
    fs::create_dir(&web).unwrap();
    assert!(verify(&plan.batches, &token).is_err());
    assert!(plan.batches[1].one(0, &token).is_err());
    fs::remove_dir(&web).unwrap();
    fs::rename(dir.join("old-web"), &web).unwrap();
    verify(&plan.batches, &token).unwrap();
    fs::rename(&print, dir.join("old-print")).unwrap();
    fs::create_dir(&print).unwrap();
    assert!(verify(&plan.batches, &token).is_err());
    assert!(plan.batches[0].one(0, &token).is_err());
    let mut restarted = dry_run();
    assert_eq!(restarted.placement.approved, 0);
    restarted.placement.approve(&restarted.batches);
    assert_eq!(restarted.placement.approved, 1);
    fs::write(&files[0], b"changed active source").unwrap();
    restarted.placement.approve(&restarted.batches);
    assert!(restarted.placement.stale.is_some() && !restarted.placement.ready());
    assert!(verify(&restarted.batches, &token).is_err());
    assert_eq!(fs::read_dir(&print).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&web).unwrap().count(), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_source_uses_project_slots_for_images_sheets_and_placement() {
    let dir = std::env::temp_dir().join(format!("fb-proof-versions-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("portrait.png");
    image::RgbImage::from_pixel(48, 36, image::Rgb([64, 80, 90]))
        .save(&path)
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    let first = Recipe {
        turns: 1,
        ..Default::default()
    };
    let copies = BTreeMap::from([
        (
            "Bright".to_owned(),
            Recipe {
                exposure: 1.,
                ..Default::default()
            },
        ),
        (
            "Dark".to_owned(),
            Recipe {
                exposure: -1.,
                ..Default::default()
            },
        ),
    ]);
    let mut dialog = Dialog::default();
    let choice = |name: &str| {
        Some((
            name.to_owned(),
            Some(crate::deliver::CopyCheck {
                digest: crate::deliver::copy_hash(&copies[name]).unwrap(),
                id: None,
            }),
        ))
    };
    dialog.set_project_copies(vec![None, choice("Bright"), choice("Dark")]);
    let inputs = (0..3)
        .map(|i| Input {
            path: path.clone(),
            stars: i as u8,
            label: String::new(),
            version: dialog.project_versions.get(&i).cloned(),
        })
        .collect();
    let mut images = Branch::default();
    images.output.numbering = Numbering::Append;
    let mut sheet = Branch::proof();
    sheet.stars = 1;
    let mut local = Branch::proof();
    local.pdf = Some("Local".into());
    local.edits = flow::Edits::Active;
    let mut calls = 0;
    let plan = inspect_with(
        inputs,
        vec![images, sheet, local],
        dir.clone(),
        path.clone(),
        first.clone(),
        &Default::default(),
        project_resolver(&dialog.project_copy_checks, |_| {
            calls += 1;
            Ok(copies.clone())
        }),
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert!(plan.conflicts.is_empty());
    assert_eq!(plan.placement.targets, [(2, 1), (2, 2)]);
    let images = &plan.batches[0];
    let sheet = &plan.batches[1];
    assert_eq!(images.recipe_for(0).unwrap(), first);
    for (i, label) in ["Bright", "Dark"].into_iter().enumerate() {
        assert_eq!(images.recipe_for(i + 1).unwrap(), copies[label]);
        assert_eq!(sheet.recipe_for(i).unwrap(), copies[label]);
    }
    let bright = images.one(1, &Default::default()).unwrap();
    let dark = images.one(2, &Default::default()).unwrap();
    assert_ne!(bright, dark);
    let sample = |p| image::open(p).unwrap().to_rgb8().get_pixel(16, 16)[0];
    assert!(sample(bright) > sample(dark));
    assert!(sheet.one(0, &Default::default()).unwrap().is_file());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}
