//! Named versions are durable snapshots, separate from the undo budget.
//! Save immediately and never replace the photo's working edit during export.
use super::*;
use crate::colour::proof::Paper;
use std::collections::BTreeMap;
use std::io::Read;
mod merge;
mod windows;
const MAX: usize = 32;
const MAX_FILE: usize = 8 << 20;

/// Read committed snapshots without opening a full-resolution editor.
pub(crate) fn delivery_versions(path: &Path) -> Result<BTreeMap<String, Recipe>> {
    Ok(Book::snapshot(&desk::db()?, &Book::key(path, stamp(path)?), false)?.items)
}

/// Read names, identities and edits in one transaction on opening Project → Copy.
/// Selecting a row must bind exactly the copy the photographer saw.
pub(crate) fn delivery_choices(path: &Path) -> Result<Vec<(String, Recipe, String)>> {
    let mut book = Book::snapshot(&desk::db()?, &Book::key(path, stamp(path)?), true)?;
    book.items
        .into_iter()
        .map(|(name, recipe)| {
            let id = book.ids.remove(&name).ok_or("Missing copy identity")?;
            Ok((name, recipe, id))
        })
        .collect()
}

/// Never fall back to a reused name. Delivery separately verifies the recipe.
pub(crate) fn delivery_by_id(path: &Path, id: &str) -> Result<(String, Recipe)> {
    Book::snapshot(&desk::db()?, &Book::key(path, stamp(path)?), false)?.resolve(id)
}

// A reviewed import binds the entire existing book, including copy identities.
#[derive(Clone, PartialEq)]
pub(super) struct ImportCopies(Book);
impl ImportCopies {
    pub(super) fn contains(&self, recipe: &Recipe) -> bool { self.0.items.values().any(|r| r == recipe) }
    pub(super) fn next_name(&self) -> Option<String> {
        if self.0.items.len() >= MAX { return None; }
        (1..=MAX + 1).map(|i| format!("Adobe import {i}"))
            .find(|name| !self.0.items.contains_key(name))
    }
}
pub(super) fn import_snapshot(db: &rusqlite::Connection, path: &Path, s: Stamp) -> Result<ImportCopies> {
    Ok(ImportCopies(Book::load(db, &Book::key(path, s))?))
}
pub(super) fn import_copy(db: &rusqlite::Connection, path: &Path, s: Stamp, prior: &ImportCopies, recipe: Recipe) -> Result<String> {
    let key = Book::key(path, s);
    let mut book = Book::load(db, &key)?;
    if book != prior.0 { return Err("Named copies changed. Scan again.".into()); }
    if book.items.len() >= MAX { return Err("Maximum 32 versions".into()); }
    let name = prior.next_name().ok_or("No free copy name")?;
    recipe.check_ranges()?;
    book.items.insert(name.clone(), recipe);
    book.assign_ids(db)?;
    desk::put(db, &key, &book.items)?;
    desk::put(db, &format!("proof19/{key}"), &book.papers)?;
    desk::put(db, &format!("copy20/{key}"), &book.ids)?;
    Ok(name)
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Book {
    items: BTreeMap<String, Recipe>,
    papers: BTreeMap<String, Paper>,
    // Portable bundles cannot grant an imported copy a local identity.
    #[serde(skip)]
    ids: BTreeMap<String, String>,
}

// Session-independent mismatch guard. Bounded reads avoid hashing an entire RAW.
fn source_tag(path: &Path, size: u64) -> Result<u64> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(err)?;
    let mut buf = [0u8; 4096];
    let span = size.saturating_sub(buf.len() as u64);
    let len = size.min(buf.len() as u64) as usize;
    let mut tag = size;
    for offset in [0, span / 2, span] {
        f.seek(SeekFrom::Start(offset)).map_err(err)?;
        f.read_exact(&mut buf[..len]).map_err(err)?;
        tag = buf[..len]
            .iter()
            .fold(tag, |a, b| (a ^ *b as u64).wrapping_mul(0x100000001b3));
    }
    Ok(tag)
}

