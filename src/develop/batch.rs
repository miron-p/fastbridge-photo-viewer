//! Staged, explicitly selected transfers. No thumbnail worker until Preview.
use super::*;
mod job;
mod peer;
mod transfer;
mod undo;
use rusqlite::{Connection, params};
use std::collections::BTreeSet;
pub(crate) use transfer::Decision;
const LABELS: [&str; 13] = [
    "Light",
    "Colour",
    "Optics",
    "Detail",
    "Curves",
    "Mixer",
    "Grading / split tones",
    "Effects",
    "Processing version & calibration",
    "Crop / geometry",
    "Masks including gradients",
    "Healing / cloning",
    "Defringe",
];
#[derive(Default, Clone, PartialEq)]
struct Fields {
    pick: [bool; 13],
    delta: [f32; 3],
}
#[test]
fn changed_globals_ignores_finish_policy_without_effects() {
    let source = Recipe { exposure: 1., finish_process: false, ..Default::default() };
    assert!(Fields::changed_global(&source, 0));
    assert!(!Fields::changed_global(&source, 7));
    let mut fields = Fields::default();
    fields.pick[7] = true;
    assert!(!fields.merge(&source, &Recipe::default()).finish_process);
}
impl Fields {
    fn changed_global(source: &Recipe, i: usize) -> bool {
        let mut fields = Self::default();
        fields.pick[i] = true;
        let mut selected = fields.merge(source, &Recipe::default());
        // A processing policy alone is not an adjustment to auto-select.
        selected.finish_process = Recipe::default().finish_process;
        selected != Recipe::default()
    }
    fn active(&self) -> bool {
        self.pick.contains(&true) || self.delta != [0.; 3]
    }
    fn spatial(&self) -> bool {
        self.pick[9..12].contains(&true)
    }
    fn merge(&self, src: &Recipe, dst: &Recipe) -> Recipe {
        let p = self.pick;
        let mut r = dst
            .clone()
            .merge(src.clone(), [p[0], p[1], p[9], p[2], p[3], false]);
        let policy = if p[8] { src } else { dst };
        r.process18 = policy.process18;
        r.refined_detail = policy.refined_detail;
        r.soft_tone = policy.soft_tone;
        r.display_chroma = policy.display_chroma;
        r.camera_colour = policy.camera_colour;
        r.calibration = policy.calibration;
        r.advanced.transfer(&src.advanced, p);
        if p[7] {
            r.finish_process = src.finish_process;
        }
        r.exposure = (r.exposure + self.delta[0]).clamp(-5., 5.);
        r.shadows = (r.shadows + self.delta[1]).clamp(-100., 100.);
        r.temperature = (r.temperature + self.delta[2]).clamp(-100., 100.);
        r
    }
}
/// Workflow transfers never include target-specific geometry, masks or repairs.
/// Keep the compact preference independent of the full transfer dialog's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct GlobalFields([bool; 10]);
impl Default for GlobalFields {
    fn default() -> Self {
        Self([
            true, true, false, false, false, false, false, false, false, false,
        ])
    }
}
impl GlobalFields {
    const INDEX: [usize; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12];
    pub(crate) fn empty(self) -> bool {
        !self.0.contains(&true)
    }
    pub(crate) fn summary(self) -> String {
        Self::INDEX
            .into_iter()
            .zip(self.0)
            .filter_map(|(i, enabled)| enabled.then_some(LABELS[i]))
            .collect::<Vec<_>>()
            .join(", ")
    }
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("All global").clicked() {
                self.0.fill(true);
            }
            if ui.small_button("None").clicked() {
                self.0.fill(false);
            }
        });
        for (i, pick) in Self::INDEX.into_iter().zip(&mut self.0) {
            ui.checkbox(pick, LABELS[i]);
        }
        if self.empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Select a group before the dry run.",
            );
        }
    }
    pub(crate) fn merge(self, source: &Recipe, target: &Recipe) -> Recipe {
        let mut fields = Fields::default();
        for (i, pick) in Self::INDEX.into_iter().zip(self.0) {
            fields.pick[i] = pick;
        }
        fields.merge(source, target)
    }
}
pub(crate) fn global_only(source: &Recipe) -> Recipe {
    GlobalFields([true; 10]).merge(source, &Recipe::default())
}
pub(crate) struct Preview {
    cancel: speed::Cancel,
    rx: mpsc::Receiver<Result<egui::ColorImage>>,
    image: Option<colour::Preview>,
    error: String,
}
impl Drop for Preview {
    fn drop(&mut self) {
        speed::stop(&self.cancel);
    }
}
impl Preview {
    #[cfg(test)]
    pub(crate) fn loaded_size(&mut self) -> Option<[usize; 2]> {
        self.image.as_mut().map(|img| img.get().size())
    }
    pub(crate) fn new(path: PathBuf, r: Recipe, ctx: egui::Context) -> Self {
        Self::checked(path, r, ctx, None)
    }
    fn checked(
        path: PathBuf,
        r: Recipe,
        ctx: egui::Context,
        id: Option<crate::metadata::PhotoId>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = speed::Cancel::default();
        let token = cancel.clone();
        std::thread::spawn(move || {
            let verify = || match id {
                Some(expected) => transfer::check_target(&path, expected),
                None => Ok(()),
            };
            let img = verify()
                .and_then(|_| edited_pixels(&path, r, 640, &token))
                .and_then(|p| verify().map(|_| p))
                .map(|p| {
                    egui::ColorImage::from_rgba_unmultiplied(
                        [p.width() as usize, p.height() as usize],
                        p.as_raw(),
                    )
                });
            let _ = tx.send(img);
            ctx.request_repaint();
        });
        Self {
            cancel,
            rx,
            image: None,
            error: String::new(),
        }
    }
    pub(crate) fn show(&mut self, ui: &mut egui::Ui) -> bool {
        self.show_fitted(ui, 380.)
    }
    pub(crate) fn show_fitted(&mut self, ui: &mut egui::Ui, height: f32) -> bool {
        let Some(t) = self.texture(ui) else {
            return false;
        };
        ui.add(egui::Image::new(t).max_size(egui::vec2(ui.available_width(), height)));
        true
    }
    fn texture(&mut self, ui: &mut egui::Ui) -> Option<&egui::TextureHandle> {
        if let Ok(r) = self.rx.try_recv() {
            match r {
                Ok(img) => {
                    self.image = Some(colour::Preview::new(ui.ctx(), "Transfer preview", img))
                }
                Err(e) => self.error = e,
            }
        }
        if let Some(t) = &mut self.image {
            Some(t.get())
        } else {
            if self.error.is_empty() {
                ui.spinner();
            } else {
                ui.label(&self.error);
            }
            None
        }
    }
}
struct Row {
    identity: crate::metadata::PhotoId,
    path: PathBuf,
    s: Stamp,
    prior: Option<String>,
    initial: Option<Box<Recipe>>,
    summary: String,
}
struct Review {
    source: Recipe,
    files: Vec<PathBuf>,
    rows: Vec<Row>,
    skipped: Vec<String>,
    first_error: Option<String>,
    index: usize,
    approved: BTreeSet<usize>,
    preview: Option<Preview>,
}
#[derive(Default)]
pub(crate) struct Plan {
    one: Option<(Recipe, Recipe, Preview)>,
    fields: Fields,
    review: Option<Box<Review>>,
    error: String,
}
/// Keep the source immutable even if the other window changes or closes.
pub(crate) struct Transfer {
    pub(crate) source: Recipe,
    pub(crate) origin: Option<PathBuf>,
    pub(crate) versions: [Option<String>; 2],
    pub(crate) plan: Plan,
    showing_target: bool,
    peer: Option<peer::Peer>,
    refresh_preview: Option<std::time::Instant>,
}
impl Transfer {
    pub(crate) fn new(source: &Recipe, origin: Option<PathBuf>) -> Box<Self> {
        Box::new(Self {
            source: source.clone(),
            origin,
            versions: Default::default(),
            plan: Plan::default(),
            showing_target: false,
            peer: None,
            refresh_preview: None,
        })
    }
}
fn raw(db: &Connection, k: &[u8]) -> Result<Option<String>> {
    db.prepare_cached("SELECT v FROM recipes WHERE path=?")
        .map_err(err)?
        .query_row([k], |r| r.get(0))
        .optional()
        .map_err(err)
}
fn previous(row: &Row) -> Result<Recipe> {
    match &row.prior {
        Some(s) => serde_json::from_str::<Record>(s)
            .map(|v| v.recipe)
            .map_err(err),
        None => Ok(row.initial.as_deref().cloned().unwrap_or_default()),
    }
}
impl Plan {
    pub(crate) fn approved(&self) -> usize {
        self.review.as_ref().map_or(0, |r| r.approved.len())
    }
    pub(crate) fn approved_sources(
        &self,
    ) -> impl Iterator<Item = (&Path, crate::metadata::PhotoId)> + '_ {
        self.review.iter().flat_map(|v| {
            v.approved.iter().map(|&i| {
                let row = &v.rows[i];
                (row.path.as_path(), row.identity)
            })
        })
    }
    pub(crate) fn approved_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.review
            .iter()
            .flat_map(|v| v.approved.iter().map(|&i| v.rows[i].path.clone()))
    }

    pub(crate) fn active(&self) -> bool {
        self.fields.active()
    }
    fn stage(&self, db: &Connection, files: &[PathBuf], src: &Recipe) -> Result<Box<Review>> {
        self.stage_with(db, files, src, || Ok(()))
    }

    fn stage_with(
        &self,
        db: &Connection,
        files: &[PathBuf],
        src: &Recipe,
        mut step: impl FnMut() -> Result<()>,
    ) -> Result<Box<Review>> {
        if self.fields.pick[10] && src.advanced.uses_depth() {
            return Err("Depth maps belong to one file. Deselect Masks.".into());
        }
        let mut rows = vec![];
        let mut skipped = vec![];
        let mut first_error = None;
        let mut bytes = 0;
        for path in files {
            step()?;
            let result = (|| -> Result<_> {
                let identity = file_id(path)?;
                let s = stamp(path)?;
                let prior = raw(db, catalog::key(path))?;
                // Validate exactly the value retained for the later conflict
                // check. Apply re-reads it inside the write transaction.
                let before = if prior.is_none() {
                    crate::profiles::checked_initial(db, path)?.unwrap_or_default()
                } else {
                    checked_record(prior.as_deref(), path, s)?.recipe
                };
                let after = self.fields.merge(src, &before).validate()?;
                if after == before {
                    return Ok(None);
                }
                let summary = format!(
                    "EV {:+.2} → {:+.2}   Shadows {:+.0} → {:+.0}   Temp {:+.0} → {:+.0}",
                    before.exposure,
                    after.exposure,
                    before.shadows,
                    after.shadows,
                    before.temperature,
                    after.temperature
                );
                Ok(Some(Row {
                    identity,
                    path: path.clone(),
                    s,
                    initial: (prior.is_none() && before != Recipe::default()).then(|| Box::new(before)),
                    prior,
                    summary,
                }))
            })();
            match result {
                Ok(Some(row)) => {
                    bytes += row.prior.as_ref().map_or(0, String::len) + row.initial.as_ref().map_or(0, |r| size_of::<Recipe>() + advanced::history_bytes(&r.advanced, None));
                    if bytes > 32 * 1024 * 1024 {
                        return Err("Review exceeds 32 MiB. Select a smaller batch.".into());
                    }
                    rows.push(row)
                }
                Ok(None) => skipped.push(format!("{} · Already matches", name(path))),
                Err(e) => {
                    let message = format!("{} · {e}", name(path));
                    first_error.get_or_insert_with(|| message.clone());
                    skipped.push(message);
                }
            }
        }
        let approved = if self.fields.spatial() {
            BTreeSet::new()
        } else {
            (0..rows.len()).collect()
        };
        Ok(Box::new(Review {
            source: src.clone(),
            files: files.to_vec(),
            rows,
            skipped,
            first_error,
            index: 0,
            approved,
            preview: None,
        }))
    }
    fn controls(&mut self, ui: &mut egui::Ui, src: &Recipe) {
        let old = self.fields.clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Changed globals").clicked() {
                self.fields = Fields::default();
                for i in (0..8).chain([12]) {
                    self.fields.pick[i] = Fields::changed_global(src, i);
                }
            }
            if ui.button("All global").clicked() {
                self.fields.pick[..8].fill(true);
                self.fields.pick[9..12].fill(false);
                self.fields.pick[8] = false;
                self.fields.pick[12] = true;
            }
            if ui.button("Clear").clicked() {
                *self = Default::default();
            }
        });
        ui.strong("Global adjustments");
        for i in GlobalFields::INDEX.into_iter().chain(9..12) {
            if i == 9 {
                ui.separator();
                ui.strong("Placement review required");
            }
            ui.checkbox(&mut self.fields.pick[i], LABELS[i]);
        }
        ui.separator();
        ui.strong("Add after replacement");
        for (i, label) in ["Exposure EV", "Shadows", "Temperature offset"]
            .iter()
            .enumerate()
        {
            let range = if i == 0 { 5. } else { 100. };
            ui.add(
                egui::Slider::new(&mut self.fields.delta[i], -range..=range)
                    .text(*label)
                    .step_by(if i == 0 { 0.05 } else { 1. }),
            );
        }
        ui.small("Values stop at the slider limits. Temperature is a relative slider offset, not Kelvin.");
        if old != self.fields {
            self.review = None;
            self.one = None;
            self.error.clear();
        }
    }
    fn candidate(&mut self, source: &Recipe, target: &Recipe) -> Result<Option<Recipe>> {
        if !self.active() {
            return Ok(None);
        }
        if self.fields.pick[10] && source.advanced.uses_depth() {
            return Err("Deselect masks. Depth is photo-specific.".into());
        }
        if self
            .one
            .as_ref()
            .is_some_and(|(s, t, _)| s != source || t != target)
        {
            self.one = None;
        }
        self.fields.merge(source, target).validate().map(Some)
    }
    fn preview(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        source: &Recipe,
        target: &Recipe,
        next: &Recipe,
        id: Option<crate::metadata::PhotoId>,
    ) {
        self.error.clear();
        self.one = Some((
            source.clone(),
            target.clone(),
            Preview::checked(path.to_owned(), next.clone(), ctx.clone(), id),
        ));
    }
    pub(crate) fn single(
        &mut self,
        ui: &mut egui::Ui,
        source: &Recipe,
        target: &Recipe,
        path: &Path,
    ) -> Option<Recipe> {
        self.controls(ui, source);
        let next = match self.candidate(source, target) {
            Ok(Some(recipe)) => recipe,
            Ok(None) => return None,
            Err(e) => {
                ui.label(e);
                return None;
            }
        };
        if ui.button("Preview result").clicked() {
            self.preview(ui.ctx(), path, source, target, &next, None);
        }
        let seen = self.one.as_mut().is_some_and(|(_, _, p)| p.show(ui));
        if self.fields.spatial() {
            ui.small("Check placement before applying. Selected groups replace existing ones.");
        }
        ui.add_enabled(
            (!self.fields.spatial() || seen) && next != *target,
            egui::Button::new("Apply settings"),
        )
        .clicked()
        .then_some(next)
    }
    pub(crate) fn panel(&mut self, ui: &mut egui::Ui, src: &Recipe, files: &[PathBuf]) {
        self.panel_inner(ui, src, files, None);
    }

    fn panel_inner(
        &mut self,
        ui: &mut egui::Ui,
        src: &Recipe,
        files: &[PathBuf],
        request: Option<&mut bool>,
    ) {
        let inline_error = request.is_none();
        self.controls(ui, src);
        if self
            .review
            .as_ref()
            .is_some_and(|r| r.source != *src || r.files != files)
        {
            self.review = None;
            self.error.clear();
        }
        if ui
            .add_enabled(
                self.active() && !files.is_empty(),
                egui::Button::new(format!("Review {} targets", files.len())),
            )
            .clicked()
        {
            if let Some(request) = request {
                *request = true;
                return;
            }
            match desk::db().and_then(|db| self.stage(&db, files, src)) {
                Ok(v) => {
                    self.review = Some(v);
                    self.error.clear()
                }
                Err(e) => self.error = e,
            }
        }
        if inline_error && !self.error.is_empty() {
            ui.label(&self.error);
        }
        let Some(v) = &mut self.review else { return };
        ui.label(format!(
            "{} selected  ·  {} changed  ·  {} skipped",
            v.approved.len(),
            v.rows.len(),
            v.skipped.len()
        ));
        if !v.skipped.is_empty() {
            ui.collapsing("Skipped", |ui| {
                for s in &v.skipped {
                    ui.small(s);
                }
            });
        }
        if v.rows.is_empty() {
            return;
        }
        let old = v.index;
        ui.collapsing("Target list", |ui| {
            egui::ScrollArea::vertical()
                .id_salt("transfer-rows")
                .max_height(155.)
                .show_rows(ui, 22., v.rows.len(), |ui, range| {
                    for i in range {
                        let row = &v.rows[i];
                        let tag = if v.approved.contains(&i) {
                            "✓"
                        } else {
                            "–"
                        };
                        if ui
                            .selectable_label(v.index == i, format!("{tag}  {}", name(&row.path)))
                            .on_hover_text(row.path.display().to_string())
                            .clicked()
                        {
                            v.index = i;
                        }
                    }
                });
        });
        if !self.fields.spatial() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Include all").clicked() {
                    v.approved = (0..v.rows.len()).collect();
                }
                if ui.button("Include none").clicked() {
                    v.approved.clear();
                }
            });
        }

        ui.horizontal(|ui| {
            if ui.button("‹").clicked() {
                v.index = v.index.saturating_sub(1);
            }
            let n = v.rows.len();
            ui.add(
                egui::DragValue::new(&mut v.index)
                    .range(0..=n - 1)
                    .custom_formatter(move |x, _| format!("{} / {}", x as usize + 1, n)),
            );
            if ui.button("›").clicked() {
                v.index = (v.index + 1).min(n - 1);
            }
        });
        if old != v.index {
            v.preview = None;
        }
        let row = &v.rows[v.index];
        ui.strong(name(&row.path))
            .on_hover_text(row.path.display().to_string());
        ui.small(&row.summary);
        if ui.button("Preview result").clicked()
            && let Ok(before) = previous(row)
        {
            v.preview = Some(Preview::checked(
                row.path.clone(),
                self.fields.merge(src, &before),
                ui.ctx().clone(),
                Some(row.identity),
            ));
        }
        let seen = v.preview.as_mut().is_some_and(|p| p.show(ui));
        let mut checked = v.approved.contains(&v.index);
        if ui
            .add_enabled(
                checked || seen || !self.fields.spatial(),
                egui::Checkbox::new(&mut checked, "Include this photo"),
            )
            .changed()
        {
            if checked {
                v.approved.insert(v.index);
            } else {
                v.approved.remove(&v.index);
            }
        }
        if self.fields.spatial() {
            ui.small("Preview each target, then include it explicitly. Unchecked photos stay unchanged. Selected groups replace existing ones.");
        }
    }
    pub(super) fn apply(&self, db: &Connection, files: &[PathBuf], source: &Recipe) -> Result<()> {
        self.apply_with(db, files, source, || Ok(()))
    }

    fn apply_with(
        &self,
        db: &Connection,
        files: &[PathBuf],
        source: &Recipe,
        mut step: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let v = self
            .review
            .as_ref()
            .filter(|v| v.source == *source && v.files == files && !v.approved.is_empty())
            .ok_or("Review settings and include at least one target in Sync before saving.")?;
        undo::begin(db)?;
        for &i in &v.approved {
            step()?;
            let row = &v.rows[i];
            transfer::check_target(&row.path, row.identity)?;
            let key = catalog::key(&row.path);
            if raw(db, key)? != row.prior {
                return Err(format!(
                    "{} changed. Save drafts separately and review again.",
                    name(&row.path)
                ));
            }
            if row.prior.is_none() && crate::profiles::checked_initial(db, &row.path)?.unwrap_or_default() != previous(row)? {
                return Err(format!("{} camera defaults changed. Review again.", name(&row.path)));
            }
            persist(
                db,
                &row.path,
                row.s,
                self.fields.merge(source, &previous(row)?),
            )?;
            db.execute(
                "INSERT INTO last_transfer VALUES(?,?,?)",
                params![key, row.prior, raw(db, key)?],
            )
            .map_err(err)?;
            undo::track(db, key, row.identity)?;
        }
        Ok(())
    }
}
pub(crate) struct Paste {
    pub(crate) previous_label: Option<String>,
    source: Recipe,
    files: Vec<PathBuf>,
    plan: Plan,
    undo: Option<undo::Dialog>,
    running: Option<job::Job>,
}
impl Paste {
    pub(crate) fn globals(source: Recipe, files: Vec<PathBuf>) -> Self {
        let mut paste = Self::new(source, files);
        paste.plan.fields.pick[..8].fill(true);
        paste.plan.fields.pick[12] = true;
        paste
    }

