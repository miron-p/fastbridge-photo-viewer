//! Workflow is deliberately lazy. A dry run freezes the exact batches to send to the
//! ordinary export queue, including per-branch order and numbering. The active
//! edit is captured here. Other edits are loaded by the normal export worker.
use super::*;
use std::collections::{HashSet, VecDeque};
mod camera_filter;
mod flow;
mod placement;
mod sites;
pub(super) use flow::Adjust;
pub(super) use placement::PlacementGuard;
use sites::{Site, SiteKind};

const KEY: &str = "workflow-branches-2";
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Branch {
    disconnected: bool,
    edits: flow::Edits,
    sync_fields: develop::batch::GlobalFields,
    adjust: Adjust,
    // None keeps the original per-image recipe format.
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    site: Option<SiteKind>,
    title: String,
    extension: String,
    stars: u8,
    label: String,
    camera: String,
    output: Defaults,
    // Machine-local paths do not travel with a shared workflow.
    #[serde(skip)]
    folder: Option<PathBuf>,
}
impl Branch {
    fn proof() -> Self {
        Self {
            title: "Contact sheet".into(),
            pdf: Some("Proof".into()),
            output: Defaults {
                sheet: sheet::Sheet::proof(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn matches_marks_and_type(&self, path: &Path, stars: u8, label: &str) -> bool {
        stars >= self.stars
            && (self.label.trim().is_empty()
                || self.label.trim().eq_ignore_ascii_case(label.trim()))
            && (self.extension.trim().is_empty()
                || self.extension.split(',').any(|ext| {
                    !ext.trim().is_empty()
                        && path.extension().and_then(|v| v.to_str()).is_some_and(|s| {
                            s.eq_ignore_ascii_case(ext.trim().trim_start_matches('.'))
                        })
                }))
    }
    fn new(title: &str, output: Defaults) -> Self {
        Self {
            title: title.into(),
            output,
            ..Default::default()
        }
    }
}
type Library = BTreeMap<String, Vec<Branch>>;
#[derive(Default)]
pub(super) struct Studio {
    loaded: bool,
    tag_revision: u64,
    library: Library,
    legacy: BTreeMap<String, Vec<Defaults>>,
    title: String,
    branches: Vec<Branch>,
    selected: usize,
    node: flow::Node,
    reveal: bool,
    pending: Option<Pending>,
    plan: Option<Plan>,
}
struct Pending {
    launching: bool,
    rx: mpsc::Receiver<Result<Plan>>,
    stop: speed::Cancel,
}
impl Drop for Pending {
    fn drop(&mut self) {
        speed::stop(&self.stop);
    }
}
struct Plan {
    sites: Vec<Site>,
    ready_site: Option<usize>,
    placement: placement::Review,
    batches: VecDeque<Batch>,
    rows: Vec<String>,
    conflicts: Vec<Conflict>,
    only_conflicts: bool,
}
#[derive(Clone, Copy, Debug)]
struct Conflict {
    row: usize,
    branch: usize,
    node: flow::Node,
}
impl Plan {
    // Store only indexes for problem rows. Filtering never changes frozen jobs or numbering.
    fn flag(&mut self, branch: usize, node: flow::Node) {
        self.conflicts.push(Conflict {
            row: self.rows.len(),
            branch,
            node,
        });
        self.only_conflicts = true;
    }
    fn review_row(&self, index: usize) -> (&str, Option<Conflict>) {
        if self.only_conflicts {
            let conflict = self.conflicts[index];
            (&self.rows[conflict.row], Some(conflict))
        } else {
            let issue = self
                .conflicts
                .binary_search_by_key(&index, |c| c.row)
                .ok()
                .map(|i| self.conflicts[i]);
            (&self.rows[index], issue)
        }
    }
}
pub(super) type Receipts = Arc<[(PathBuf, crate::metadata::PhotoId)]>;

struct Input {
    version: Option<String>,
    path: PathBuf,
    stars: u8,
    label: String,
}
struct Drag(usize);

fn retry_row(batch: &Batch, index: usize) -> Result<String> {
    if index >= batch.task_count() {
        return Err("Invalid task index".into());
    }
    if let Some(pdf) = &batch.pdf {
        return Ok(format!("{} photos → {}", batch.files.len(), pdf.display()));
    }
    let file = &batch.files[index];
    let dest = batch
        .prefs
        .target(file, &batch.folder, &batch.custom, index)?;
    Ok(format!(
        "#{}   {} → {}",
        index + 1,
        name(file),
        dest.display()
    ))
}

fn pdf_target(dir: &Path, stem: &str) -> Result<PathBuf> {
    let stem = stem.trim();
    let stem = if stem.to_ascii_lowercase().ends_with(".pdf") {
        &stem[..stem.len() - 4]
    } else {
        stem
    };
    if stem.is_empty() || stem.chars().count() > 128 {
        return Err("Use a PDF name of 1 to 128 characters".into());
    }
    // Reuse the image exporter's separator, device-name and control checks.
    let prefs = Defaults {
        suffix: String::new(),
        ..Default::default()
    };
    Ok(prefs
        .target(Path::new("example.raw"), dir, stem, 0)?
        .with_extension("pdf"))
}

fn portable(branches: &mut [Branch]) -> Result<()> {
    if !(1..=32).contains(&branches.len()) {
        return Err("Use 1–32 outputs".into());
    }
    for branch in branches {
        branch.folder = None;
        branch.validate_site()?;
        if let Some(stem) = &branch.pdf {
            pdf_target(Path::new("."), stem)?;
            branch
                .output
                .sheet
                .preview_caption(Path::new("example.raw"), 0)?;
        }
        let o = &mut branch.output;
        if o.watermark.picture {
            return Err(
                "Choose text watermarking or disable image logos before sharing a recipe".into(),
            );
        }
        // Avoid inheriting a stale logo path from a text watermark.
        let mut value = serde_json::to_value(&o.watermark).map_err(err)?;
        value["path"] = serde_json::json!("");
        o.watermark = serde_json::from_value(value).map_err(err)?;
        if branch.edits == flow::Edits::Selective && branch.sync_fields.empty() {
            return Err("Select settings to sync before sharing this workflow.".into());
        }
        if !branch.adjust.valid()
            || branch.stars > 5
            || !(1..=100).contains(&o.quality)
            || !(32..=32000).contains(&o.edge)
            || !(1..=2400).contains(&o.ppi)
        {
            return Err("Invalid output settings".into());
        }
        o.target(Path::new("example.raw"), Path::new("."), "", 0)?;
    }
    Ok(())
}

#[cfg(test)]
fn inspect(
    inputs: Vec<Input>,
    branches: Vec<Branch>,
    folder: PathBuf,
    active: PathBuf,
    recipe: Recipe,
    stop: &speed::Cancel,
) -> Result<Plan> {
    inspect_project(
        inputs,
        branches,
        folder,
        active,
        recipe,
        stop,
        &BTreeMap::new(),
        None,
    )
}

fn inspect_project(
    inputs: Vec<Input>,
    branches: Vec<Branch>,
    folder: PathBuf,
    active: PathBuf,
    recipe: Recipe,
    stop: &speed::Cancel,
    hashes: &BTreeMap<usize, crate::deliver::CopyCheck>,
    receipts: Option<&Receipts>,
) -> Result<Plan> {
    // Preserve the verified transfer order. Never substitute the current
    // Browse selection or new files found in the destination.
    let mut ids = BTreeMap::new();
    if let Some(receipts) = receipts {
        if inputs.len() != receipts.len() || inputs.first().is_none_or(|i| i.path != active) {
            return Err("Selection changed after import. Start again from Browse.".into());
        }
        for (input, (path, id)) in inputs.iter().zip(receipts.iter()) {
            if speed::cancelled(stop) {
                return Err("Cancelled".into());
            }
            if input.path != *path || ids.insert(path.as_path(), *id).is_some() {
                return Err("Selection changed after import. Start again from Browse.".into());
            }
            placement::check_import(path, *id)?;
        }
    }
    inspect_guarded(
        inputs,
        branches,
        folder,
        active,
        recipe,
        stop,
        project_resolver(hashes, develop::versions::delivery_versions),
        &ids,
        hashes,
    )
}

fn project_resolver<'a>(
    hashes: &'a BTreeMap<usize, crate::deliver::CopyCheck>,
    mut versions: impl FnMut(&Path) -> Result<BTreeMap<String, Recipe>> + 'a,
) -> impl FnMut(usize, &Path, &str) -> Result<Recipe> + 'a {
    move |index, path, version| {
        crate::deliver::resolve_copy(path, version, hashes.get(&index), &mut versions)
    }
}

#[cfg(test)]
fn inspect_with(
    inputs: Vec<Input>,
    branches: Vec<Branch>,
    folder: PathBuf,
    active: PathBuf,
    recipe: Recipe,
    stop: &speed::Cancel,
    resolve: impl FnMut(usize, &Path, &str) -> Result<Recipe>,
) -> Result<Plan> {
    inspect_guarded(
        inputs,
        branches,
        folder,
        active,
        recipe,
        stop,
        resolve,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
}

fn inspect_guarded(
    inputs: Vec<Input>,
    branches: Vec<Branch>,
    folder: PathBuf,
    active: PathBuf,
    recipe: Recipe,
    stop: &speed::Cancel,
    mut resolve: impl FnMut(usize, &Path, &str) -> Result<Recipe>,
    ids: &BTreeMap<&Path, crate::metadata::PhotoId>,
    hashes: &BTreeMap<usize, crate::deliver::CopyCheck>,
) -> Result<Plan> {
    let mut copies = BTreeMap::new();
    let mut shared_source = None;
    let active_index = inputs.iter().position(|i| i.path == active);
    let active_version = active_index.and_then(|i| inputs[i].version.as_deref());
    let mut names = HashSet::new();
    let mut plan = Plan {
        sites: vec![],
        ready_site: None,
        placement: Default::default(),
        batches: VecDeque::new(),
        rows: vec![],
        conflicts: vec![],
        only_conflicts: false,
    };
    let mut cameras = camera_filter::Cache::default();
    for (branch, b) in branches.into_iter().enumerate() {
        if b.disconnected {
            plan.rows
                .push(format!("{}    Disconnected · skipped", b.title));
            continue;
        }
        b.validate_site()?;
        if !b.adjust.valid() {
            return Err(format!("Invalid adjustment settings for {}", b.title));
        }
        plan.rows.push(format!(
            "{}    {}    {}",
            b.title,
            b.edits.title(),
            b.adjust.summary()
        ));
        if b.edits == flow::Edits::Selective {
            if b.sync_fields.empty() {
                return Err(format!(
                    "{} · Select settings to sync before running.",
                    b.title
                ));
            }
            plan.rows.push(format!(
                "{}  →  {}  ·  Preserve each target’s crop and local edits",
                name(&active),
                b.sync_fields.summary()
            ));
        }
        let dir = b.folder.clone().unwrap_or_else(|| folder.clone());
        if !dir.is_dir() {
            return Err(format!("Choose an available destination for {}", b.title));
        }
        let canonical = dir.canonicalize().map_err(err)?;
        let pdf = b
            .pdf
            .as_deref()
            .map(|stem| pdf_target(&dir, stem))
            .transpose()?;
        let mut site = None;
        let mut files = vec![];
        let mut branch_copies = BTreeMap::new();
        let mut active_slot = None;
        let camera = b.camera.trim().to_lowercase();
        for (i, input) in inputs.iter().enumerate() {
            if speed::cancelled(stop) {
                return Err("Cancelled".into());
            }
            if !b.matches_marks_and_type(&input.path, input.stars, &input.label)
                || !cameras.matches(&input.path, &camera)?
            {
                continue;
            }
            if let Some(kind) = b.site {
                if site.is_none() {
                    site = Some(Site::new(kind, &b, &dir)?);
                }
                let draft = site.as_mut().unwrap();
                draft.add(input, hashes.get(&i), ids)?;
                plan.rows.push(format!(
                    "{} · #{} · {} · {}",
                    kind.title(),
                    draft.count(),
                    name(&input.path),
                    input.version.as_deref().unwrap_or("Working edit")
                ));
                continue;
            }
            if Some(i) == active_index {
                active_slot = Some(files.len());
            }
            let mut display = name(&input.path).to_owned();
            match b.edits {
                flow::Edits::Saved | flow::Edits::Selective => {
                    if let Some(version) = &input.version {
                        display.push_str(&format!("  [{version}]"));
                        // The active version was captured when leaving Deliver.
                        // Resolve others once on this dry-run worker, after filters.
                        if Some(i) != active_index {
                            if let std::collections::btree_map::Entry::Vacant(slot) =
                                copies.entry(i)
                            {
                                let snapshot = resolve(i, &input.path, version).map_err(|why| {
                                    format!("{display} - {why}. Check the version in Deliver.")
                                })?;
                                slot.insert(Arc::new(snapshot));
                            }
                            // The output slot differs from the project index after filtering.
                            branch_copies.insert(files.len(), Arc::clone(&copies[&i]));
                        }
                    }
                }
                flow::Edits::Active | flow::Edits::Global => {
                    if let Some(version) = active_version {
                        display.push_str(&format!("  [active copy: {version}]"));
                    }
                }
                flow::Edits::Neutral => {}
            }
            if pdf.is_some() {
                let caption = b.output.sheet.preview_caption(&input.path, files.len())?;
                let missing = !input.path.is_file();
                if missing {
                    plan.flag(branch, flow::Node::Source);
                }
                plan.rows.push(format!(
                    "{}{}    #{}   {}    {}",
                    if missing { "Source missing · " } else { "" },
                    b.title,
                    files.len() + 1,
                    display,
                    caption
                ));
                files.push(input.path.clone());
                continue;
            }
            let target = b.output.target(&input.path, &dir, "", files.len())?;
            let identity = canonical
                .join(target.file_name().ok_or("Missing output filename")?)
                .to_string_lossy()
                .to_lowercase();
            let (problem, details) = if !input.path.is_file() {
                (Some(flow::Node::Source), "Source missing".to_owned())
            } else if !names.insert(identity) {
                let hint = if b.output.numbering == Numbering::Document {
                    "Duplicate output · Try Document Name + Serial"
                } else {
                    "Duplicate output · Choose a different branch suffix or folder"
                };
                (Some(flow::Node::Name), hint.to_owned())
            } else if target.try_exists().map_err(err)? {
                (Some(flow::Node::Output), "Already exists".to_owned())
            } else {
                match Fields::read(&input.path, &b.output) {
                    Ok(fields) => {
                        let entries = ["Copyright", "Artist", "Make", "Model"]
                            .into_iter()
                            .zip(fields.0)
                            .filter(|(_, v)| !v.is_empty())
                            .map(|(k, v)| format!("{k} = {v}"))
                            .collect::<Vec<_>>();
                        (
                            None,
                            if entries.is_empty() {
                                "No EXIF".into()
                            } else {
                                entries.join(" • ")
                            },
                        )
                    }
                    Err(reason) => (
                        Some(flow::Node::Metadata),
                        format!("Metadata unavailable • {reason}"),
                    ),
                }
            };
            if let Some(node) = problem {
                plan.flag(branch, node);
            }
            plan.rows.push(if problem.is_some() {
                format!(
                    "{details} · {}   {} → {}",
                    b.title,
                    display,
                    target.display()
                )
            } else {
                format!(
                    "{}   {} → {}   {details}",
                    b.title,
                    display,
                    target.display()
                )
            });
            files.push(input.path.clone());
        }
        if let Some(site) = site {
            plan.rows.push(format!(
                "{} · {} photos → {} · Review in Deliver",
                b.title,
                site.count(),
                dir.display()
            ));
            plan.sites.push(site);
            continue;
        }
        if files.is_empty() {
            plan.rows.push(format!("{}    No matching photos", b.title));
            continue;
        }
        if let Some(target) = &pdf {
            let identity = canonical
                .join(target.file_name().ok_or("Missing PDF name")?)
                .to_string_lossy()
                .to_lowercase();
            let issue = if !names.insert(identity) {
                "Duplicate output"
            } else if target.try_exists().map_err(err)? {
                "Already exists"
            } else {
                ""
            };
            if !issue.is_empty() {
                plan.flag(branch, flow::Node::Sheet);
            }
            plan.rows.push(format!(
                "{}{}{}    {} photos, {} pages   →   {}",
                issue,
                if issue.is_empty() { "" } else { " · " },
                b.title,
                files.len(),
                files.len().div_ceil(b.output.sheet.capacity()),
                target.display()
            ));
        }
        // Imported batches keep their receipt identities through queue and
        // retry, including PDFs and branches without placement approvals.
        let placement = if !plan.conflicts.is_empty() {
            None
        } else if ids.is_empty() {
            Some(PlacementGuard::capture(&active, &files, canonical)?)
        } else {
            Some(PlacementGuard::imported(
                &active,
                &files,
                canonical.clone(),
                ids,
            )?)
        };
        let (first, same) = match b.edits {
            flow::Edits::Saved | flow::Edits::Selective => {
                ((active_slot == Some(0)).then(|| recipe.clone()), false)
            }
            flow::Edits::Global => (Some(develop::batch::global_only(&recipe)), true),
            flow::Edits::Active => {
                if develop::batch::global_only(&recipe) != recipe
                    && files.len() > usize::from(active_slot.is_some())
                {
                    for i in 0..files.len() {
                        if Some(i) != active_slot {
                            if recipe.advanced.uses_depth() {
                                return Err("Depth masks belong to the source file. Choose active global edits only or each photo’s saved edits.".into());
                            }
                            plan.placement.add(plan.batches.len(), i);
                        }
                    }
                }
                (Some(recipe.clone()), true)
            }
            flow::Edits::Neutral => (Some(Recipe::default()), true),
        };
        let sync = (b.edits == flow::Edits::Selective).then(|| {
            let source = shared_source.get_or_insert_with(|| Arc::new(recipe.clone()));
            (b.sync_fields, Arc::clone(source))
        });
        let schedule_folder = if pdf.is_none() {
            fs::canonicalize(&dir).ok()
        } else {
            None
        };
        plan.batches.push_back(Batch {
            schedule_folder,
            placement,
            sync,
            copies: (!branch_copies.is_empty()).then(|| Arc::new(branch_copies)),
            adjust: b.adjust,
            pdf,
            files: files.into(),
            folder: dir,
            recipe: first,
            same,
            custom: String::new(),
            source: None,
            prefs: b.output,
        });
    }
    plan.check_sites()?;
    Ok(plan)
}
impl Studio {
    fn invalidate(&mut self) {
        self.pending = None;
        self.plan = None;
    }
    fn replace(&mut self, title: String, branches: Vec<Branch>) {
        self.title = title;
        self.branches = branches;
        self.selected = 0;
        self.node = Default::default();
        self.reveal = true;
        self.invalidate();
    }
    fn library_ui(&mut self, ui: &mut egui::Ui, defaults: &Defaults, notice: &mut String) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("saved-actions")
                .selected_text("Load workflow")
                .show_ui(ui, |ui| {
                    let mut next = None;
                    for (name, list) in &self.library {
                        if ui.button(name).clicked() {
                            next = Some((name.clone(), list.clone()));
                        }
                    }
                    if !self.legacy.is_empty() {
                        ui.separator();
                        ui.small("From Save Options");
                    }
                    for (name, outputs) in &self.legacy {
                        if ui.button(name).clicked() {
                            next = Some((
                                name.clone(),
                                outputs
                                    .iter()
                                    .enumerate()
                                    .map(|(i, o)| {
                                        Branch::new(&format!("Export {}", i + 1), o.clone())
                                    })
                                    .collect(),
                            ));
                        }
                    }
                    if self.library.is_empty() && self.legacy.is_empty() {
                        ui.weak("No saved recipes");
                    }
                    if let Some((title, branches)) = next {
                        self.replace(title, branches);
                        ui.close_menu();
                    }
                });
            if ui.button("New").clicked() {
                self.replace(String::new(), vec![Branch::new("Export", defaults.clone())]);
            }
            if ui.button("Web + Print").clicked() {
                let web = Defaults {
                    resize: true,
                    edge: 1920,
                    suffix: "-web".into(),
                    ..Default::default()
                };
                let print = Defaults {
                    quality: 100,
                    suffix: "-print".into(),
                    ..Default::default()
                };
                self.replace(
                    "Web + Print".into(),
                    vec![Branch::new("Web", web), Branch::new("Print", print)],
                );
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.title)
                    .desired_width(160.)
                    .char_limit(64)
                    .hint_text("Workflow name"),
            );
            let title = self.title.trim().to_owned();
            if ui
                .add_enabled(
                    !title.is_empty(),
                    egui::Button::new(if self.library.contains_key(&title) {
                        "Update recipe"
                    } else {
                        "Save recipe"
                    }),
                )
                .on_hover_text("Destinations are chosen for each run")
                .clicked()
            {
                let result = desk::db().and_then(|db| {
                    let mut list: Library = desk::get(&db, KEY)?;
                    let mut saved = self.branches.clone();
                    for branch in &mut saved {
                        branch.folder = None
                    }
                    list.insert(title, saved);
                    desk::put(&db, KEY, &list)?;
                    self.library = list;
                    Ok(())
                });
                *notice = result
                    .err()
                    .unwrap_or_else(|| "Recipe saved without destination paths".into());
            }
            if ui.button("Duplicate").clicked() {
                self.title = format!("{} copy", self.title.chars().take(59).collect::<String>());
            }
            if ui.button("Import…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Workflow", &["json"])
                    .pick_file()
            {
                let result = (|| -> Result<()> {
                    if fs::metadata(&path).map_err(err)?.len() > 1_048_576 {
                        return Err("Recipe exceeds 1 MiB".into());
                    }
                    let mut list: Vec<Branch> =
                        serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
                    portable(&mut list)?;
                    self.replace(String::new(), list);
                    Ok(())
                })();
                *notice = result.err().unwrap_or_else(|| {
                    "Imported for review. Choose destinations before running.".into()
                });
            }
            if ui
                .button("Export recipe…")
                .on_hover_text("Includes text watermarks and credit overrides")
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name("workflow.json")
                    .save_file()
            {
                let result = (|| -> Result<()> {
                    let mut list = self.branches.clone();
                    portable(&mut list)?;
                    let bytes = serde_json::to_vec_pretty(&list).map_err(err)?;
                    fs::File::create_new(path)
                        .map_err(err)?
                        .write_all(&bytes)
                        .map_err(err)
                })();
                *notice = result.err().unwrap_or_else(|| "Recipe exported".into());
            }
        });
    }
    fn cards(&mut self, ui: &mut egui::Ui, defaults: &Defaults) {
        ui.strong("Output branches");
        ui.small("Each branch uses its own edit settings. Drag a grip to reorder.");
        let mut action = None;
        for (i, b) in self.branches.iter().enumerate() {
            ui.push_id(i, |ui| {
                let response = egui::Frame::group(ui.style())
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.dnd_drag_source(ui.id().with("drag"), Drag(i), |ui| {
                                ui.label("Drag")
                            });
                            if ui
                                .selectable_label(
                                    i == self.selected,
                                    format!("{}   {}", i + 1, b.title),
                                )
                                .clicked()
                            {
                                self.selected = i;
                            }
                            if i > 0 && ui.small_button("Up").clicked() {
                                action = Some((i, i - 1));
                            }
                            if i + 1 < self.branches.len() && ui.small_button("Down").clicked() {
                                action = Some((i, i + 1));
                            }
                        });
                        if b.disconnected {
                            ui.weak("Disconnected · skipped");
                        } else {
                            ui.small(format!("{}   ·   {}", b.edits.title(), b.adjust.summary()));
                        }
                        if let Some(kind) = b.site {
                            ui.label(format!("{} · Review in Deliver", kind.title()));
                        } else if let Some(stem) = &b.pdf {
                            ui.label(format!(
                                "PDF  ·  {} photos per page  ·  {}",
                                b.output.sheet.capacity(),
                                stem
                            ));
                        } else {
                            ui.label(b.output.summary());
                        }
                        if b.stars > 0
                            || !b.extension.is_empty()
                            || !b.label.is_empty()
                            || !b.camera.is_empty()
                        {
                            ui.small(format!(
                                "Filter   {}+ ★   {}   {}   {}",
                                b.stars, b.extension, b.label, b.camera
                            ));
                        }
                    })
                    .response;
                if let Some(src) = response.dnd_release_payload::<Drag>() {
                    action = Some((src.0, i));
                }
            });
        }
        if let Some((from, to)) = action
            && from < self.branches.len()
        {
            let b = self.branches.remove(from);
            self.branches.insert(to, b);
            self.selected = to;
            self.invalidate();
        }
        self.branch_actions(ui, defaults);
    }

    fn branch_actions(&mut self, ui: &mut egui::Ui, defaults: &Defaults) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.branches.len() < 32, egui::Button::new("+ Output"))
                .clicked()
            {
                self.branches.push(Branch::new("Export", defaults.clone()));
                self.selected = self.branches.len() - 1;
                self.invalidate();
            }
            if ui
                .add_enabled(
                    self.branches.len() < 32,
                    egui::Button::new("+ Contact sheet PDF"),
                )
                .clicked()
            {
                self.branches.push(Branch::proof());
                self.selected = self.branches.len() - 1;
                self.invalidate();
            }
            for kind in [SiteKind::Proof, SiteKind::Gallery] {
                if ui
                    .add_enabled(
                        self.branches.len() < 32,
                        egui::Button::new(format!("+ {}", kind.title())),
                    )
                    .clicked()
                {
                    self.branches.push(Branch::site(kind));
                    self.selected = self.branches.len() - 1;
                    self.node = flow::Node::Output;
                    self.reveal = true;
                    self.invalidate();
                }
            }
            if ui
                .add_enabled(
                    self.branches.len() < 32,
                    egui::Button::new("Duplicate branch"),
                )
                .clicked()
            {
                let mut b = self.branches[self.selected].clone();
                b.title.push_str(" copy");
                if b.site.is_some() {
                    b.folder = None;
                } else if let Some(stem) = &mut b.pdf {
                    if stem.to_ascii_lowercase().ends_with(".pdf") {
                        stem.truncate(stem.len() - 4);
                    }
                    stem.push_str("-copy");
                } else {
                    b.output.suffix.push_str("-copy");
                }
                self.selected += 1;
                self.branches.insert(self.selected, b);
                self.invalidate();
            }
            if ui
                .add_enabled(self.branches.len() > 1, egui::Button::new("Remove branch"))
                .clicked()
            {
                self.branches.remove(self.selected);
                self.selected = self.selected.saturating_sub(1);
                self.invalidate();
            }
        });
    }
    fn destination(ui: &mut egui::Ui, b: &mut Branch, base: &Path) {
        ui.strong("Branch settings");
        let mut connected = !b.disconnected;
        if ui.checkbox(&mut connected, "Connected to source").changed() {
            b.disconnected = !connected;
        }
        ui.add(egui::TextEdit::singleline(&mut b.title).char_limit(64));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Destination…").clicked()
                && let Some(p) = rfd::FileDialog::new().set_directory(base).pick_folder()
            {
                b.folder = Some(p);
            }
            if b.folder.is_some() && ui.button("Use shared folder").clicked() {
                b.folder = None;
            }
        });
        ui.label(b.folder.as_deref().unwrap_or(base).display().to_string());
    }
    fn filters(ui: &mut egui::Ui, b: &mut Branch) {
        ui.strong("Include matching photos");
        ui.horizontal_wrapped(|ui| {
            ui.label("Minimum stars");
            ui.add(egui::DragValue::new(&mut b.stars).range(0..=5));
            ui.add(
                egui::TextEdit::singleline(&mut b.label)
                    .hint_text("Label, e.g. Red")
                    .desired_width(145.)
                    .char_limit(64),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut b.extension)
                    .hint_text("Types, e.g. NEF, CR3")
                    .desired_width(160.)
                    .char_limit(128),
            );
            ui.add(
                egui::TextEdit::singleline(&mut b.camera)
                    .hint_text("EXIF camera contains")
                    .desired_width(190.)
                    .char_limit(128),
            );
        });
        ui.small("All conditions apply. Empty fields match everything.");
    }
    fn pdf_settings(ui: &mut egui::Ui, b: &mut Branch, base: &Path, file: &Path) {
        if let Some(stem) = &mut b.pdf {
            ui.strong("Contact sheet PDF");
            ui.horizontal_wrapped(|ui| {
                ui.label("PDF name");
                ui.add(
                    egui::TextEdit::singleline(stem)
                        .desired_width(178.)
                        .char_limit(128),
                );
            });
            if let Err(e) = pdf_target(base, stem) {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            b.output.sheet.controls(ui, file);
            ui.small("144 ppi. No watermark or EXIF. Numbered captions keep source filenames private. Dry run shows captions and page count.");
        }
    }
    fn credits(ui: &mut egui::Ui, b: &mut Branch) {
        if b.output.keep != Keep::None {
            ui.add(
                egui::TextEdit::singleline(&mut b.output.override_credits[0])
                    .hint_text("Copyright override")
                    .char_limit(255),
            );
            if b.output.keep == Keep::Selected && b.output.fields[0] {
                ui.add(
                    egui::TextEdit::singleline(&mut b.output.override_credits[1])
                        .hint_text("Artist override")
                        .char_limit(255),
                );
            }
        }
    }
    fn inspector(&mut self, ui: &mut egui::Ui, base: &Path, file: &Path) {
        let b = &mut self.branches[self.selected];
        let before = b.clone();
        if b.site.is_some() {
            Self::site_settings(ui, b, base);
            Self::filters(ui, b);
            if before != *b {
                self.invalidate();
            }
            return;
        }
        Self::destination(ui, b, base);
        ui.separator();
        Self::filters(ui, b);
        ui.collapsing("Develop and adjustments", |ui| {
            b.edits.ui(ui, &mut b.sync_fields);
            b.adjust.ui(ui);
        });
        ui.separator();
        if b.pdf.is_some() {
            Self::pdf_settings(ui, b, base, file);
        } else {
            ui.strong("Export settings");
            b.output.ui(ui);
            Self::credits(ui, b);
        }
        if before != *b {
            self.invalidate();
        }
    }
}