fn valid_name(s: &str) -> bool {
    !s.trim().is_empty()
        && s.trim() == s
        && s.chars().count() <= 64
        && !s.chars().any(char::is_control)
}
impl Book {
    fn key(path: &Path, s: Stamp) -> String {
        format!("snapshot08/{:?}/{s:?}", catalog::key(path))
    }
    fn load(c: &rusqlite::Connection, key: &str) -> Result<Self> {
        let b = Self {
            items: desk::get(c, key)?,
            papers: desk::get(c, &format!("proof19/{key}"))?,
            ids: desk::get(c, &format!("copy20/{key}"))?,
        };
        b.validate()?;
        Ok(b)
    }
    fn snapshot(c: &rusqlite::Connection, key: &str, migrate: bool) -> Result<Self> {
        // The three rows must reflect one commit even with a detached editor.
        let tx = c.unchecked_transaction().map_err(err)?;
        let mut book = Self::load(&tx, key)?;
        if migrate && book.items.len() != book.ids.len() {
            book.assign_ids(&tx)?;
            desk::put(&tx, &format!("copy20/{key}"), &book.ids)?;
        }
        tx.commit().map_err(err)?;
        Ok(book)
    }
    fn assign_ids(&mut self, c: &rusqlite::Connection) -> Result<()> {
        for name in self.items.keys() {
            if !self.ids.contains_key(name) {
                let id = c
                    .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
                    .map_err(err)?;
                self.ids.insert(name.clone(), id);
            }
        }
        self.validate()
    }
    fn resolve(mut self, id: &str) -> Result<(String, Recipe)> {
        let name = self
            .ids
            .into_iter()
            .find(|(_, value)| value == id)
            .map(|(name, _)| name)
            .ok_or("Copy unavailable. Choose it again in Project → Copy.")?;
        let recipe = self.items.remove(&name).ok_or("Missing copy recipe")?;
        Ok((name, recipe))
    }
    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        if self.ids.iter().any(|(name, id)| {
            !self.items.contains_key(name)
                || id.len() != 32
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || !seen.insert(id)
        }) {
            return Err("Invalid named copy identities".into());
        }
        if self.items.len() > MAX || self.papers.keys().any(|k| !self.items.contains_key(k)) {
            return Err("Invalid version list".into());
        }
        for (name, r) in &self.items {
            if !valid_name(name) {
                return Err("Invalid version name".into());
            }
            r.check_ranges()?;
        }
        Ok(())
    }
    fn commit(
        &mut self,
        prior: &Book,
        path: &Path,
        s: Stamp,
        id: crate::metadata::PhotoId,
    ) -> Result<()> {
        self.validate()?;
        if file_id(path)? != id || stamp(path)? != s {
            return Err("Photo changed. Reopen before editing versions.".into());
        }
        let key = Self::key(path, s);
        let mut db = desk::db()?;
        self.commit_changes(&mut db, &key, prior)
    }
    // Retain a named backup in the same transaction. No silent eviction even
    // when the user has filled every slot. A print version keeps its profile.
    fn replace_with_backup(&mut self, name: &str, recipe: Recipe) -> Result<String> {
        recipe.check_ranges()?;
        let original = self.items.get(name).ok_or("Unknown paste target")?;
        if original == &recipe {
            return Err("Already matches".into());
        }
        let stem: String = name.chars().take(42).collect();
        let backup = (1..=MAX + 1)
            .map(|i| format!("{stem} · Before paste {i}"))
            .find(|key| !self.items.contains_key(key))
            .ok_or("No free backup name")?;
        self.transfer(name, &backup, false)?;
        self.items.insert(name.into(), recipe);
        Ok(backup)
    }
    fn transfer(&mut self, old: &str, new: &str, rename: bool) -> Result<()> {
        if !valid_name(new) || self.items.contains_key(new) {
            return Err("Enter an unused name first".into());
        }
        let r = self.items.get(old).ok_or("Unknown version")?.clone();
        if !rename && self.items.len() >= MAX {
            return Err("Maximum 32 versions".into());
        }
        self.items.insert(new.into(), r);
        if let Some(p) = self.papers.get(old).cloned() {
            self.papers.insert(new.into(), p);
        }
        if rename {
            if let Some(id) = self.ids.remove(old) {
                self.ids.insert(new.into(), id);
            }
            self.items.remove(old);
            self.papers.remove(old);
        }
        Ok(())
    }
    fn write(&self, file: &Path, size: u64) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec(&(1u8, size, self)).map_err(err)?;
        if bytes.len() > MAX_FILE {
            return Err("Version bundle exceeds 8 MiB".into());
        }
        let mut out = std::fs::File::create_new(file).map_err(err)?;
        out.write_all(&bytes)
            .and_then(|_| out.sync_all())
            .map_err(err)
    }
    fn read(file: &Path, size: u64) -> Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .map_err(err)?
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if bytes.len() > MAX_FILE {
            return Err("Version bundle exceeds 8 MiB".into());
        }
        // Bound collection cardinality before expanding sparse recipes.
        let (schema, n, raw): (u8, u64, serde_json::Value) =
            serde_json::from_slice(&bytes).map_err(err)?;
        if schema != 1 || n != size {
            return Err("Different source image or unsupported bundle".into());
        }
        for key in ["items", "papers"] {
            if !raw[key].as_object().is_some_and(|m| m.len() <= MAX) {
                return Err("Invalid version bundle".into());
            }
        }
        let b: Book = serde_json::from_value(raw).map_err(err)?;
        b.validate()?;
        Ok(b)
    }
    fn include(&mut self, b: Book) -> Result<()> {
        if self.items.len() + b.items.len() > MAX
            || b.items.keys().any(|k| self.items.contains_key(k))
        {
            return Err("Name conflict or too many versions. Nothing imported.".into());
        }
        self.items.extend(b.items);
        self.papers.extend(b.papers);
        Ok(())
    }
}