    pub(crate) fn relative(files: Vec<PathBuf>, delta: [f32; 3]) -> Self {
        let mut paste = Self::new(Recipe::default(), files);
        paste.plan.fields.delta = delta;
        paste
    }

    #[cfg(test)]
    pub(crate) fn check_previous_plan(&self, targets: &[PathBuf], ev: f32) {
        assert_eq!(self.files, targets);
        assert!(self.plan.review.is_none());
        assert!(!self.plan.fields.spatial());
        let target = Recipe {
            turns: 2,
            ..Default::default()
        };
        let merged = self.plan.fields.merge(&self.source, &target);
        assert_eq!((merged.exposure, merged.turns), (ev, 2));
    }

    fn quick(&mut self, db: &mut Connection) -> Result<Vec<PathBuf>> {
        let tx = db.transaction().map_err(err)?;
        let review = self.plan.stage(&tx, &self.files, &self.source)?;
        if let Some(reason) = &review.first_error {
            return Err(format!("{reason}. No changes applied."));
        }
        if review.rows.is_empty() {
            return Err("Selection already at slider limit.".into());
        }
        self.plan.review = Some(review);
        self.plan.apply(&tx, &self.files, &self.source)?;
        tx.commit().map_err(err)?;
        Ok(self.plan.approved_paths().collect())
    }

