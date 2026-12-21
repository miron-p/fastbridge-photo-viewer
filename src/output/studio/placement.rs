//! Approvals belong to a single frozen dry run. The review holds one small
//! cancellable preview and indices into the same batches used by the queue.
use super::*;
#[derive(Default)]
pub(super) struct Review {
    targets: Vec<(usize, usize)>,
    approved: usize,
    open: bool,
    preview: Option<develop::batch::Preview>,
}
impl Review {
    pub(super) fn add(&mut self, batch: usize, file: usize) {
        self.targets.push((batch, file));
    }
    pub(super) fn ready(&self) -> bool {
        self.approved == self.targets.len()
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, batches: &VecDeque<Batch>) {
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
            ui.add(egui::Label::new(job.folder.display().to_string()).truncate());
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
                    self.approved += 1;
                    self.preview = None;
                    close = self.ready();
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
        crop: [0.1, 0.2, 0.8, 0.9],
        ..Default::default()
    };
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
    plan.placement.approved = 1;
    assert!(plan.placement.ready());
    std::fs::remove_dir_all(dir).unwrap();
}
