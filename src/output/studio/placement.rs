//! Approvals belong to a single frozen dry run. The review holds one small
//! cancellable preview and indices into the same batches used by the queue.
use super::*;
#[derive(Clone, Copy, PartialEq)]
enum Stamp {
    Edited(u64, std::time::SystemTime),
    Imported(crate::metadata::PhotoId),
}
fn stamp(path: &Path) -> Result<Stamp> {
    let m = path
        .metadata()
        .map_err(|e| format!("{} · {e}. Repeat the dry run.", name(path)))?;
    Ok(Stamp::Edited(m.len(), m.modified().map_err(err)?))
}

// Keep only file identities. The actual recipe and branch adjustments already
// live in the immutable Batch, shared with the review, queue and retry path.
pub(in crate::output) struct PlacementGuard {
    active: PathBuf,
    source: Stamp,
    stamps: Vec<Stamp>,
    directory: PathBuf,
}
impl PlacementGuard {
    pub(super) fn capture(active: &Path, files: &[PathBuf], directory: PathBuf) -> Result<Self> {
        Ok(Self {
            active: active.to_owned(),
            source: stamp(active)?,
            stamps: files.iter().map(|p| stamp(p)).collect::<Result<_>>()?,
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
    pub(in crate::output) fn check(&self, batch: &Batch, index: usize) -> Result<()> {
        if batch.folder.canonicalize().map_err(err)? != self.directory {
            return Err("Destination changed. Repeat the dry run.".into());
        }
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
    if crate::metadata::safe_id(path)? != expected {
        return Err(format!(
            "{} changed since import. Inspect it in Browse before exporting.",
            name(path)
        ));
    }
    Ok(())
}

pub(super) fn verify(batches: &VecDeque<Batch>, stop: &speed::Cancel) -> Result<()> {
    for batch in batches {
        let Some(guard) = &batch.placement else {
            continue;
        };
        if batch.folder.canonicalize().map_err(err)? != guard.directory {
            return Err("Destination changed. Repeat the dry run.".into());
        }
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
}
impl Review {
    pub(super) fn add(&mut self, batch: usize, file: usize) {
        self.targets.push((batch, file));
    }
    pub(super) fn ready(&self) -> bool {
        self.stale.is_none() && self.approved == self.targets.len()
    }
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
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, batches: &VecDeque<Batch>) {
        if let Some(e) = &self.stale {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return;
        }
        let Some(&(batch, file)) = self.targets.get(self.approved) else {
            return;
        };
        let total = self.targets.len();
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
            let destination = format!("Output {} · {}", batch + 1, output.display());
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
            let shown = egui::ScrollArea::vertical()
                .max_height((size.y - 190.).max(60.))
                .show(ui, |ui| self.preview.as_mut().is_some_and(|p| p.show(ui)))
                .inner;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(shown, egui::Button::new("Approve placement"))
                    .clicked()
                {
                    self.approve(batches);
                    self.preview = None;
                    close = self.ready() || self.stale.is_some();
                    ctx.request_repaint();
                }
                close |= ui.button("Back to workflow").clicked();
            });
        });
        if close || modal.should_close() {
            self.open = false;
            self.preview = None;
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
    plan.placement.approve(&plan.batches);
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