    pub(crate) fn new(source: Recipe, files: Vec<PathBuf>) -> Self {
        Self {
            source,
            files,
            plan: Default::default(),
            previous_label: None,
            undo: None,
            running: None,
        }
    }
}
impl Browser {
    pub(crate) fn request_restore(&mut self) {
        let mut p = Paste::new(Default::default(), vec![]);
        p.undo = Some(undo::Dialog::start(self.nav.ctx.clone()));
        self.paste_plan = Some(Box::new(p));
    }
    pub(crate) fn quick_apply(&mut self, delta: [f32; 3]) -> Result<String> {
        let paths = self.selection();
        if paths.is_empty() {
            return Err("Select photos first.".into());
        }
        let count = paths.len();
        let mut paste = Paste::relative(paths, delta);
        if count > 24 {
            self.paste_plan = Some(Box::new(paste));
            return Ok("Review large batches before applying.".into());
        }
        if paste.files.iter().any(|p| self.studio.reserved(p)) {
            return Err("Finish editing the selected photo in Develop first.".into());
        }
        let changed = paste.quick(&mut desk::db()?)?;
        self.refresh_batch(&changed);
        Ok(format!("Updated {} of {count}", changed.len()))
    }

    fn refresh_batch(&mut self, changed: &[PathBuf]) {
        // Preview cache keys include the recipe. Keep unrelated entries and
        // allow a return to the previous recipe to hit the cache immediately.
        self.update_saved(changed);
        self.invalidate_batch(changed);
    }