impl Dialog {
    fn start_reviewed(&mut self, ctx: &egui::Context, mut plan: Plan, studio: &mut Studio) {
        if self.busy() || !plan.conflicts.is_empty() || !plan.placement.ready() {
            self.notice = "Queue or review changed. Repeat the dry run.".into();
            return;
        }
        let Some(first) = plan.batches.pop_front() else {
            return;
        };
        let parallel = SERIAL_EXPORTS.load(std::sync::atomic::Ordering::Relaxed)
            || !plan.batches.front().is_some_and(|next| independent_batches(&first, next));
        let tasks = (0..first.task_count()).collect();
        match Arc::new(first).run_with_schedule(ctx.clone(), tasks, parallel) {
            Ok(job) => {
                self.running = Some(job);
                self.workflow_parallel = true;
                self.queue.append(&mut plan.batches);
                if !plan.sites.is_empty() {
                    plan.placement = Default::default();
                    plan.rows.clear();
                    plan.rows
                        .push("File jobs queued. Review each site separately in Deliver.".into());
                    studio.plan = Some(plan);
                }
                self.notice.clear();
            }
            Err(e) => self.notice = e,
        }
    }

    pub(crate) fn flowchart_active(&self) -> bool {
        self.view.base == views::FLOW
    }

    pub(crate) fn workflow_names() -> Result<Vec<String>> {
        let library: Library = desk::get(&desk::db()?, KEY)?;
        Ok(library.into_keys().collect())
    }