pub(crate) struct Reference {
    name: String,
    image: colour::Preview,
    path: PathBuf,
    edit: Recipe,
    zoom: f32,
}
pub(crate) struct Branch {
    pub(super) session: Arc<()>,
    name: String,
    master: Recipe,
    proof: colour::proof::Proof,
    undo: Vec<Recipe>,
    redo: Vec<Recipe>,
}
#[derive(Default)]
pub(crate) struct Named {
    pub(crate) separate: bool,
    pub(crate) saved_for_quick: Option<Box<(String, Recipe)>>,
    pub(crate) window_request: Option<String>,
    peer: Option<String>,
    refresh_after_branch: bool,
    recovery: Option<(String, String)>,
    save_as: Option<String>,
    book: Option<Book>,
    paste: Option<Box<(String, Recipe, batch::Plan)>>,
    naming: Option<(String, bool)>,
    error: Option<String>,
    name: String,
    pub(crate) branch: Option<Branch>,
    pub(crate) baseline: Option<Arc<Recipe>>,
    pub(crate) label: String,
    pub(crate) reference: Option<Reference>,
    pub(crate) export: Option<Recipe>,
    pub(crate) target: Option<f32>,
}
impl Named {
    pub(crate) fn editing_name(&self) -> Option<&str> {
        self.branch.as_ref().map(|branch| branch.name.as_str())
    }