    fn invalidate_batch(&mut self, changed: &[PathBuf]) {
        self.nav.tiles.invalidate(changed);
        self.ahead.cancel();
        self.desk.compare = Default::default();
        if self.paths.get(self.selected).is_some_and(|p| {
            changed.contains(p)
                || self
                    .store
                    .pairs
                    .get(p)
                    .is_some_and(|jpeg| changed.contains(jpeg))
        }) {
            let reveal = self.nav.reveal;
            self.select(self.selected);
            self.nav.reveal = reveal;
            self.hist_cache = None;
        }
        self.nav.ctx.request_repaint();
    }

    pub(crate) fn paste_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(p) = &mut self.paste_plan else {
            return false;
        };
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut commit = false;
        let mut review = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::camera::reserve_scrollbar(ui);
            ui.vertical_centered(|ui| {
                ui.set_max_width(660.);
                ui.heading(if p.undo.is_some() {
                    "Restore last batch across all folders?"
                } else {
                    "Paste Develop Settings"
                });
                if let Some(label) = &p.previous_label {
                    ui.label(format!("Previous · {label}"));
                }
                if p.undo.is_none() {
                    if !p.plan.error.is_empty() {
                        ui.colored_label(ui.visuals().warn_fg_color, &p.plan.error);
                    }
                    ui.small(format!(
                        "{} targets · Choose settings, then review below",
                        p.files.len()
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(
                            p.undo.as_ref().is_some_and(undo::Dialog::ready)
                                || p.plan
                                    .review
                                    .as_ref()
                                    .is_some_and(|r| !r.approved.is_empty()),
                            egui::Button::new(if p.undo.is_some() {
                                "Restore previous settings"
                            } else {
                                "Apply reviewed settings"
                            }),
                        )
                        .clicked()
                    {
                        commit = true;
                    }
                });
                if let Some(undo) = &mut p.undo {
                    undo.panel(ui, &mut p.plan.error);
                } else {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        p.plan
                            .panel_inner(ui, &p.source, &p.files, Some(&mut review))
                    });
                }
            });
        });
        if !close && (review || commit) {
            if let Err(message) = job::Job::start(p, ctx, review, &self.studio) {
                p.plan.error = message;
                ctx.request_repaint();
            }
            return true;
        }
        if close {
            self.paste_plan = None;
            ctx.request_repaint();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_raw_batch_preserves_camera_defaults_and_rechecks_review() {
        let photo = PathBuf::from("samples/Nikon D40X.NEF");
        let model = crate::profiles::test_camera_model(&photo).unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)").unwrap();
        let mut profile = Recipe::default();
        profile.vignette = 35.;
        let rules = |r: &Recipe| serde_json::json!([{ "model": model, "serial": "", "low": 0, "high": 9999999, "recipe": r }]);
        desk::put(&db, "camera_defaults09", &rules(&profile)).unwrap();
        assert_eq!(crate::profiles::initial(&db, &photo).unwrap().vignette, 35.);
        let png = std::env::temp_dir().join(format!("fastbridge-no-exif-{}.png", std::process::id()));
        image::RgbImage::new(4, 4).save(&png).unwrap();
        assert!(crate::profiles::checked_initial(&db, &png).unwrap().is_none());
        std::fs::remove_file(png).unwrap();
        let files = vec![photo.clone()];
        let mut paste = Paste::relative(files.clone(), [1., 0., 0.]);
        paste.plan.review = Some(paste.plan.stage(&db, &files, &paste.source).unwrap());
        db.execute("UPDATE browser04 SET v='invalid' WHERE k='camera_defaults09'", []).unwrap();
        assert!(paste.plan.apply(&db, &files, &paste.source).is_err());
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
        profile.vignette = 40.;
        desk::put(&db, "camera_defaults09", &rules(&profile)).unwrap();
        assert!(paste.plan.apply(&db, &files, &paste.source).is_err());
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
        paste.quick(&mut db).unwrap();
        let saved = load(&db, &photo, stamp(&photo).unwrap()).unwrap();
        assert_eq!((saved.exposure, saved.vignette), (1., 40.));
        let tx = db.transaction().unwrap();
        undo::Review::inspect(&tx, &Default::default()).unwrap().restore(&tx).unwrap();
        tx.commit().unwrap();
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
        assert_eq!(crate::profiles::initial(&db, &photo).unwrap().vignette, 40.);
        db.execute("UPDATE browser04 SET v='invalid' WHERE k='camera_defaults09'", []).unwrap();
        assert!(Paste::relative(files.clone(), [1., 0., 0.]).quick(&mut db).is_err());
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
        let mut malformed = rules(&profile);
        malformed[0]["low"] = 2000.into();
        malformed[0]["high"] = 100.into();
        desk::put(&db, "camera_defaults09", &malformed).unwrap();
        assert!(Paste::relative(files.clone(), [1., 0., 0.]).quick(&mut db).is_err());
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
        desk::put(&db, "camera_defaults09", &rules(&profile)).unwrap();
        desk::put(&db, "lensfun_auto1", &Some(PathBuf::from("missing-fastbridge-lens-database"))).unwrap();
        assert!(Paste::relative(files.clone(), [1., 0., 0.]).quick(&mut db).is_err());
        assert!(raw(&db, catalog::key(&photo)).unwrap().is_none());
    }
    #[test]
    fn quick_develop_relative_global_and_atomic_undo() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("README.md")];
        let read =
            |db: &Connection, i: usize| load(db, &files[i], stamp(&files[i]).unwrap()).unwrap();
        for (i, p) in files.iter().enumerate() {
            let recipe = Recipe {
                exposure: [-0.7, 0.4][i],
                temperature: [-15., 99.][i],
                turns: 1,
                ..Default::default()
            };
            persist(&db, p, stamp(p).unwrap(), recipe).unwrap();
        }
        let mut paste = Paste::relative(files.clone(), [0.3, -5., 5.]);
        assert_eq!(paste.quick(&mut db).unwrap(), files);
        for i in 0..2 {
            let recipe = read(&db, i);
            assert!((recipe.exposure - [-0.4, 0.7][i]).abs() < 0.0001);
            assert_eq!(recipe.temperature, [-10., 100.][i]);
            assert_eq!(recipe.shadows, -5.);
            assert_eq!(recipe.turns, 1);
        }
        let mut partial = Paste::relative(
            vec![
                files[0].clone(),
                PathBuf::from("missing-fastbridge-photo.nef"),
            ],
            [0.3, 0., 0.],
        );
        assert!(partial.quick(&mut db).is_err());
        assert!((read(&db, 0).exposure + 0.4).abs() < 0.0001);
        let tx = db.transaction().unwrap();
        let undo = undo::Review::inspect(&tx, &Default::default()).unwrap();
        undo.restore(&tx).unwrap();
        tx.commit().unwrap();
        assert_eq!((read(&db, 0).exposure, read(&db, 1).exposure), (-0.7, 0.4));
        let src = Recipe {
            exposure: 1.5,
            turns: 2,
            ..Default::default()
        };
        let mut globals = Paste::globals(src, files.clone());
        assert_eq!(globals.quick(&mut db).unwrap(), files);
        for i in 0..2 {
            assert_eq!((read(&db, i).exposure, read(&db, i).turns), (1.5, 1));
        }
    }
    #[test]
    fn selective_multi_paste_preserves_target_and_checks_conflicts() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("README.md")];
        let src = Recipe {
            exposure: 2.,
            contrast: 42.,
            turns: 2,
            temperature: 35.,
            ..Default::default()
        };
        let dst = Recipe {
            temperature: -12.,
            turns: 1,
            exposure: -0.7,
            ..Default::default()
        };
        persist(&db, &files[0], stamp(&files[0]).unwrap(), dst.clone()).unwrap();
        let mut plan = Plan::default();
        plan.fields.pick[3] = true;
        plan.fields.delta[0] = 0.3;
        plan.review = Some(plan.stage(&db, &files, &src).unwrap());
        let tx = db.transaction().unwrap();
        plan.apply(&tx, &files, &src).unwrap();
        tx.commit().unwrap();
        let a = load(&db, &files[0], stamp(&files[0]).unwrap()).unwrap();
        assert!((a.exposure + 0.4).abs() < 0.0001);
        assert_eq!((a.temperature, a.turns), (-12., 1));
        assert_eq!(
            load(&db, &files[1], stamp(&files[1]).unwrap())
                .unwrap()
                .exposure,
            0.3
        );
        let tx = db.transaction().unwrap();
        undo::Review::inspect(&tx, &Default::default())
            .unwrap()
            .restore(&tx)
            .unwrap();
        tx.commit().unwrap();
        assert_eq!(
            load(&db, &files[0], stamp(&files[0]).unwrap()).unwrap(),
            dst
        );
        assert!(raw(&db, catalog::key(&files[1])).unwrap().is_none());
        plan.fields.pick[9] = true;
        plan.review = Some(plan.stage(&db, &files, &src).unwrap());
        assert!(plan.apply(&db, &files, &src).is_err());
        plan.review.as_mut().unwrap().approved.insert(0);
        let tx = db.transaction().unwrap();
        plan.apply(&tx, &files, &src).unwrap();
        tx.commit().unwrap();
        persist(&db, &files[0], stamp(&files[0]).unwrap(), src.clone()).unwrap();
        let tx = db.transaction().unwrap();
        assert!(
            undo::Review::inspect(&tx, &Default::default())
                .unwrap()
                .restore(&tx)
                .is_err()
        );
        drop(tx);
        assert_eq!(
            load(&db, &files[0], stamp(&files[0]).unwrap()).unwrap(),
            src
        );
    }
}