    pub(crate) fn load_branch_recipe(&mut self, title: &str) -> Result<()> {
        let mut library: Library = desk::get(&desk::db()?, KEY)?;
        let branches = library
            .remove(title)
            .filter(|b| (1..=32).contains(&b.len()))
            .ok_or("Workflow no longer available")?;
        self.studio
            .get_or_insert_with(Default::default)
            .replace(title.to_owned(), branches);
        Ok(())
    }

    pub(crate) fn imported_workflow(
        &mut self,
        destination: &Path,
        receipts: Vec<(PathBuf, crate::metadata::PhotoId)>,
        preset: Option<&str>,
    ) -> Result<()> {
        let prepared = if receipts.is_empty() {
            Err("No verified photographs to review.".to_owned())
        } else if let Some(title) = preset {
            self.load_branch_recipe(title)
        } else {
            self.studio.get_or_insert_with(Default::default).replace(
                String::new(),
                vec![Branch::new("Export", self.settings.clone())],
            );
            Ok(())
        };
        if let Err(message) = prepared {
            self.visible = false;
            self.init = false;
            self.release_inputs();
            return Err(message);
        }
        views::apply(self, views::BATCH, "");
        self.imported_sources = Some(receipts.into());
        self.import_review = true;
        self.folder = destination.to_owned();
        Ok(())
    }