    pub(super) fn new() -> Self {
        Self {
            label: "Original".into(),
            ..Default::default()
        }
    }
    pub(crate) fn set_before(&mut self, title: String, recipe: Recipe) {
        self.label = title;
        self.baseline = Some(Arc::new(recipe));
    }
}
enum Action {
    Save(bool),
    Rename(String, bool),
    StartPaste(String),
    Paste(String, Box<Recipe>),
    Remove(String),
    Export(String),
    Edit(String),
    Write,
    Import,
}
impl Editor {
    pub(crate) fn show_reference(&mut self, ctx: &egui::Context) {
        if let Some(branch) = &self.named.branch {
            egui::TopBottomPanel::top("editing_variant").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Editing version “{}”", branch.name));
                    if !self.named.separate && ui.ctx().viewport_id() == egui::ViewportId::ROOT {
                        let current = &branch.name;
                        if let Some(book) = &self.named.book
                            && book.items.len() > 1
                        {
                            ui.menu_button("Compare in New Window", |ui| {
                                for name in book.items.keys().filter(|n| *n != current) {
                                    if ui.button(name).clicked() {
                                        self.named.window_request = Some(name.clone());
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                    }
                    if ui
                        .add_enabled(
                            !self.output.visible() && !self.exporting && self.texture.is_some(),
                            egui::Button::new("Save version"),
                        )
                        .clicked()
                    {
                        self.roll.done = true;
                    }
                    if ui
                        .add_enabled(
                            !self.output.visible() && !self.exporting,
                            egui::Button::new("Cancel"),
                        )
                        .clicked()
                    {
                        self.roll.close = true;
                    }
                    if ui.button("Export…").clicked() {
                        self.roll.export = true;
                    }
                    if self.named.recovery.is_none() {
                        ui.label(&self.status);
                    }
                });
                if let Some((error, name)) = &mut self.named.recovery {
                    ui.colored_label(ui.visuals().warn_fg_color, error.as_str());
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .char_limit(64)
                                .desired_width(160.),
                        );
                        let label = name.trim();
                        let available = valid_name(label)
                            && self
                                .named
                                .book
                                .as_ref()
                                .is_some_and(|b| !b.items.contains_key(label));
                        if ui
                            .add_enabled(
                                available
                                    && !self.output.visible()
                                    && !self.exporting
                                    && self.texture.is_some(),
                                egui::Button::new("Save as new version"),
                            )
                            .clicked()
                        {
                            self.named.save_as = Some(label.to_owned());
                            self.roll.done = true;
                        }
                        if !available {
                            ui.small("Choose an unused name.");
                        }
                    });
                }
            });
        }
        let Some(reference) = &mut self.named.reference else {
            return;
        };
        let mut close = false;
        egui::SidePanel::left("editor_ref")
            .default_width(ctx.available_rect().width() * 0.43)
            .width_range(130.0..=ctx.available_rect().width().max(260.) * 0.65)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    close = ui.button("Unpin").clicked();
                    if ui.button("Fit").clicked() {
                        reference.zoom = 1.;
                    }
                    ui.add(egui::Slider::new(&mut reference.zoom, 1.0..=5.).suffix("×"));
                });
                ui.small(format!("Frozen · {}", reference.name));
                let current = if reference.path == self.file {
                    Some(&self.recipe)
                } else {
                    self.roll.drafts.get(&reference.path).map(|d| &d.recipe)
                };
                if current.is_some_and(|r| r != &reference.edit) {
                    ui.small("Edited since pinning");
                }
                let texture = reference.image.get();
                let fit = ui.available_size() / texture.size_vec2();
                crate::camera::reserve_scrollbar(ui);
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.image((
                        texture.id(),
                        texture.size_vec2() * fit.x.min(fit.y).max(0.01) * reference.zoom,
                    ));
                });
            });
        if close {
            self.named.reference = None;
        }
    }
    pub(crate) fn open_version_output(&mut self) {
        if let Some(branch) = &self.named.branch {
            let proof = self
                .named
                .book
                .as_ref()
                .is_some_and(|b| b.papers.contains_key(&branch.name));
            self.output
                .open_version(&self.defaults, &self.file, &branch.name, proof);
            self.named.export = Some(self.recipe.clone());
        } else {
            self.output.open(&self.defaults);
        }
    }

    pub(crate) fn working_copy_identity(&self) -> Result<(String, String, u64)> {
        if !self.can_send_copy() || !self.copy_unchanged() {
            return Err("Save the version first, then reopen it to add it.".into());
        }
        let label = self.named.editing_name().ok_or("No version is open")?;
        let id = self
            .named
            .book
            .as_ref()
            .and_then(|b| b.ids.get(label))
            .ok_or("Reopen the saved version first.")?;
        let (current, recipe) = delivery_by_id(&self.file, id)?;
        if recipe != self.recipe {
            return Err("Copy changed elsewhere. Reopen it before adding.".into());
        }
        Ok((current, id.clone(), crate::deliver::copy_hash(&recipe)?))
    }

    pub(crate) fn open_identified_copy(&mut self, id: &str, digest: u64) -> Result<()> {
        if self.named.branch.is_some() {
            return Err("Finish the current version before opening another.".into());
        }
        let book = Book::snapshot(&desk::db()?, &Book::key(&self.file, self.stamp), false)?;
        let (label, recipe) = book.clone().resolve(id)?;
        if crate::deliver::copy_hash(&recipe)? != digest {
            return Err(format!("Copy “{label}” changed. Review it before opening."));
        }
        self.named.book = Some(book);
        self.named_action(Action::Edit(label))
    }

    pub(crate) fn can_send_copy(&self) -> bool {
        self.named.branch.is_some()
            && !self.named.separate
            && self.named.recovery.is_none()
            && self.named.save_as.is_none()
            && self.texture.is_some()
            && !self.failed
            && !self.sync.active()
            && !self.output.visible()
            && !self.exporting
            && self.state.framing.is_none()
            && !self.finishing
            && !self.saved
    }

    // A detached copy's initial recipe belongs to its master. Compare against
    // the saved copy instead, including proof settings and recovery work.
    pub(crate) fn master_for_pick(
        &self,
    ) -> (
        Recipe,
        Vec<Recipe>,
        Vec<Recipe>,
        crate::colour::proof::Proof,
    ) {
        if let Some(branch) = &self.named.branch {
            (
                branch.master.clone(),
                branch.undo.clone(),
                branch.redo.clone(),
                branch.proof.clone(),
            )
        } else {
            (
                self.recipe.clone(),
                self.state.undo.clone(),
                self.state.redo.clone(),
                self.state.proof.clone(),
            )
        }
    }

    pub(crate) fn copy_unchanged(&self) -> bool {
        let (Some(branch), Some(book)) = (&self.named.branch, &self.named.book) else {
            return false;
        };
        self.named.recovery.is_none()
            && self.named.save_as.is_none()
            && book.items.get(&branch.name) == Some(&self.recipe)
            && book
                .papers
                .get(&branch.name)
                .is_none_or(|paper| self.state.proof.paper().as_ref() == Some(paper))
    }

    pub(crate) fn pending_working_edits(&self) -> usize {
        usize::from(
            self.named
                .branch
                .as_ref()
                .is_some_and(|b| b.master != self.initial),
        ) + self
            .roll
            .drafts
            .values()
            .filter(|d| d.recipe != d.initial)
            .count()
    }

    pub(crate) fn commit_output_copy(
        &mut self,
    ) -> Result<(String, crate::deliver::CopyCheck, Recipe)> {
        if !self.can_send_copy() {
            return Err("Finish the version review or wait for a valid preview.".into());
        }
        let label = self.named.editing_name().unwrap().to_owned();
        let recipe = self.recipe.clone();
        let digest = crate::deliver::copy_hash(&recipe)?;
        let prior = self.named.book.as_ref().ok_or("Missing version book")?;
        let expected = prior
            .ids
            .get(&label)
            .cloned()
            .ok_or("Reopen the saved version first.")?;
        self.finish_branch(true);
        if self.named.branch.is_some() {
            return Err(self.status.clone());
        }
        // An unchanged branch may have been replaced in a different window.
        let current = self.named.book.as_ref().ok_or("Missing saved copy")?;
        if current.ids.get(&label) != Some(&expected) || current.items.get(&label) != Some(&recipe)
        {
            return Err("Version changed elsewhere. Reopen it before sending.".into());
        }
        Ok((
            label,
            crate::deliver::CopyCheck {
                digest,
                id: Some(expected),
            },
            recipe,
        ))
    }

    pub(crate) fn finish_branch(&mut self, save: bool) {
        let Some(branch) = self.named.branch.take() else {
            return;
        };
        let save_as = self.named.save_as.take();
        if save {
            let prior = self.named.book.as_ref().unwrap();
            let mut next = prior.clone();
            let label = save_as.as_ref().unwrap_or(&branch.name);
            if save_as.is_some() && (!valid_name(label) || prior.items.contains_key(label)) {
                self.named.recovery =
                    Some(("Choose an unused version name.".into(), label.clone()));
                self.named.branch = Some(branch);
                return;
            }
            next.items.insert(label.clone(), self.recipe.clone());
            if let Some(old) = next.papers.get(&branch.name) {
                let Some(paper) = self
                    .state
                    .proof
                    .paper()
                    .filter(|p| p.fingerprint == old.fingerprint)
                else {
                    self.status = "Restore the matching proof profile before saving".into();
                    self.named.branch = Some(branch);
                    return;
                };
                next.papers.insert(label.clone(), paper);
            }
            if let Err(e) = next.commit(prior, &self.file, self.stamp, self.photo_id) {
                let suggested = save_as.unwrap_or_else(|| {
                    (1..=MAX + 1)
                        .map(|i| format!("Recovered {i}"))
                        .find(|name| !prior.items.contains_key(name))
                        .unwrap()
                });
                self.named.recovery = Some((e.clone(), suggested));
                self.named.refresh_after_branch = true;
                self.named.branch = Some(branch);
                self.status = e;
                return;
            }
            self.named.saved_for_quick = Some(Box::new((label.clone(), self.recipe.clone())));
            self.named.book = Some(next);
        }
        self.named.recovery = None;
        if std::mem::take(&mut self.named.refresh_after_branch) && !save {
            self.named.book = None;
        }
        self.recipe = branch.master;
        self.state.proof = branch.proof;
        self.invalidate_display();
        self.state.undo = branch.undo;
        self.state.redo = branch.redo;
        self.before = false;
        self.state.advanced_ui.stop();
        self.status = if save {
            "Saved named version"
        } else {
            "Discarded version changes"
        }
        .into();
    }
    #[cfg(test)]
    pub(crate) fn start_test_copy(&mut self, name: &str, settings: Recipe) {
        let mut book = Book::default();
        book.items.insert(name.into(), settings);
        self.named.book = Some(book);
        self.named_action(Action::Edit(name.into())).unwrap();
    }
    fn named_action(&mut self, a: Action) -> Result<()> {
        if let Some(peer) = self.named.peer.as_ref() {
            match &a {
                Action::Edit(k)
                | Action::Remove(k)
                | Action::Rename(k, true)
                | Action::StartPaste(k)
                | Action::Paste(k, _)
                    if k == peer =>
                {
                    return Err(format!("“{k}” is open in the second Develop window."));
                }
                _ => {}
            }
        }
        let prior = self.named.book.as_ref().unwrap();
        let name = self.named.name.trim();
        let mut next = prior.clone();
        let mut result = String::from("Named versions saved");
        match a {
            Action::StartPaste(k) => {
                if prior.items.len() >= MAX {
                    return Err("Free one named version slot for the backup before pasting.".into());
                }
                let source = self.copied.clone().ok_or("Copy develop settings first")?;
                self.named.paste = Some(Box::new((k, source, batch::Plan::default())));
                return Ok(());
            }
            Action::Paste(k, r) => {
                let backup = next.replace_with_backup(&k, *r)?;
                result = format!("Updated {k}. Previous version saved as {backup}.");
            }
            Action::Save(proof) => {
                if !valid_name(name) || next.items.contains_key(name) {
                    return Err("Enter a new version name".into());
                }
                next.items.insert(name.into(), self.recipe.clone());
                if proof {
                    next.papers.insert(
                        name.into(),
                        self.state
                            .proof
                            .paper()
                            .ok_or("Choose a printer profile in Proof first")?,
                    );
                }
            }
            Action::Rename(old, rename) => next.transfer(&old, name, rename)?,
            Action::Remove(k) => {
                next.items.remove(&k);
                next.papers.remove(&k);
                next.ids.remove(&k);
            }
            Action::Export(k) => {
                let r = prior.items[&k].clone();
                self.output.open_version(
                    &self.defaults,
                    &self.file,
                    &k,
                    prior.papers.contains_key(&k),
                );
                self.named.export = Some(r);
                return Ok(());
            }
            Action::Edit(k) => {
                let proof = self.state.proof.clone();
                if let Some(p) = prior.papers.get(&k) {
                    self.state.proof.restore(p)?;
                }
                let r = prior.items[&k].clone();
                self.named.branch = Some(Branch {
                    session: Arc::new(()),
                    name: k,
                    proof,
                    master: std::mem::replace(&mut self.recipe, r),
                    undo: std::mem::take(&mut self.state.undo),
                    redo: std::mem::take(&mut self.state.redo),
                });
                self.before = false;
                self.state.advanced_ui.stop();
                self.invalidate_display();
                return Ok(());
            }
            Action::Write => {
                let path = self.file.with_added_extension("fastbridge.json");
                if let Some(file) = rfd::FileDialog::new()
                    .set_directory(self.file.parent().unwrap_or(Path::new(".")))
                    .set_file_name(path.file_name().unwrap_or_default().to_string_lossy())
                    .add_filter("Version bundle", &["json"])
                    .save_file()
                {
                    if decode::extension(&file) != "json" {
                        return Err("Use a new .json filename".into());
                    }
                    prior.write(&file, source_tag(&self.file, self.stamp.0)?)?;
                    self.status = "Portable version bundle saved".into();
                }
                return Ok(());
            }
            Action::Import => {
                let Some(file) = rfd::FileDialog::new()
                    .set_directory(self.file.parent().unwrap_or(Path::new(".")))
                    .add_filter("Version bundle", &["json"])
                    .pick_file()
                else {
                    return Ok(());
                };
                next.include(Book::read(&file, source_tag(&self.file, self.stamp.0)?)?)?;
            }
        }
        next.commit(prior, &self.file, self.stamp, self.photo_id)?;
        self.named.book = Some(next);
        self.named.name.clear();
        self.named.naming = None;
        self.status = result;
        Ok(())
    }
    pub(crate) fn named_controls(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Compare with…", |ui| {
        if self.named.label.is_empty() {
            self.named.label = "Original".into()
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Set current as Before").clicked() {
                self.named
                    .set_before("Snapshot".into(), self.recipe.clone());
            }
            if ui.button("Reset Before").clicked() {
                self.named.label = "Original".into();
                self.named.baseline = None;
            }
        });
        ui.small(format!(
            "Before · {}. Split comparisons use the current framing and decoded source.",
            self.named.label
        ));
        let can_pin = !self.before
            && self.last.as_ref().is_some_and(|q| {
                q.recipe == self.recipe
                    && q.diagnostic == auto::Diagnostic::Normal
                    && !q.clip.contains(&true)
                    && q.edge == self.settled
            });
        if ui.add_enabled(can_pin, egui::Button::new("Pin current preview as reference"))
            .on_hover_text("Wait for a clean preview with clipping and diagnostic overlays off. Select another photo on the filmstrip to compare.")
            .clicked()
            && let Some(img) = &self.displayed
        {
            self.named.reference = Some(Reference {
                name: self.file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                image: colour::Preview::new(ui.ctx(), "editor-reference", img.as_ref().clone()),
                zoom: 1.,
                path:self.file.clone(),
                edit:self.recipe.clone(),
            });
        }

        });
        if self.named.branch.is_some() {
            ui.small("Finish editing this version before opening another.");
            return;
        }
        if self.named.book.is_none() && self.named.error.is_none() {
            match desk::db()
                .and_then(|db| Book::snapshot(&db, &Book::key(&self.file, self.stamp), true))
            {
                Ok(book) => self.named.book = Some(book),
                Err(e) => self.named.error = Some(e),
            }
        }
        let Some(book) = self.named.book.as_ref() else {
            ui.label(self.named.error.as_deref().unwrap_or_default());
            return;
        };
        if let Some(paste) = self.named.paste.as_deref_mut() {
            let (name, source, plan) = paste;
            ui.strong(format!("Paste into version “{name}”"));
            ui.small("The previous version will remain as a named backup. Your working edit stays unchanged.");
            if ui.button("Cancel paste").clicked() {
                self.named.paste = None;
                return;
            }
            if let Some(r) = plan.single(ui, source, &book.items[name.as_str()], &self.file) {
                let k = name.clone();
                self.named.paste = None;
                if let Err(e) = self.named_action(Action::Paste(k, Box::new(r))) {
                    self.status = e;
                }
            }
            return;
        }

        let mut action = None;
        let mut focus = false;
        ui.horizontal(|ui| {
            ui.strong("Snapshots");
            if ui
                .button("+ New")
                .on_hover_text("Save these adjustments for this photo")
                .clicked()
            {
                self.named.name = (1..)
                    .map(|n| format!("Snapshot {n}"))
                    .find(|label| !book.items.contains_key(label))
                    .unwrap();
                self.named.naming = Some((String::new(), false));
                focus = true;
            }
        });
        if let Some((source, rename)) = self.named.naming.clone() {
            if !source.is_empty() {
                ui.label(format!(
                    "{} “{source}”",
                    if rename { "Rename" } else { "Duplicate" }
                ));
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.named.name)
                    .hint_text("Snapshot name")
                    .char_limit(64)
                    .desired_width(f32::INFINITY),
            );
            if focus {
                edit.request_focus();
            }
            let name = self.named.name.trim();
            let free = valid_name(name) && !book.items.contains_key(name);
            if !free && !name.is_empty() {
                ui.small("Choose a different name.");
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(free, egui::Button::new("Save")).clicked()
                    || (free && edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    action = Some(if source.is_empty() {
                        Action::Save(false)
                    } else {
                        Action::Rename(source.clone(), rename)
                    });
                }
                if source.is_empty()
                    && self.state.proof.paper().is_some()
                    && ui
                        .add_enabled(free, egui::Button::new("Save proof"))
                        .clicked()
                {
                    action = Some(Action::Save(true));
                }
                if ui.button("Cancel").clicked() {
                    self.named.naming = None;
                    self.named.name.clear();
                }
            });
        }
        for (k, v) in &book.items {
            ui.push_id(k, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let title = ui.add_sized([(ui.available_width()-50.).max(60.),26.], egui::Button::new(k).selected(self.recipe == *v).truncate())
                        .on_hover_text("Recall into working edit. Right-click for copy and paste.");
                    let mut transfer = |ui: &mut egui::Ui| -> bool {
                        if ui.button("Copy Develop Settings").clicked() {
                            self.copied = Some(v.clone());
                            self.status = format!("Copied settings from {k}");
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.copied.is_some(),
                                egui::Button::new("Paste Develop Settings…"),
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            return true;
                        }
                        false
                    };
                    title.context_menu(|ui| {
                        if transfer(ui) {
                            action = Some(Action::StartPaste(k.clone()));
                        }
                    });
                    if title.clicked() {
                        self.recipe = v.clone();
                        self.before = false;
                    }
                    ui.menu_button("•••", |ui| {
                    let open_elsewhere = self.named.peer.as_ref() == Some(k);
                    if ui.ctx().viewport_id() == egui::ViewportId::ROOT
                        && ui.small_button(if open_elsewhere {"Show window"} else {"New window"})
                            .on_hover_text("Edit this copy in a second Develop window. Your current edit stays here.")
                            .clicked()
                    {
                        self.named.window_request = Some(k.clone());
                    }
                    if ui
                        .add_enabled(!open_elsewhere, egui::Button::new("Edit copy").small())
                        .on_hover_text("Edit this named version independently of the working edit")
                        .clicked()
                    {
                        action = Some(Action::Edit(k.clone()))
                    }
                    if ui.button("Use as Before").clicked() {
                        self.named.label = k.clone();
                        self.named.baseline = Some(Arc::new(v.clone()));
                    }
                    if ui.button("Export…").clicked() {
                        action = Some(Action::Export(k.clone()))
                    }

                        if transfer(ui) {
                            action = Some(Action::StartPaste(k.clone()));
                        }
                        ui.separator();
                        for (label, rename) in [("Rename", true), ("Duplicate", false)] {
                            if ui.button(label).clicked() {
                                self.named.name = if rename {k.clone()} else {format!("{k} copy")};
                                self.named.naming = Some((k.clone(),rename));
                                ui.close_menu();
                            }
                        }
                        ui.menu_button("Remove…", |ui| {
                            if ui.button("Confirm removal").clicked() {
                                action = Some(Action::Remove(k.clone()));
                                ui.close_menu();
                            }
                        });
                    });
                });
                if let Some(p) = book.papers.get(k) {
                    ui.small(format!("Proof · {} · Print TIFF", p.name));
                }
            });
        }

        ui.menu_button("Manage snapshots", |ui| {
            if ui
                .add_enabled(
                    !book.items.is_empty(),
                    egui::Button::new("Export snapshots…"),
                )
                .clicked()
            {
                action = Some(Action::Write);
                ui.close_menu();
            }
            if ui.button("Import snapshots…").clicked() {
                action = Some(Action::Import);
                ui.close_menu();
            }
        });
        if let Some(a) = action
            && let Err(e) = self.named_action(a)
        {
            self.status = e;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an isolated GRAINSTRIDE_DATA_HOME"]
    fn identified_copy_uses_real_store_and_preserves_master() {
        let home = std::path::PathBuf::from(
            std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("isolated profile required"),
        );
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join("working-pick-fixture.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([20, 50, 90]))
            .save(&path)
            .unwrap();
        let db = desk::db().unwrap();
        let key = Book::key(&path, stamp(&path).unwrap());
        let mut book = Book::default();
        let copy = Recipe {
            exposure: 0.75,
            ..Default::default()
        };
        book.items.insert("First".into(), copy.clone());
        book.assign_ids(&db).unwrap();
        let id = book.ids["First"].clone();
        desk::put(&db, &key, &book.items).unwrap();
        desk::put(&db, &format!("copy20/{key}"), &book.ids).unwrap();
        let digest = crate::deliver::copy_hash(&copy).unwrap();
        let ctx = egui::Context::default();
        let mut editor = Editor::new(
            path.clone(),
            ctx,
            None,
            vec![],
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        editor.recipe.exposure = -0.5;
        assert!(editor.open_identified_copy(&id, digest + 1).is_err());
        assert_eq!(editor.recipe.exposure, -0.5);
        assert!(editor.open_identified_copy("missing", digest).is_err());
        editor.open_identified_copy(&id, digest).unwrap();
        assert_eq!(editor.recipe.exposure, 0.75);
        editor.recipe.exposure = 1.0;
        assert!(!editor.copy_unchanged());
        editor.finish_branch(false);
        assert_eq!(editor.recipe.exposure, -0.5);
        book.transfer("First", "Renamed", true).unwrap();
        desk::put(&db, &key, &book.items).unwrap();
        desk::put(&db, &format!("copy20/{key}"), &book.ids).unwrap();
        editor.open_identified_copy(&id, digest).unwrap();
        assert_eq!(editor.named.editing_name(), Some("Renamed"));
        editor.finish_branch(false);
        book.ids
            .insert("Renamed".into(), "11111111111111111111111111111111".into());
        desk::put(&db, &format!("copy20/{key}"), &book.ids).unwrap();
        assert!(editor.open_identified_copy(&id, digest).is_err());
        assert_eq!(editor.recipe.exposure, -0.5);
    }

    #[test]
    fn reviewed_import_preserves_existing_copies_and_rejects_stale_book() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)").unwrap();
        let path = Path::new("reviewed-import.raw");
        let stamp = (123, 456);
        let key = Book::key(path, stamp);
        let mut original = Book::default();
        let mut old = Recipe::default(); old.exposure = 1.;
        original.items.insert("Client".into(), old.clone());
        original.assign_ids(&db).unwrap();
        desk::put(&db, &key, &original.items).unwrap();
        desk::put(&db, &format!("copy20/{key}"), &original.ids).unwrap();
        let prior = import_snapshot(&db, path, stamp).unwrap();
        let mut incoming = Recipe::default(); incoming.exposure = -1.;
        let tx = db.transaction().unwrap();
        assert_eq!(import_copy(&tx, path, stamp, &prior, incoming.clone()).unwrap(), "Adobe import 1");
        tx.commit().unwrap();
        let after = Book::load(&db, &key).unwrap();
        assert_eq!(after.items["Client"], old);
        assert_eq!(after.ids["Client"], original.ids["Client"]);
        assert_eq!(after.items["Adobe import 1"], incoming);
        assert!(import_copy(&db, path, stamp, &prior, Recipe::default()).is_err());
        assert!(Book::load(&db, &key).unwrap() == after);
    }

    #[test]
    fn legacy_ids_survive_rename_and_edit_but_not_recreation() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)")
            .unwrap();
        let key = "snapshot08/legacy";
        let mut b = Book::default();
        b.items.insert("Client".into(), Recipe::default());
        desk::put(&db, key, &b.items).unwrap();
        assert!(Book::snapshot(&db, key, false).unwrap().ids.is_empty());
        let mut b = Book::snapshot(&db, key, true).unwrap();
        let id = b.ids["Client"].clone();
        assert_eq!(Book::snapshot(&db, key, true).unwrap().ids["Client"], id);
        b.transfer("Client", "Final", true).unwrap();
        b.transfer("Final", "Client", false).unwrap();
        b.items.get_mut("Final").unwrap().exposure = 1.;
        b.assign_ids(&db).unwrap();
        assert_ne!(b.ids["Client"], id);
        let (name, recipe) = b.clone().resolve(&id).unwrap();
        assert_eq!(name, "Final");
        assert_eq!(recipe.exposure, 1.);
        let backup = b.replace_with_backup("Final", Recipe::default()).unwrap();
        b.assign_ids(&db).unwrap();
        assert_eq!(b.ids["Final"], id);
        assert_ne!(b.ids[&backup], id);
        b.items.remove("Final");
        b.ids.remove("Final");
        b.transfer("Client", "Final", false).unwrap();
        b.assign_ids(&db).unwrap();
        assert!(b.clone().resolve(&id).is_err());
        b.ids.insert("Final".into(), b.ids["Client"].clone());
        assert!(b.validate().is_err());
    }

    #[test]
    fn portable_bundle_neither_exports_nor_accepts_local_ids() {
        let mut b = Book::default();
        b.items.insert("Print".into(), Recipe::default());
        b.ids.insert("Print".into(), "c".repeat(32));
        let mut value = serde_json::to_value(&b).unwrap();
        assert!(value.get("ids").is_none());
        value["ids"] = serde_json::json!({"Print":"c".repeat(32)});
        let mut imported: Book = serde_json::from_value(value).unwrap();
        assert!(imported.ids.is_empty());
        imported
            .assign_ids(&rusqlite::Connection::open_in_memory().unwrap())
            .unwrap();
        assert_ne!(imported.ids["Print"], b.ids["Print"]);
    }
    #[test]
    fn duplicate_and_rename_preserve_original() {
        let mut b = Book::default();
        b.items.insert("A".into(), Recipe::default());
        b.transfer("A", "B", false).unwrap();
        b.items.get_mut("B").unwrap().exposure = 1.;
        assert!(b.transfer("B", "A", true).is_err());
        b.transfer("B", "C", true).unwrap();
        assert_eq!(b.items["A"].exposure, 0.);
        assert_eq!(b.items["C"].exposure, 1.);
        assert!(!b.items.contains_key("B"));
    }
    #[test]
    fn paste_creates_unique_backup_and_never_evicts() {
        let mut b = Book::default();
        let old = Recipe {
            contrast: -40.,
            ..Default::default()
        };
        b.items.insert("Client".into(), old.clone());
        let next = Recipe {
            exposure: 1.,
            ..old.clone()
        };
        let first = b.replace_with_backup("Client", next.clone()).unwrap();
        assert_eq!(b.items[&first], old);
        assert!(b.replace_with_backup("Client", next.clone()).is_err());
        let second = b.replace_with_backup("Client", old.clone()).unwrap();
        assert_ne!(first, second);
        assert_eq!(b.items[&second], next);
        assert_eq!(b.items["Client"], old);
        while b.items.len() < MAX {
            b.items.insert(b.items.len().to_string(), old.clone());
        }
        let full = b.clone();
        assert!(b.replace_with_backup("Client", next).is_err());
        assert!(full == b);
    }
    #[test]
    fn bundle_round_trip_and_conflict() {
        let path = std::env::temp_dir().join(format!(
            "fb-named-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let mut b = Book::default();
        b.items.insert(
            "Print".into(),
            Recipe {
                crop: [0.1, 0., 0., 0.],
                ..Default::default()
            },
        );
        b.write(&path, 321).unwrap();
        assert!(b.write(&path, 321).is_err());
        assert!(Book::read(&path, 322).is_err());
        let read = Book::read(&path, 321).unwrap();
        assert!(read == b);
        assert!(b.include(read).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
