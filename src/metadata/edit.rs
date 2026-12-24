use super::*;
use std::collections::{BTreeMap, HashSet};

const KEY: &str = "iptc_templates_v1";
#[derive(Default)]
pub(super) struct Editor {
    templates: BTreeMap<String, Fields>,
    name: String,
    append: bool,
    seconds: i32,
}
impl Editor {
    pub(super) fn load(c: &Connection) -> Result<Self> {
        Ok(Self {
            templates: desk::get(c, KEY)?,
            ..Default::default()
        })
    }
}
fn validate(i: usize, value: &str) -> Result<()> {
    if value.is_empty() {
        return Ok(());
    }
    let label = FIELDS[i].0;
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        || value.len() > 65536
    {
        return Err(format!("Invalid or oversized {label}"));
    }
    if i == 8 && !(value.starts_with("https://") || value.starts_with("http://")) {
        return Err("Use an http or https rights URL".into());
    }
    if i == 16
        && (!(2..=3).contains(&value.len()) || !value.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return Err("Use a two or three letter country code".into());
    }
    if i == CAPTURE {
        time::shift(value, 0)?;
    }
    Ok(())
}
fn apply(row: &Row, fields: &Fields, append: bool) -> Result<Fields> {
    let mut result = row.local.clone();
    for (i, item) in fields.iter().enumerate() {
        let Some(value) = item else { continue };
        let existing = row.effective[i].as_deref().unwrap_or_default();
        let data = if append {
            if value.is_empty() {
                continue;
            }
            if !existing.is_empty() && matches!(i, 8 | 16 | CAPTURE) {
                return Err(format!("Cannot append to {}. Choose Replace.", FIELDS[i].0));
            }
            if existing.is_empty() {
                value.clone()
            } else {
                format!("{existing} {value}")
            }
        } else {
            value.clone()
        };
        validate(i, &data)?;
        result[i] = Some(data);
    }
    Ok(result)
}
impl State {
    fn checked(&self) -> Fields {
        std::array::from_fn(|i| self.dirty[i].then(|| self.values[i].clone()))
    }
    pub(super) fn save(&mut self) -> Result<()> {
        let changes = self.checked();
        let next = self
            .rows
            .iter()
            .map(|r| apply(r, &changes, self.editor.append))
            .collect::<Result<Vec<_>>>()?;
        save(&self.rows, &next)?;
        for (row, data) in self.rows.iter_mut().zip(next) {
            for (i, v) in data.iter().enumerate() {
                if v.is_some() {
                    row.effective[i] = v.clone()
                }
            }
            row.local = data;
        }
        for i in 0..N {
            self.values[i] = self.rows[0].effective[i].clone().unwrap_or_default();
            self.mixed[i] = self
                .rows
                .iter()
                .any(|r| r.effective[i].as_deref().unwrap_or_default() != self.values[i]);
            if self.mixed[i] {
                self.values[i].clear()
            }
        }
        self.dirty.fill(false);
        self.editor.append = false;
        Ok(())
    }
    pub(super) fn templates(&mut self, ui: &mut egui::Ui, status: &mut String) {
        ui.collapsing("IPTC templates", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.text_edit_singleline(&mut self.editor.name);
                if ui
                    .add_enabled(
                        !self.editor.name.trim().is_empty() && self.dirty.contains(&true),
                        egui::Button::new("Save checked fields"),
                    )
                    .clicked()
                {
                    let mut templates = self.editor.templates.clone();
                    templates.insert(self.editor.name.clone(), self.checked());
                    match connection().and_then(|db| desk::put(&db, KEY, &templates)) {
                        Ok(()) => {
                            self.editor.templates = templates;
                            *status = "Template saved".into()
                        }
                        Err(e) => *status = e,
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (key, fields) in &self.editor.templates {
                    if ui.button(key).clicked() {
                        self.editor.name = key.clone();
                        for (i, value) in fields.iter().enumerate() {
                            self.dirty[i] = value.is_some();
                            if let Some(value) = value {
                                self.values[i] = value.clone()
                            }
                        }
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.editor.append, false, "Replace checked values");
            ui.radio_value(&mut self.editor.append, true, "Append to each photo");
        });
        if self.editor.append {
            ui.small("Enter only the text to add. Blank values are skipped.");
        }
    }
    pub(super) fn time_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.collapsing("Correct capture time",|ui|{
            ui.small("Shift all selected capture times together. Local values take precedence over sidecar and embedded times. Fractions and offsets are preserved.");
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::DragValue::new(&mut self.editor.seconds).range(-31_536_000..=31_536_000).suffix(" seconds"));
                if ui.add_enabled(self.editor.seconds!=0,egui::Button::new("Preview shift")).clicked(){action=Some(Action::Shift(self.editor.seconds))}
                if ui.button("Review undo").clicked(){action=Some(Action::Undo)}
            });
        });
        action
    }
}
fn save(rows: &[Row], next: &[Fields]) -> Result<()> {
    let mut c = connection()?;
    let tx = c.transaction().map_err(err)?;
    for (r, new) in rows.iter().zip(next) {
        if safe_id(&r.path)? != r.identity || local(&tx, &r.path)? != r.local {
            return Err("Local metadata changed. Reopen File Info.".into());
        }
        tx.execute(
            "INSERT OR REPLACE INTO iptc09 VALUES(?,?)",
            rusqlite::params![
                catalog::key(&r.path),
                serde_json::to_string(new).map_err(err)?
            ],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}
pub(super) enum Action {
    Shift(i32),
    Undo,
    Xmp,
    Ratings,
    Flags,

    Privacy(bool),
}
pub(super) struct Clock {
    row: Row,
    old: String,
    next: Option<String>,
    identity: (u64, u64, u64, u64),
}
pub(super) enum Review {
    Time(Vec<Clock>, bool),
    Sidecars(Vec<Plan>),
}
impl Review {
    pub(super) fn plan(rows: Vec<Row>, action: Action, marks: bool, adobe: bool, develop: bool) -> Result<Self> {
        let mut cache = Default::default();
        let mut adobe_cache = AdobeStems::new();
        let mut private_cache = PrivateCache::new();
        let c = connection()?;
        let mut unique = HashSet::new();
        let mut plans = vec![];
        let mut times = vec![];
        let mut bytes = 0;
        for row in rows {
            if !unique.insert(row.path.clone()) {
                continue;
            }
            if safe_id(&row.path)? != row.identity || local(&c, &row.path)? != row.local {
                return Err("Local metadata changed. Reopen File Info.".into());
            }
            match action {
                Action::Xmp | Action::Ratings | Action::Flags | Action::Privacy(_) => {
                    let before = if matches!(action, Action::Xmp | Action::Ratings | Action::Flags) { write_packet_cached(&row.path, adobe, &mut adobe_cache, &mut private_cache)? } else { check_private_write_cached(&row.path, &mut private_cache)?; with_directory(&row.path, &mut cache)? };
                    let proposed = if let Action::Privacy(personal) = action {
                        privacy::clean(row.path, row.identity, before, personal)?
                    } else if matches!(action, Action::Ratings) {
                        preview_rating(&row, before)?
                    } else if matches!(action, Action::Flags) {
                        preview_flag(&row, before)?

                    } else {
                        preview(&row, before, marks, develop)?
                    };
                    if let Some(p) = proposed {
                        bytes += p.before.data().len()
                            + p.after.len()
                            + p.diff.iter().map(String::len).sum::<usize>();
                        if bytes > 48 * 1024 * 1024 {
                            return Err("Review exceeds 48 MiB. Select a smaller batch.".into());
                        }
                        plans.push(p);
                    }
                }
                Action::Shift(_) | Action::Undo => {
                    let identity = row.identity;
                    let old = row.effective[CAPTURE]
                        .clone()
                        .or_else(|| time::embedded(&row.path))
                        .ok_or_else(|| format!("Missing capture time • {}", row.path.display()))?;
                    let next = if let Action::Shift(delta) = action {
                        Some(time::shift(&old, delta)?)
                    } else {
                        let prior: Option<(String, Option<String>)> = c
                            .query_row(
                                "SELECT adjusted,previous FROM capture_undo_v2 WHERE path=? AND photo=?",
                                rusqlite::params![catalog::key(&row.path),format!("{identity:?}")],
                                |r| Ok((r.get(0)?, r.get(1)?)),
                            )
                            .optional()
                            .map_err(err)?;
                        let Some((expected, value)) = prior else {
                            return Err(format!("No shift to undo for {}", row.path.display()));
                        };
                        if expected != old {
                            return Err("Capture time has changed since correction".into());
                        }
                        value
                    };
                    times.push(Clock {
                        row,
                        old,
                        next,
                        identity,
                    });
                }
            }
        }
        if !times.is_empty() {
            return Ok(Self::Time(times, matches!(action, Action::Undo)));
        }
        if plans.is_empty() {
            return Err("No differences to write.".into());
        }
        Ok(Self::Sidecars(plans))
    }
    pub(super) fn ui(&self, ui: &mut egui::Ui) {
        match self {
            Self::Time(rows, _) => {
                ui.strong("Review capture time changes");
                ui.small("Saved in FastBridge only. A new correction replaces the previous undo point. Undo restores the prior displayed time as a local override. Review XMP separately if required.");
                for t in rows {
                    ui.label(format!(
                        "{}    {} → {}",
                        t.row.path.display(),
                        t.old,
                        t.next.as_deref().unwrap_or("Use original metadata")
                    ));
                }
            }
            Self::Sidecars(plans) => {
                ui.strong(format!("Review {} XMP sidecar changes", plans.len()));
                let review = plans.iter().filter_map(|p| p.compatibility.as_ref()).filter(|c| c.check).count();
                if review > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Check Adobe compatibility on {review} photo(s)"));
                }
                ui.label("Changes are saved to the paths below. Earlier files stay saved if a later write fails.");
                if plans.iter().any(|p| p.recipe.is_some()) {
                    ui.label("Supported Adobe settings will be replaced. Save any Lightroom catalog edits before reading metadata from disk.");
                }
                ui.small("Other fields and dated backups may contain private information.");
                for p in plans {
                    ui.separator();
                    ui.strong(p.before.path.display().to_string());
                    if let Some(c) = &p.compatibility {
                        let color = if c.check { ui.visuals().warn_fg_color } else { ui.visuals().strong_text_color() };
                        ui.colored_label(color, c.route);
                        if c.eligible + c.native > 0 {
                            ui.label(format!("Masks translated to Adobe XMP  {}     FastBridge only  {}", c.eligible, c.native))
                                .on_hover_text("Feathering, colour, brush and range rendering can differ between applications.");
                        }
                    }
                    for line in &p.diff {
                        ui.label(line);
                    }
                }
            }
        }
    }
    pub(super) fn confirm(self) -> Result<String> {
        match self {
            Self::Time(rows, undo) => {
                let mut c = connection()?;
                let tx = c.transaction().map_err(err)?;
                for t in &rows {
                    let p = &t.row.path;
                    if safe_id(p)? != t.identity || local(&tx, p)? != t.row.local {
                        return Err("Photo or local metadata changed. No corrections saved.".into());
                    }
                    if undo {
                        tx.execute(
                            "DELETE FROM capture_undo_v2 WHERE path=?",
                            [catalog::key(p)],
                        )
                        .map_err(err)?;
                    } else {
                        tx.execute(
                            "INSERT OR REPLACE INTO capture_undo_v2 VALUES(?,?,?,?)",
                            rusqlite::params![
                                catalog::key(p),
                                t.next,
                                t.old,
                                format!("{:?}", t.identity)
                            ],
                        )
                        .map_err(err)?;
                    }
                    let mut changed = t.row.local.clone();
                    changed[CAPTURE] = t.next.clone();
                    tx.execute(
                        "INSERT OR REPLACE INTO iptc09 VALUES(?,?)",
                        rusqlite::params![
                            catalog::key(p),
                            serde_json::to_string(&changed).map_err(err)?
                        ],
                    )
                    .map_err(err)?;
                }
                tx.commit().map_err(err)?;
                Ok(format!(
                    "{} capture times saved locally. Reopen File Info to review.",
                    rows.len()
                ))
            }
            Self::Sidecars(plans) => {
                let mut seen = HashSet::new();
                let mut adobe_cache = AdobeStems::new();
                let mut private_cache = PrivateCache::new();
                for p in &plans {
                    if !seen.insert(&p.before.path)
                        || safe_id(&p.file)? != p.id
                        || write_packet_cached(&p.file, p.before.adobe, &mut adobe_cache, &mut private_cache)? != p.before
                    {
                        return Err("Duplicate or changed file. No sidecars written.".into());
                    }
                }
                for (i, p) in plans.iter().enumerate() {
                    let msg = p.confirm().map_err(|why| {
                        format!(
                            "{i} completed • inspect {} • {why}",
                            p.before.path.display()
                        )
                    })?;
                    if plans.len() == 1 {
                        return Ok(msg);
                    }
                }
                Ok(format!(
                    "{} sidecars verified. Prior copies are beside the files with dated .bak suffixes.",
                    plans.len()
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn append_uses_each_photo_and_validates_codes() {
        let mut row = Row {
            identity: Default::default(),
            local: Default::default(),
            effective: Default::default(),
            mark: Default::default(),
            path: "a.nef".into(),
        };
        row.effective[0] = Some("Photo".into());
        let mut fields: Fields = Default::default();
        fields[0] = Some("one".into());
        assert_eq!(
            apply(&row, &fields, true).unwrap()[0].as_deref(),
            Some("Photo one")
        );
        assert_eq!(
            apply(&row, &fields, false).unwrap()[0].as_deref(),
            Some("one")
        );
        fields[16] = Some("INVALID".into());
        assert!(apply(&row, &fields, false).is_err());
    }
}