    pub(crate) fn leave_workflow(&mut self) {
        if let Some(s) = self.studio.as_mut() {
            s.invalidate();
            s.library.clear();
            s.legacy.clear();
            s.loaded = false;
        }
        self.visible = false;
        self.hidden_job = self.busy() || self.retry.is_some();
        if !self.hidden_job {
            self.release_inputs();
        }
    }
    pub(crate) fn workflow_empty(&mut self, ui: &mut egui::Ui) -> bool {
        match self.view.base {
            3 => {
                ui.heading("Processing queue");
                ui.label("No active jobs. Select photos in Browse, then prepare a dry run in Batch Processing.");
            }
            4 => {
                ui.heading("Export history");
                ui.small("Recent jobs in this session, newest first.");
                self.session_history(ui);
            }
            _ => return false,
        }
        true
    }

    fn session_history(&self, ui: &mut egui::Ui) {
        if self.history.is_empty() && self.issues.is_empty() {
            ui.label("Completed exports and errors appear here.");
        }
        egui::ScrollArea::vertical()
            .id_salt("workflow-history-full")
            .show(ui, |ui| {
                for issue in &self.issues {
                    ui.colored_label(ui.visuals().error_fg_color, issue);
                }
                for line in self.history.iter().rev() {
                    ui.separator();
                    ui.label(line);
                }
            });
    }
    pub(crate) fn workflow_workspace(
        &mut self,
        ui: &mut egui::Ui,
        file: &Path,
        others: &[PathBuf],
        recipe: Recipe,
        status: &mut String,
        org: &crate::organize::Organizer,
    ) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx, status);
        let view = self.view.base;
        if self.view.compact() {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.spacing_mut().button_padding.y = 2.;
        }
        if view == 3 {
            ui.heading("Processing queue");
            if self.running.is_none() {
                ui.label("No active jobs. Prepare a dry run in Batch Processing.");
            }
        } else if view == 4 {
            ui.heading("Export history");
            ui.small("Recent jobs in this session, newest first.");
        }
        if self.init {
            self.init = false;
            if self.folder.as_os_str().is_empty() {
                self.folder = file.parent().unwrap_or(Path::new(".")).to_path_buf();
            }
        }
        if self.sheet_job.is_some() {
            ui.label("Finish the PDF in Save Options before creating a workflow.");
            return;
        }
        if let Some(job) = self.running.as_ref() {
            let p = job.progress.lock().unwrap_or_else(|e| e.into_inner());
            ui.label(format!("Destination: {}", job.batch.folder.display()));
            ui.add(
                egui::ProgressBar::new((p.done + p.errors) as f32 / p.total.max(1) as f32).text(
                    format!(
                        "{} / {}    {} failed    {} queued    {}",
                        p.done + p.errors,
                        p.total,
                        p.errors,
                        self.queue.len(),
                        p.active
                    ),
                ),
            );
            drop(p);
            ui.horizontal_wrapped(|ui| {
                use std::sync::atomic::Ordering;
                let paused = job.pause.load(Ordering::Relaxed);
                if ui
                    .button(if paused {
                        "Resume"
                    } else {
                        "Pause after active files"
                    })
                    .clicked()
                {
                    job.pause.store(!paused, Ordering::Relaxed);
                    if let Some(other) = &self.secondary {
                        other.pause.store(!paused, Ordering::Relaxed);
                    }
                }
                if self.secondary.is_some() && ui.button("Stop this job").clicked() {
                    speed::stop(&job.cancel);
                }
                if ui.button("Stop all").clicked() {
                    self.queue.clear();
                    speed::stop(&job.cancel);
                    if let Some(other) = &self.secondary {
                        speed::stop(&other.cancel);
                    }
                }
            });
            if let Some(other) = &self.secondary {
                let p = other.progress.lock().unwrap_or_else(|e| e.into_inner());
                ui.label(format!("Destination: {}", other.batch.folder.display()));
                ui.add(
                    egui::ProgressBar::new((p.done + p.errors) as f32 / p.total.max(1) as f32)
                        .text(format!(
                            "{} / {}    {} failed    {}",
                            p.done + p.errors,
                            p.total,
                            p.errors,
                            p.active
                        )),
                );
                if ui.button("Stop other job").clicked() { speed::stop(&other.cancel); }
            }
            self.waiting_ui(ui);
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if let Some((batch, failed)) = &self.retry
            && ui
                .button(format!("Retry {} unfinished", failed.len()))
                .clicked()
        {
            match batch.clone().run(ctx.clone(), failed.clone()) {
                Ok(job) => {
                    self.running = Some(job);
                    if let Some(studio) = self.studio.as_mut() {
                        studio.invalidate();
                    }
                    self.retry = None;
                }
                Err(e) => self.notice = e,
            }
        }
        if !self.busy() && self.retry.is_some() {
            if let Some((batch, tasks)) = &self.retry {
                ui.collapsing("Review unfinished outputs", |ui| {
                    ui.small("Retry keeps the original numbering. Existing outputs will not be overwritten.");
                    egui::ScrollArea::vertical()
                        .id_salt("retry-targets")
                        .max_height(90.)
                        .show_rows(ui, 20., tasks.len(), |ui, range| {
                            for &index in &tasks[range] {
                                match retry_row(batch, index) {
                                    Ok(line) => {
                                        ui.add(egui::Label::new(&line).truncate()).on_hover_text(line.as_str());
                                    }
                                    Err(e) => {
                                        ui.colored_label(ui.visuals().error_fg_color, e);
                                    }
                                }
                            }
                        });
                });
            }
            ui.horizontal_wrapped(|ui| {
                if !self.failures.is_empty()
                    && ui.button("Next failed job").clicked()
                    && let Some(previous) = self.retry.take()
                {
                    self.failures.push(previous);
                    self.retry = Some(self.failures.remove(0));
                }
                if ui
                    .button("Dismiss retry list")
                    .on_hover_text("Keeps your exported files and clears pending retries")
                    .clicked()
                {
                    self.retry = None;
                    self.failures.clear();
                }
            });
        }
        if !self.notice.is_empty() {
            ui.add(egui::Label::new(&self.notice).truncate())
                .on_hover_text(&self.notice);
        }
        if view == 4 {
            self.session_history(ui);
            return;
        }
        if !self.history.is_empty() || !self.issues.is_empty() {
            egui::CollapsingHeader::new("Queue history")
                .id_salt(("results", view, self.view.history()))
                .default_open(self.view.history())
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("prior")
                        .max_height(if view == 3 {
                            ui.available_height()
                        } else {
                            90.
                        })
                        .show(ui, |ui| {
                            for line in self.issues.iter().chain(self.history.iter().rev()) {
                                ui.label(line);
                            }
                        });
                });
        }
        if view == 3 {
            return;
        }
        let mut s = self.studio.take().unwrap_or_default();
        if org.tag_revision != s.tag_revision {
            s.tag_revision = org.tag_revision;
            if s.branches
                .iter()
                .any(|b| !b.disconnected && (b.stars > 0 || !b.label.is_empty()))
            {
                s.invalidate();
            }
        }
        if s.branches.is_empty() || !s.loaded {
            match desk::db().and_then(|db| desk::get(&db, KEY)) {
                Ok(l) => s.library = l,
                Err(e) => self.notice = e,
            }
            s.library.retain(|_, b| (1..=32).contains(&b.len()));
            match Dialog::saved_outputs() {
                Ok(l) => s.legacy = l,
                Err(e) => self.notice = e,
            }
            if s.branches.is_empty() {
                s.replace(
                    String::new(),
                    vec![Branch::new("Export", self.settings.clone())],
                );
            }
            s.loaded = true;
        }
        if let Some(title) = self.view.pending().map(str::to_owned) {
            let fresh = s.title.is_empty()
                && s.branches == [Branch::new("Export", self.settings.clone())]
                && s.plan.is_none()
                && s.pending.is_none();
            if s.title == title && s.library.get(&title) == Some(&s.branches) {
                self.view.take_recipe();
            } else if fresh
                || ui
                    .button(format!(
                        "Replace current draft with linked recipe '{title}'"
                    ))
                    .clicked()
            {
                if let Some(branches) = s.library.get(&title).cloned() {
                    s.replace(title, branches);
                }
                self.view.take_recipe();
            }
        }
        if self.view.library() {
            s.library_ui(ui, &self.settings, &mut self.notice);
        } else {
            ui.collapsing(
                format!(
                    "Recipe  ·  {}",
                    if s.title.is_empty() {
                        "Untitled"
                    } else {
                        s.title.as_str()
                    }
                ),
                |ui| s.library_ui(ui, &self.settings, &mut self.notice),
            );
        }
        if self.imported_sources.is_some() {
            ui.weak("Newly copied photos only. Open their folder in Browse before using rating or label filters.");
        }
        if self.client_favourites {
            ui.strong(format!(
                "Client favourites only · {} photos",
                1 + others.len()
            ));
        }
        if !self.project_versions.is_empty() {
            let active_version = self
                .project_versions
                .get(&0)
                .map(String::as_str)
                .unwrap_or("Working edit");
            let count = self.project_versions.len();
            let noun = if count == 1 {
                "virtual copy"
            } else {
                "virtual copies"
            };
            ui.add(egui::Label::new(format!("{count} {noun} · Active edit · {active_version}")).truncate())
                .on_hover_text("Saved edits include project versions. The active edit is fixed on entering Workflow. Other copies are captured during the dry run and kept for retries.");
        }
        if self.resumed_sources {
            ui.weak("Resumed the previous export selection. Finish the queue and return to Browse before starting a new selection.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} selected   •   {}",
                others.len() + 1,
                name(file)
            ));
            if ui.button("Shared destination…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_directory(&self.folder)
                    .pick_folder()
            {
                self.folder = p;
                s.invalidate();
            }
            ui.add(egui::Label::new(self.folder.display().to_string()).truncate())
                .on_hover_text(self.folder.display().to_string());
        });
        ui.separator();
        if let Some(pending) = s.pending.as_ref() {
            match pending.rx.try_recv() {
                Ok(Ok(plan)) => {
                    if pending.launching {
                        self.start_reviewed(&ctx, plan, &mut s);
                    } else {
                        s.plan = Some(plan);
                    }
                    s.pending = None;
                }
                Ok(Err(e)) => {
                    self.notice = e;
                    s.invalidate();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Preview worker stopped".into();
                    s.invalidate();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
            }
        }
        // Consume once even when the recipe is unavailable for these inputs.
        // Never start later as a side effect of editing a branch.
        let review_import = std::mem::take(&mut self.import_review);
        ui.horizontal_wrapped(|ui| {
            if self.busy() {
                ui.weak("Dry run available when the current queue finishes.");
            } else if let Some(pending) = &s.pending {
                ui.spinner();
                let action = if pending.launching { "Cancel source checks" } else { "Cancel preview" };
                if ui.button(action).clicked() {
                    s.invalidate();
                }
            } else if (!org.ready || self.imported_sources.is_some() || self.project_unrated)
                && s.branches
                    .iter()
                    .any(|b| !b.disconnected && (b.stars > 0 || !b.label.is_empty()))
            {
                ui.weak(if self.imported_sources.is_some() {
                    "Open the imported folder in Browse or remove rating and label conditions in Recipe Builder."
                } else if self.project_unrated {
                    "This project includes photos outside the current Browse list. Open all inputs in Browse or remove rating and label conditions."
                } else {
                    "Ratings and labels are unavailable. Wait for Browse to finish loading them."
                });
            } else if ui.button("Dry run workflow").clicked() || review_import {
                s.invalidate();
                self.notice.clear();
                let inputs = std::iter::once(file)
                    .chain(others.iter().map(PathBuf::as_path))
                    .enumerate()
                    .map(|(index, p)| {
                        let mark = org.mark(p);
                        Input {
                            version: self.project_versions.get(&index).cloned(),
                            path: p.to_owned(),
                            stars: mark.map_or(0, |m| m.stars),
                            label: mark.map_or_else(String::new, |m| m.label.clone()),
                        }
                    })
                    .collect();
                let hashes = self.project_copy_checks.clone();
                let receipts = self.imported_sources.clone();
                let branches = s.branches.clone();
                let folder = self.folder.clone();
                let active = file.to_path_buf();
                let stop = speed::Cancel::default();
                let worker = stop.clone();
                let wake = ctx.clone();
                let (tx, rx) = mpsc::channel();
                match std::thread::Builder::new()
                    .name("workflow-review".into())
                    .spawn(move || {
                        speed::background_io();
                        let _ = tx.send(inspect_project(inputs, branches, folder, active, recipe, &worker, &hashes, receipts.as_ref()));
                        wake.request_repaint();
                    }) {
                    Ok(_) => s.pending = Some(Pending { stop, rx, launching:false }),
                    Err(e) => self.notice = err(e),
                }
            }
            if let Some(plan) = &mut s.plan {
                let n = plan.batches.iter().map(Batch::task_count).sum::<usize>();
                ui.label(format!("{n} files   •   {} sites   •   {} conflicts", plan.sites.len(),plan.conflicts.len())).on_hover_text("New files only. Originals and XMP sidecars stay unchanged.");
                if !plan.conflicts.is_empty() {
                    ui.checkbox(&mut plan.only_conflicts, "Conflicts only").on_hover_text("Filters the report only. Resolve every conflict and repeat the dry run before starting.");
                }
                if n > 0 && ui
                    .add_enabled(
                        !self.busy() && plan.conflicts.is_empty() && plan.placement.ready(),
                        egui::Button::new(if plan.sites.is_empty() {"Run workflow"} else {"Run file outputs"}),
                    )
                    .clicked()
                {
                    let plan = s.plan.take().unwrap();
                    {
                        // Check the entire reviewed set before writing even the first output.
                        // Slow removable media must never block the UI during this scan.
                        let stop = speed::Cancel::default();
                        let token = stop.clone();
                        let wake = ctx.clone();
                        let (tx,rx) = mpsc::channel();
                        match std::thread::Builder::new().name("workflow-placement-check".into()).spawn(move || {
                            speed::background_io();
                            let checked = placement::verify(&plan.batches, &token);
                            let _ = tx.send(checked.map(|_| plan));
                            wake.request_repaint();
                        }) {
                            Ok(_) => s.pending = Some(Pending { stop,rx,launching:true }),
                            Err(e) => self.notice = err(e),
                        }
                    }
                }
            }
        });
        s.site_actions(ui, self.busy(), &mut self.notice);
        if let Some(plan) = &mut s.plan
            && plan.conflicts.is_empty()
        {
            plan.placement.ui(ui, &plan.batches);
        }
        if let Some(plan) = &s.plan {
            let count = if plan.only_conflicts {
                plan.conflicts.len()
            } else {
                plan.rows.len()
            };
            let mut jump = None;
            egui::ScrollArea::vertical()
                .id_salt(("destinations", plan.only_conflicts))
                .max_height((ui.available_height() * self.view.preview_height()).max(24.))
                .show_rows(ui, 20., count, |ui, range| {
                    for index in range {
                        let (line, issue) = plan.review_row(index);
                        if let Some(issue) = issue {
                            ui.horizontal(|ui| {
                                if view != 2 && ui.small_button(format!("Inspect #{}", issue.branch + 1))
                                    .on_hover_text("Select the affected branch. Flowchart also selects the relevant step.")
                                    .clicked() {
                                    jump = Some(issue);
                                }
                                ui.add(egui::Label::new(egui::RichText::new(line).color(ui.visuals().error_fg_color)).truncate()).on_hover_text(line);
                            });
                        } else {
                            ui.add(egui::Label::new(line).truncate()).on_hover_text(line);
                        }
                    }
                });
            if let Some(issue) = jump {
                s.selected = issue.branch;
                s.node = issue.node;
                s.reveal = true;
            }
        }
        let order = self.view.inspector_first();
        if view == views::FLOW {
            s.flowchart(ui, &self.folder, file, others, &self.settings, &self.view);
        } else if view == 2 {
            egui::ScrollArea::vertical()
                .id_salt("batch-overview")
                .show(ui, |ui| {
                    ui.strong("Batch outputs");
                    for b in &s.branches {
                        ui.separator();
                        if b.disconnected {
                            ui.weak(format!("{} · Disconnected · skipped", b.title));
                            continue;
                        }
                        ui.small(format!("{}   ·   {}", b.edits.title(), b.adjust.summary()));
                        ui.label(format!(
                            "{}   ·   {}",
                            b.title,
                            if let Some(kind) = b.site {
                                format!("{} · Review in Deliver", kind.title())
                            } else if let Some(stem) = &b.pdf {
                                format!("Contact sheet PDF   {stem}")
                            } else {
                                b.output.summary()
                            }
                        ));
                        ui.small(
                            b.folder
                                .as_deref()
                                .unwrap_or(&self.folder)
                                .display()
                                .to_string(),
                        );
                        if b.stars > 0
                            || !b.label.is_empty()
                            || !b.camera.is_empty()
                            || !b.extension.is_empty()
                        {
                            ui.small(format!(
                                "Filters   {}+ stars   {}   {}   {}",
                                b.stars, b.label, b.camera, b.extension
                            ));
                        }
                    }
                    ui.weak("Use Recipe Builder to edit these branches.");
                });
        } else if ui.available_width() >= 780. {
            let width = ui.available_width() - ui.spacing().item_spacing.x;
            let inspector = (width * self.view.inspector_width()).clamp(355., width - 300.);
            ui.horizontal_top(|ui| {
                for show_inspector in [order, !order] {
                    ui.vertical(|ui| {
                        ui.set_width(if show_inspector {
                            inspector
                        } else {
                            width - inspector
                        });
                        if show_inspector {
                            egui::ScrollArea::vertical()
                                .id_salt("inspector")
                                .show(ui, |ui| s.inspector(ui, &self.folder, file));
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("outputs")
                                .show(ui, |ui| s.cards(ui, &self.settings));
                        }
                    });
                }
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("studio")
                .show(ui, |ui| {
                    if order {
                        s.inspector(ui, &self.folder, file);
                        ui.separator();
                        s.cards(ui, &self.settings);
                    } else {
                        s.cards(ui, &self.settings);
                        ui.separator();
                        s.inspector(ui, &self.folder, file);
                    }
                });
        }
        self.studio = Some(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_photos_are_reviewed_without_writes_and_checked_again_on_retry() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-import-review-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let paths = [dir.join("a.png"), dir.join("b.png")];
        for path in &paths {
            image::RgbImage::new(32, 24).save(path).unwrap();
        }
        let receipts: Vec<_> = paths
            .iter()
            .map(|p| (p.clone(), crate::metadata::safe_id(p).unwrap()))
            .collect();
        let mut dialog = Dialog::default();
        views::apply(&mut dialog, 4, "");
        dialog.visible = true;
        dialog.imported_workflow(&dir, receipts, None).unwrap();
        assert_eq!(dialog.view.base, 2);
        assert!(dialog.import_review && !dialog.busy());
        // Drive the real UI and asynchronous preview, including a frame after
        // invalidation. An automatic request must not repeat or start a job.
        dialog.studio.as_mut().unwrap().loaded = true;
        let ctx = egui::Context::default();
        let org = crate::organize::Organizer::isolated(ctx.clone());
        let draw = |dialog: &mut Dialog| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960., 520.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    dialog.workflow_workspace(
                        ui,
                        &paths[0],
                        &paths[1..],
                        Recipe::default(),
                        &mut String::new(),
                        &org,
                    );
                });
            });
            assert!(!dialog.busy() && !dialog.import_review && dialog.queue.is_empty());
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            draw(&mut dialog);
            let studio = dialog.studio.as_ref().unwrap();
            if let Some(plan) = &studio.plan {
                assert_eq!(plan.batches.len(), 1);
                assert_eq!(plan.batches[0].task_count(), 2);
                break;
            }
            assert!(
                studio.pending.is_some() && std::time::Instant::now() < deadline,
                "{}",
                dialog.notice
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        dialog.studio.as_mut().unwrap().invalidate();
        draw(&mut dialog);
        let studio = dialog.studio.as_ref().unwrap();
        assert!(studio.pending.is_none() && studio.plan.is_none());
        let token = speed::Cancel::default();
        let inspect_import = |indices: [usize; 2]| {
            let inputs = indices.map(|i| Input {
                path: paths[i].clone(),
                stars: 0,
                label: String::new(),
                version: None,
            });
            inspect_project(
                Vec::from(inputs),
                vec![Branch::proof(), Branch::new("Export", Defaults::default())],
                dir.clone(),
                paths[0].clone(),
                Recipe::default(),
                &token,
                &BTreeMap::new(),
                dialog.imported_sources.as_ref(),
            )
        };
        assert!(inspect_import([0, 0]).is_err());
        let plan = inspect_import([0, 1]).unwrap();
        assert!(plan.conflicts.is_empty() && !plan.placement.required());
        assert_eq!(plan.batches.len(), 2);
        placement::verify(&plan.batches, &token).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::rename(&paths[1], dir.join("old.png")).unwrap();
        image::RgbImage::new(32, 24).save(&paths[1]).unwrap();
        assert!(inspect_import([0, 1]).is_err());
        assert!(placement::verify(&plan.batches, &token).is_err());
        for (batch, index) in plan.batches.iter().zip([0, 1]) {
            let error = batch
                .render_one(index, &token, &Ok(Recipe::default()), |_| Ok(()))
                .unwrap_err();
            assert!(error.contains("changed since import"), "{error}");
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        dialog.leave_workflow();
        assert!(dialog.imported_sources.is_none() && !dialog.import_review);
        dialog.visible = true;
        dialog.init = true;
        assert!(dialog.imported_workflow(&dir, vec![], None).is_err());
        assert!(!dialog.retained() && !dialog.init);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn workflow_proof_checks_names_and_legacy_recipes() {
        let legacy: Branch = serde_json::from_str("{}").unwrap();
        assert!(legacy.pdf.is_none());
        let dir = Path::new("destination");
        for bad in ["", "../proof", "NUL.pdf", "/tmp/test", "bad:stream", ".pdf"] {
            assert!(pdf_target(dir, bad).is_err());
        }
        assert_eq!(pdf_target(dir, "Proof.pdf").unwrap(), dir.join("Proof.pdf"));
    }

    #[test]
    fn workflow_proof_is_one_atomic_retryable_job() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-proof-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("photo.png");
        image::RgbImage::from_pixel(100, 50, image::Rgb([120, 30, 90]))
            .save(&src)
            .unwrap();
        let original = fs::read(&src).unwrap();
        let input = || Input {
            version: None,
            path: src.clone(),
            stars: 4,
            label: String::new(),
        };
        let review = |branches: Vec<Branch>| {
            inspect(
                vec![input()],
                branches,
                dir.clone(),
                src.clone(),
                Recipe::default(),
                &Default::default(),
            )
            .unwrap()
        };
        assert_eq!(
            review(vec![Branch::proof(), Branch::proof()])
                .conflicts
                .len(),
            1
        );
        let mut plan = review(vec![Branch::proof()]);
        assert_eq!(plan.conflicts.len(), 0);
        let batch = plan.batches.pop_front().unwrap();
        let pdf = dir.join("Proof.pdf");
        assert_eq!(batch.task_count(), 1);
        assert!(retry_row(&batch, 0).unwrap().ends_with("Proof.pdf"));
        assert!(retry_row(&batch, 1).is_err());
        let token = speed::Cancel::default();
        assert!(
            batch
                .render_one(0, &token, &batch.recipe_for(0), |_| {
                    speed::stop(&token);
                    Ok(())
                })
                .is_err()
        );
        assert!(!pdf.exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let job = batch.start(egui::Context::default()).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !job.thread.is_finished() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(job.progress.lock().unwrap().done, 1);
        let proof = fs::read(&pdf).unwrap();
        assert!(proof.starts_with(b"%PDF-1.4") && proof.ends_with(b"%%EOF\n"));
        assert_eq!(review(vec![Branch::proof()]).conflicts.len(), 1);
        assert!(job.batch.one(0, &Default::default()).is_err());
        assert_eq!(fs::read(&pdf).unwrap(), proof);
        assert_eq!(fs::read(&src).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn two_branches_render_separately_and_preserve_original() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-workflow-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let web = dir.join("web");
        fs::create_dir(&web).unwrap();
        let file = dir.join("proof.png");
        image::RgbImage::from_pixel(100, 50, image::Rgb([120, 30, 90]))
            .save(&file)
            .unwrap();
        let bytes = fs::read(&file).unwrap();
        let small = Branch {
            folder: Some(web.clone()),
            output: Defaults {
                resize: true,
                edge: 64,
                ..Default::default()
            },
            ..Default::default()
        };
        let inspect_both = || {
            inspect(
                vec![Input {
                    version: None,
                    path: file.clone(),
                    stars: 0,
                    label: String::new(),
                }],
                vec![small.clone(), Branch::default()],
                dir.clone(),
                file.clone(),
                Recipe::default(),
                &Default::default(),
            )
            .unwrap()
        };
        let plan = inspect_both();
        assert_eq!((plan.conflicts.len(), plan.batches.len()), (0, 2));
        for batch in plan.batches {
            batch.one(0, &Default::default()).unwrap();
        }
        assert_eq!(
            image::image_dimensions(web.join("proof-edited.jpg")).unwrap(),
            (64, 32)
        );
        assert_eq!(
            image::image_dimensions(dir.join("proof-edited.jpg")).unwrap(),
            (100, 50)
        );
        assert_eq!(inspect_both().conflicts.len(), 2);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn filters_are_conjunctive() {
        let b = Branch {
            extension: "NEF, .dng".into(),
            stars: 4,
            label: "RED".into(),
            camera: "D40".into(),
            ..Default::default()
        };
        assert!(b.matches_marks_and_type(Path::new("a.NEF"), 5, "Red"));
        assert!(!b.matches_marks_and_type(Path::new("a.NEF"), 3, "Red"));
        assert!(!b.matches_marks_and_type(Path::new("a.NEF"), 5, "Blue"));
        assert!(!b.matches_marks_and_type(Path::new("a.jpg"), 5, "Red"));
        // Unavailable inputs rejected by cheap conditions must never be opened.
        let missing = std::env::temp_dir().join("fastbridge-missing-camera-filter-test.NEF");
        let plan = inspect(
            vec![Input {
                version: None,
                path: missing.clone(),
                stars: 2,
                label: "Red".into(),
            }],
            vec![b],
            std::env::temp_dir(),
            missing,
            Recipe::default(),
            &Default::default(),
        )
        .unwrap();
        assert!(plan.batches.is_empty());
    }
    #[test]
    fn dry_run_prevents_duplicate_outputs_and_wrong_edits() {
        let dir = std::env::temp_dir();
        let active = PathBuf::from("Cargo.toml");
        let inputs = vec![
            Input {
                version: None,
                path: active.clone(),
                stars: 1,
                label: String::new(),
            },
            Input {
                version: None,
                path: PathBuf::from("Cargo.lock"),
                stars: 4,
                label: String::new(),
            },
        ];
        let b = Branch {
            stars: 4,
            output: Defaults {
                suffix: format!("-workflow-{}", std::process::id()),
                ..Default::default()
            },
            ..Default::default()
        };
        let plan = inspect(
            inputs,
            vec![b.clone(), b],
            dir,
            active,
            Recipe::default(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(plan.conflicts.len(), 1);
        assert!(plan.only_conflicts);
        let (line, issue) = plan.review_row(0);
        let issue = issue.unwrap();
        assert_eq!((issue.branch, issue.node), (1, flow::Node::Name));
        assert!(line.contains("Duplicate output"));
        let mut plan = plan;
        plan.only_conflicts = false;
        assert!(plan.review_row(0).1.is_none());
        assert_eq!(plan.review_row(issue.row).1.unwrap().branch, 1);
        assert_eq!(plan.batches.len(), 2);
        for job in plan.batches {
            assert_eq!(job.files.len(), 1);
            assert!(job.recipe.is_none());
        }
    }
    #[test]
    fn missing_sources_and_pdf_collisions_are_actionable() {
        let missing =
            std::env::temp_dir().join(format!("missing-source-{}.NEF", std::process::id()));
        let mut branch = Branch::proof();
        branch.pdf = Some(format!("missing-proof-{}", std::process::id()));
        let plan = inspect(
            vec![Input {
                version: None,
                path: missing.clone(),
                stars: 0,
                label: String::new(),
            }],
            vec![branch.clone(), branch],
            std::env::temp_dir(),
            missing,
            Recipe::default(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(plan.conflicts.len(), 3);
        assert_eq!(plan.review_row(0).1.unwrap().node, flow::Node::Source);
        assert_eq!(plan.review_row(1).1.unwrap().branch, 1);
        assert_eq!(plan.review_row(2).1.unwrap().node, flow::Node::Sheet);
        assert!(plan.review_row(2).0.contains("Duplicate output"));
    }
    #[test]
    fn portable_workflow_never_imports_destination() {
        let mut list = vec![Branch {
            folder: Some("private".into()),
            ..Default::default()
        }];
        portable(&mut list).unwrap();
        assert!(list[0].folder.is_none());
        list[0].output.suffix = "../unsafe".into();
        assert!(portable(&mut list).is_err());
        assert!(portable(&mut []).is_err());
    }
}

#[test]
fn workflow_dry_run_requires_confirmed_project_copy_before_snapshot() {
    let active = PathBuf::from("Cargo.toml");
    let target = PathBuf::from("Cargo.lock");
    let recipe = Recipe {
        exposure: 1.,
        ..Default::default()
    };
    let confirmed = crate::deliver::copy_hash(&recipe).unwrap();
    let review = |digest: Option<u64>| {
        let hashes = digest
            .map(|digest| (1usize, crate::deliver::CopyCheck { digest, id: None }))
            .into_iter()
            .collect();
        let inputs = [&active, &target]
            .into_iter()
            .map(|path| Input {
                path: path.clone(),
                version: Some("Print".into()),
                stars: 0,
                label: String::new(),
            })
            .collect();
        let mut branch = Branch::proof();
        branch.pdf = Some(format!("copy-review-{}", std::process::id()));
        inspect_with(
            inputs,
            vec![branch],
            std::env::temp_dir(),
            active.clone(),
            Recipe::default(),
            &Default::default(),
            project_resolver(&hashes, |p| {
                assert_eq!(p, target.as_path());
                Ok(BTreeMap::from([("Print".into(), recipe.clone())]))
            }),
        )
    };
    assert!(review(None).is_err());
    assert!(review(Some(confirmed ^ 1)).is_err());
    let plan = review(Some(confirmed)).unwrap();
    assert_eq!(plan.batches[0].recipe_for(1).unwrap(), recipe);
}
