//! Read-only compatibility scan followed by an explicit catalog-only transaction.
use super::{Recipe, Result, Stamp, err, persist, stamp};
use crate::advanced::migration as controls;
use crate::{catalog, desk, egui, metadata, name, xmp};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    thread,
};
const CRS: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";
mod brush_xml;
mod composite;
mod diagnostics;
mod export;
mod geometry;
mod mask_export;
pub(crate) use export::{has_develop, merge_develop_for_photo};
pub(crate) use mask_export::mask_projection;
pub(crate) fn native_global(recipe: &Recipe, path: Option<&Path>) -> Vec<&'static str> {
    let mut out = controls::native_global(&recipe.advanced);
    if recipe.recover && (recipe.process18 || path.is_none_or(crate::decode::raw)) {
        out.push("Highlight recovery");
    }
    if !recipe.camera_colour && path.is_none_or(crate::decode::raw) {
        out.push("Standard profile selection");
    }
    if recipe.calibration != [0; 9] {
        out.push("Camera chart calibration");
    }
    if recipe.angle != 0. || recipe.turns != 0 {
        out.push("Rotation");
    }
    if [
        recipe.distortion,
        recipe.ca_red,
        recipe.ca_blue,
        recipe.vignette,
        recipe.horizontal,
        recipe.vertical,
    ]
    .iter()
    .any(|v| *v != 0.)
    {
        out.push("Lens or perspective corrections");
    }
    out
}
mod gradients;
#[cfg(test)]
mod rendered;
mod rollback;
#[derive(Default, PartialEq, Debug)]
struct Settings {
    exact: Option<Recipe>,
    gradients: gradients::Layers,
    camera: geometry::Camera,
    curves: [Option<[i16; 9]>; 4],
    mapped: BTreeMap<String, f32>,
    report: BTreeSet<String>,
}
impl Settings {
    fn recipe(&self) -> Result<Recipe> {
        if let Some(r) = &self.exact {
            return r.clone().validate();
        }
        let mut r = Recipe::default();
        if let Some(crop) = self.camera.crop {
            r.crop = crop
        }
        if let Some(temp) = self.camera.temperature {
            r.temperature = temp
        }
        if let Some(tint) = self.camera.tint {
            r.tint = tint
        }
        controls::curves(&mut r.advanced, &self.curves);
        controls::gradients(&mut r.advanced, &self.gradients.ready);
        for (field, &v) in &self.mapped {
            match field.as_str() {
                "Exposure2012" => r.exposure = v,
                "Contrast2012" => r.contrast = v,
                "Highlights2012" => r.highlights = v,
                "Shadows2012" => r.shadows = v,
                "Whites2012" => r.whites = v,
                "Blacks2012" => r.blacks = v,
                "Saturation" => r.saturation = v,
                "Vibrance" => r.vibrance = v,
                "Sharpness" => r.sharpening = v,
                "SharpenRadius" => r.radius = v,
                "SharpenDetail" => r.detail = v,
                "SharpenEdgeMasking" => r.masking = v,
                "LuminanceSmoothing" => r.luminance = v,
                "ColorNoiseReduction" => r.chroma = v,
                _ if controls::apply(&mut r.advanced, field, v) => (),
                _ => return Err(format!("Unknown field {field}")),
            }
        }
        r.validate()
    }
    fn accept(&mut self, field: &str, text: &str) -> Result<()> {
        let v = text.trim();
        match field {
            "Version"
            | "ProcessVersion"
            | "HasSettings"
            | "RawFileName"
            | "AlreadyApplied"
            | "CameraProfileDigest" => (),
            "PerspectiveVertical"
            | "PerspectiveHorizontal"
            | "PerspectiveRotate"
            | "PerspectiveAspect"
            | "PerspectiveX"
            | "PerspectiveY"
            | "PerspectiveUpright"
                if v.parse::<f32>() == Ok(0.) => {}
            "PerspectiveScale" if v.parse::<f32>() == Ok(100.) => (),
            "WhiteBalance" | "Temperature" | "Tint" | "HasCrop" | "CropAngle" | "CropLeft"
            | "CropRight" | "CropTop" | "CropBottom" => self.camera.accept(field, v)?,
            "Exposure2012"
            | "Contrast2012"
            | "Highlights2012"
            | "Shadows2012"
            | "Whites2012"
            | "Blacks2012"
            | "Saturation"
            | "Vibrance"
            | "Sharpness"
            | "SharpenRadius"
            | "SharpenDetail"
            | "SharpenEdgeMasking"
            | "LuminanceSmoothing"
            | "ColorNoiseReduction" => {
                let val = v.parse::<f32>().map_err(|_| format!("Invalid {field}"))?;
                if self
                    .mapped
                    .insert(field.into(), val)
                    .is_some_and(|prev| prev != val)
                {
                    return Err(format!("Conflicting {field} entries"));
                }
            }
            "CameraProfile" | "LensProfileName" | "LookName" => {
                self.report.insert(format!(
                    "{field} {} (no equivalent profile)",
                    v.chars().take(100).collect::<String>()
                ));
            }
            _ if controls::apply(&mut Default::default(), field, 0.) => {
                let val = v.parse::<f32>().map_err(|_| format!("Invalid {field}"))?;
                if !val.is_finite()
                    || self
                        .mapped
                        .insert(field.into(), val)
                        .is_some_and(|prev| prev != val)
                {
                    return Err(format!("Invalid or conflicting {field}"));
                }
            }
            _ => {
                self.report.insert(field.to_owned());
            }
        }
        Ok(())
    }
}
fn parse(xml: &str) -> Result<Settings> {
    parse_packet(xml, None).map(|p| p.0)
}
#[test]
fn migration_and_export_reject_multiple_subjects() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"><rdf:Description rdf:about="" crs:Exposure2012="0.5"/><rdf:Description rdf:about="other" crs:Contrast2012="10"/></rdf:RDF>"#;
    assert!(parse(xml).is_err());
    assert!(export::merge_develop(xml, &Recipe::default()).is_err());
    let same = xml.replace("rdf:about=\"other\"", "rdf:about=\"\"");
    assert!(parse(&same).is_ok());
    assert!(export::merge_develop(&same, &Recipe::default()).is_ok());
    let named = xml.replace("rdf:about=\"\"", "rdf:about=\"other\"");
    let merged = export::merge_develop(&named, &Recipe::default()).unwrap();
    let parsed = roxmltree::Document::parse(&merged).unwrap();
    assert!(parsed.descendants().filter(|n| crate::xmp::photo_description(*n))
        .all(|n| n.attribute(("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "about")) == Some("other")));
}
fn already_applied(value: &str) -> bool {
    let value = value.trim();
    value.eq_ignore_ascii_case("true") || value == "1"
}
fn parse_packet(xml: &str, photo: Option<&Path>) -> Result<(Settings, Vec<String>)> {
    let xml = xml.trim_matches(['\0', '\u{feff}']);
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .map_err(err)?;
    if !crate::xmp::unambiguous_subject(&doc) {
        return Err("Ambiguous XMP RDF subjects".into());
    }
    let mut settings = Settings::default();
    let mut applied = false;
    // Keep the scope of imported settings identical to the exporter: RDF
    // descriptions inside structured metadata do not describe the photo.
    for node in doc.descendants().filter(|n| export::global(*n)) {
        let mut take = |field: &str, v: &str| -> Result<()> {
            if field == "AlreadyApplied" && already_applied(v) {
                applied = true;
            }
            settings.accept(field, v)
        };
        for a in node.attributes().filter(|a| a.namespace() == Some(CRS)) {
            take(a.name(), a.value())?;
        }
        for child in node
            .children()
            .filter(|n| n.tag_name().namespace() == Some(CRS))
        {
            if !controls::CURVES.contains(&child.tag_name().name()) && !gradients::container(child)
            {
                take(child.tag_name().name(), child.text().unwrap_or(""))?;
            }
        }
        const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
        for child in node
            .children()
            .filter(|n| n.tag_name().namespace() == Some(CRS))
        {
            if gradients::container(child) {
                settings.gradients.read(child, &mut settings.report);
                continue;
            }
            let Some(i) = controls::CURVES
                .iter()
                .position(|&s| s == child.tag_name().name())
            else {
                continue;
            };
            let points = child
                .children()
                .filter(|s| s.has_tag_name((RDF, "Seq")))
                .flat_map(|s| s.children())
                .filter(|n| n.has_tag_name((RDF, "li")))
                .take(257)
                .map(|p| {
                    let (x, y) = p.text()?.split_once(',')?;
                    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                })
                .collect::<Option<Vec<_>>>();
            let knots = points
                .and_then(|p| controls::knots(&p))
                .ok_or_else(|| format!("Invalid {}", controls::CURVES[i]))?;
            if settings.curves[i]
                .replace(knots)
                .is_some_and(|prev| prev != knots)
            {
                return Err("Conflicting point curves".into());
            }
        }
    }
    if applied {
        settings.camera = Default::default();
        settings.mapped.clear();
        settings.curves = Default::default();
        settings.gradients = Default::default();
        settings
            .report
            .insert("Already rendered · double application prevented".into());
    }
    export::restore(&doc, xml, &mut settings)?;
    settings.recipe()?;
    let details = photo
        .map(|path| diagnostics::describe(&doc, path))
        .unwrap_or_default();
    Ok((settings, details))
}
#[derive(PartialEq)]
struct Candidate {
    stamp: Stamp,
    identity: metadata::PhotoId,
    data: Settings,
    source: &'static str,
    diagnostics: Vec<String>,
}
fn inspect(path: &Path, cache: &mut HashMap<PathBuf, metadata::Stems>) -> Result<Candidate> {
    let s = stamp(path)?;
    let (source, xml) = if let Some(xml) = metadata::migration_sidecar(path, cache)? {
        ("Sidecar", xml)
    } else if let Some(xml) = xmp::embedded_packet(path) {
        (
            "Embedded",
            std::str::from_utf8(&xml).map_err(err)?.to_owned(),
        )
    } else {
        return Err("No readable XMP packet".into());
    };
    let (mut data, diagnostics) = parse_packet(&xml, Some(path))?;
    data.camera.resolve(path, &mut data.report);
    data.gradients
        .resolve(path, &mut data.camera, &mut data.report);
    data.recipe()?;
    Ok(Candidate {
        stamp: s,
        identity: super::file_id(path)?,
        data,
        source,
        diagnostics,
    })
}
#[cfg(test)]
pub(crate) fn fixture_recipe(path: &Path) -> Result<Recipe> {
    inspect(path, &mut HashMap::new())?.data.recipe()
}
struct CopyCandidate {
    candidate: Candidate,
    master: Recipe,
    identity: metadata::PhotoId,
    copies: super::versions::ImportCopies,
}
struct Row {
    path: PathBuf,
    candidate: Option<Candidate>,
    summary: String,
    copy: Option<CopyCandidate>,
    selected: bool,
    undo: Option<i64>,
}
fn existing(db: &rusqlite::Connection, p: &Path) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM recipes WHERE path=?1)",
        [catalog::key(p)],
        |r| r.get(0),
    )
    .map_err(err)
}
fn scan(paths: Vec<PathBuf>) -> Result<Vec<Row>> {
    scan_db(paths, &desk::db()?)
}
fn scan_db(paths: Vec<PathBuf>, db: &rusqlite::Connection) -> Result<Vec<Row>> {
    let mut cache = HashMap::new();
    let journal = rollback::available(db)?;
    paths
        .into_iter()
        .map(|path| {
            let mut candidate = None;
            let mut copy = None;
            let undo = if journal {
                rollback::ticket(db, &path)?
            } else {
                None
            };
            let protected = existing(db, &path)?;
            let mut summary = match inspect(&path, &mut cache) {
                Err(e) => e,
                Ok(c) => {
                    let mut lines = vec![c.source.to_owned()];
                    lines.extend(c.data.camera.summary.iter().cloned());
                    lines.extend(c.diagnostics.iter().cloned());
                    for (i, curve) in c.data.curves.iter().enumerate() {
                        if let Some(values) = curve {
                            lines.push(format!(
                                "{} · estimated offsets {values:?}",
                                controls::CURVES[i]
                            ));
                        }
                    }
                    if c.data.exact.is_none()
                        && c.data.mapped.is_empty()
                        && c.data.curves.iter().all(Option::is_none)
                        && c.data.camera.summary.is_empty()
                        && c.data.gradients.ready.is_empty()
                    {
                        lines.push("No transferable edits".into())
                    } else if !c.data.mapped.is_empty() {
                        lines.push(
                            c.data
                                .mapped
                                .iter()
                                .map(|(k, v)| format!("{k} {v}"))
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    }
                    if !c.data.report.is_empty() {
                        lines.push(format!(
                            "Left out — {}",
                            c.data.report.iter().cloned().collect::<Vec<_>>().join(", ")
                        ));
                    }
                    let recipe = c.data.recipe()?;
                    if protected {
                        let master = super::load(db, &path, c.stamp)?;
                        let copies = super::versions::import_snapshot(db, &path, c.stamp)?;
                        if recipe != master
                            && (c.data.exact.is_some()
                                || !c.data.mapped.is_empty()
                                || c.data.curves.iter().any(Option::is_some)
                                || !c.data.camera.summary.is_empty()
                                || !c.data.gradients.ready.is_empty())
                            && !copies.contains(&recipe)
                        {
                            if let Some(copy_name) = copies.next_name() {
                                lines.push(format!("Available as new copy: {copy_name}"));
                                copy = Some(CopyCandidate {
                                    identity: super::file_id(&path)?,
                                    master,
                                    copies,
                                    candidate: c,
                                });
                            } else {
                                lines.push("No free named-copy slot".into());
                            }
                        }
                    } else if c.data.exact.is_some() || recipe != Recipe::default() {
                        candidate = Some(c);
                    }
                    lines.join(" · ")
                }
            };
            if protected {
                summary.insert_str(
                    0,
                    if undo.is_some() {
                        "Imported · undo available · "
                    } else {
                        "Protected existing catalog entry · "
                    },
                );
            }
            Ok(Row {
                path,
                candidate,
                summary,
                copy,
                selected: false,
                undo,
            })
        })
        .collect()
}
fn apply(rows: &[Row]) -> Result<usize> {
    apply_db(rows, &mut desk::db()?)
}
fn apply_db(rows: &[Row], db: &mut rusqlite::Connection) -> Result<usize> {
    let mut cache = HashMap::new();
    let selected = rows.iter().filter(|r| r.selected).collect::<Vec<_>>();
    for row in &selected {
        let current = inspect(&row.path, &mut cache)?;
        if row.candidate.as_ref() != Some(&current) {
            return Err(format!("Source changed · {}. Scan again.", name(&row.path)));
        }
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
    rollback::prepare(&tx)?;
    let mut directory_cache = HashMap::new();
    let mut directory_versions = HashMap::new();
    for row in &selected {
        if existing(&tx, &row.path)? {
            return Err("Catalog changed. Scan again.".into());
        }
        let c = row.candidate.as_ref().ok_or("Missing recipe")?;
        // Reuse directory inventories only while the directory timestamp is stable.
        // Sidecar contents are still read for every photo.
        let dir = row.path.parent().ok_or("Missing parent")?;
        let modified = std::fs::metadata(dir).map_err(err)?.modified().map_err(err)?;
        if directory_versions.insert(dir.to_owned(), modified).is_some_and(|old| old != modified) {
            directory_cache.remove(dir);
        }
        if inspect(&row.path, &mut directory_cache)? != *c {
            return Err(format!("Source changed · {}. Scan again.", name(&row.path)));
        }
        persist(&tx, &row.path, c.stamp, c.data.recipe()?)?;
        rollback::track(&tx, &row.path)?;
    }
    tx.commit().map_err(err)?;
    Ok(selected.len())
}
fn apply_copies(rows: &[Row], db: &mut rusqlite::Connection) -> Result<usize> {
    let selected = rows.iter().filter(|r| r.selected).collect::<Vec<_>>();
    let mut cache = HashMap::new();
    for row in &selected {
        let copy = row.copy.as_ref().ok_or("Missing reviewed copy")?;
        if inspect(&row.path, &mut cache)? != copy.candidate
            || super::file_id(&row.path)? != copy.identity
        {
            return Err(format!("Source changed · {}. Scan again.", name(&row.path)));
        }
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    for row in &selected {
        let copy = row.copy.as_ref().ok_or("Missing reviewed copy")?;
        if !existing(&tx, &row.path)?
            || super::file_id(&row.path)? != copy.identity
            || stamp(&row.path)? != copy.candidate.stamp
            || super::load(&tx, &row.path, copy.candidate.stamp)? != copy.master
        {
            return Err("Photo or master edit changed. Scan again.".into());
        }
        // Re-read the sidecar after obtaining the writer lock as well.
        if inspect(&row.path, &mut HashMap::new())? != copy.candidate {
            return Err("XMP changed. Scan again.".into());
        }
        super::versions::import_copy(
            &tx,
            &row.path,
            copy.candidate.stamp,
            &copy.copies,
            copy.candidate.data.recipe()?,
        )?;
    }
    tx.commit().map_err(err)?;
    Ok(selected.len())
}
enum Done {
    Scan(Vec<Row>),
    Changed(String, Result<Vec<Row>>),
    Saved(Vec<Row>, Result<()>),
}
impl Row {
    fn partial(&self) -> bool {
        self.candidate
            .as_ref()
            .or_else(|| self.copy.as_ref().map(|c| &c.candidate))
            .is_some_and(|c| !c.data.report.is_empty())
    }
    fn fits(&self, filter: u8) -> bool {
        match filter {
            1 => self.candidate.is_some() && !self.partial(),
            2 => self.candidate.is_some() && self.partial(),
            3 => self.candidate.is_none() && self.undo.is_none() && self.copy.is_none(),
            4 => self.undo.is_some(),
            5 => self.copy.is_some(),
            _ => true,
        }
    }
}
#[derive(Default)]
pub(crate) struct Dialog {
    pub visible: bool,
    rows: Vec<Row>,
    job: Option<thread::JoinHandle<Result<Done>>>,
    status: String,
    filter: u8,
    confirm: bool,
    detail: Option<usize>,
}
impl Dialog {
    pub fn open(&mut self, paths: Vec<PathBuf>, _: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        *self = Self {
            visible: true,
            status: format!("Checking {} photos…", paths.len()),
            ..Default::default()
        };
        self.job = Some(thread::spawn(move || scan(paths).map(Done::Scan)));
    }
    fn save_report(&mut self, path: PathBuf) {
        // Move the report to the writer so large selections don't require a second copy.
        let rows = std::mem::take(&mut self.rows);
        self.status = "Saving report…".into();
        self.job = Some(thread::spawn(move || {
            use std::io::Write;
            let result = (|| -> std::io::Result<()> {
                let mut out = std::io::BufWriter::new(std::fs::File::create_new(path)?);
                for r in &rows {
                    writeln!(out, "{}\n{}\n", r.path.display(), r.summary)?;
                }
                out.flush()
            })();
            Ok(Done::Saved(rows, result.map_err(err)))
        }));
    }
    fn commit(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        let undo = self.filter == 4;
        let copies = self.filter == 5;
        self.status = "Rechecking originals and catalog…".into();
        self.confirm = false;
        self.detail = None;
        self.job = Some(thread::spawn(move || {
            let result = if undo {
                let req = rows
                    .iter()
                    .filter(|r| r.selected)
                    .filter_map(|r| Some((r.path.clone(), r.undo?)))
                    .collect::<Vec<_>>();
                desk::db()
                    .and_then(|mut db| rollback::revert(&mut db, &req))
                    .map(|n| format!("Undid {n} unchanged imports"))
            } else if copies {
                desk::db()
                    .and_then(|mut db| apply_copies(&rows, &mut db))
                    .map(|n| format!("Imported {n} new named copies"))
            } else {
                apply(&rows).map(|n| format!("Imported {n} edits into the catalog"))
            };
            let status = match result {
                Ok(msg) => msg,
                Err(e) => return Ok(Done::Saved(rows, Err(e))),
            };
            Ok(Done::Changed(
                status,
                scan(rows.into_iter().map(|r| r.path).collect()),
            ))
        }));
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        let mut changed = false;
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            match self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Worker stopped".into()))
            {
                Ok(Done::Scan(rows)) => {
                    self.status = format!("{} photos checked", rows.len());
                    self.rows = rows;
                }
                Ok(Done::Changed(msg, rows)) => {
                    changed = true;
                    self.filter = 0;
                    self.status = msg;
                    match rows {
                        Ok(v) => self.rows = v,
                        Err(e) => self
                            .status
                            .push_str(&format!(" · Refresh failed, reopen report. {e}")),
                    }
                }
                Ok(Done::Saved(rows, result)) => {
                    self.rows = rows;
                    self.status = result
                        .map(|_| "Report saved".to_owned())
                        .unwrap_or_else(|e| e);
                }
                Err(e) => self.status = e,
            }
        }
        let modal=egui::Modal::new("migration".into()).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-70.).clamp(280.,930.));
            ui.heading("Adobe Migration Report");
            ui.label("Translations are approximate. Original photos and XMP stay untouched. Existing FastBridge edits are protected.");
            ui.add(egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);
            if self.job.is_some(){
                ui.spinner();ctx.request_repaint_after(std::time::Duration::from_millis(100));
                if ctx.input(|i|i.viewport().close_requested()){ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);}
                return
            }
            if self.confirm{
                let n=self.rows.iter().filter(|r|r.selected).count();
                let partial=self.rows.iter().filter(|r|r.selected&&r.partial()).count();
                ui.separator();
                if self.filter==4{ui.strong(format!("Remove {n} imported recipes from the catalog?"));
                    ui.label("Only unchanged imports can be removed. Later edits and other catalog data stay intact.");
                }else{ui.strong(if self.filter==5 {format!("Create {n} new named copies?")} else {format!("Add {n} recipes to the catalog?")});
                    if partial>0{ui.colored_label(egui::Color32::from_rgb(223,144,63),format!("{partial} include omitted fields. Review the report before continuing."));}
                }
                let selected=self.rows.iter().filter(|r|r.selected).collect::<Vec<_>>();
                egui::ScrollArea::vertical().id_salt("migration_review").max_height(ctx.screen_rect().height()*0.32).show_rows(ui,20.,n,|ui,range|{
                    for r in &selected[range]{let title=if self.filter==5 {format!("{} → {}",r.path.display(),r.copy.as_ref().and_then(|c|c.copies.next_name()).unwrap_or_default())}else{r.path.display().to_string()}; ui.add(egui::Label::new(title).truncate()).on_hover_text(&r.summary);}
                });
                ui.horizontal(|ui|{
                    if ui.button("Back").clicked(){self.confirm=false}
                    if ui.button(if self.filter==4{"Confirm undo"}else{"Confirm import"}).clicked(){self.commit()}
                });
                return
            }
            ui.horizontal_wrapped(|ui|{
                for (id,title) in ["All","Mapped","Partial","Unavailable","Undo imports","New copies"].iter().enumerate(){
                    let id=id as u8;
                    let count=self.rows.iter().filter(|r|r.fits(id)).count();
                    if ui.selectable_label(self.filter==id,format!("{title}  {count}")).clicked()&&self.filter!=id{
                        self.filter=id; self.detail=None;
                        for r in &mut self.rows{r.selected=false;}
                    }
                }
            });
            let undo=self.filter==4;
            if undo{ui.small("Select only imported edits you want to remove. Later changes disable undo.");}
            else if self.filter==5 {ui.small("Create a named copy from external XMP; the master edit and existing copies stay intact. Review Details first.");}
            else{ui.small("Partial includes unsupported fields. Point curves use nine knots. Choose Details to inspect a file.");}
            let indices=self.rows.iter().enumerate().filter_map(|(i,r)|r.fits(self.filter).then_some(i)).collect::<Vec<_>>();
            ui.horizontal_wrapped(|ui|{
                if ui.button(if undo{"Select unchanged imports"}else if self.filter==5{"Select new copies"}else if self.filter==2{"Select partial edits"}else{"Select mapped edits"}).clicked(){
                    for &i in &indices{
                        let r=&mut self.rows[i];
                        r.selected=if undo{r.undo.is_some()}else if self.filter==5{r.copy.is_some()}else{r.candidate.is_some()&&(self.filter==2||!r.partial())}
                    }
                }
                if ui.button("None").clicked(){for r in &mut self.rows{r.selected=false;}}
                if ui.button("Save full report…").clicked()&&let Some(file)=rfd::FileDialog::new().set_file_name("Adobe-migration.txt").save_file(){self.save_report(file);}
            });
            if self.job.is_some(){ctx.request_repaint();return;}
            let height=ctx.screen_rect().height();
            egui::ScrollArea::vertical().id_salt(("report",self.filter)).max_height((height*0.49-if self.detail.is_some(){130.}else{0.}).max(85.)).show_rows(ui,49.,indices.len(),|ui,range|{
                for &i in &indices[range]{
                    let row=&mut self.rows[i];
                    let label=if self.filter==5 {if row.partial(){"Partial copy"}else{"New copy"}}else if row.partial(){"Partial"}else if row.candidate.is_some(){"Mapped"}else if row.undo.is_some(){"Imported"}else{"Skipped"};
                    ui.push_id(i,|ui|{
                        ui.horizontal(|ui|{
                            if ui.small_button(if self.detail==Some(i){"Hide"}else{"Details"}).clicked(){self.detail=if self.detail==Some(i){None}else{Some(i)}}
                            ui.small(label);
                            ui.add_enabled(if undo{row.undo.is_some()}else if self.filter==5{row.copy.is_some()}else{row.candidate.is_some()},egui::Checkbox::new(&mut row.selected,name(&row.path))).on_hover_text(row.path.display().to_string());
                        });
                        ui.add(egui::Label::new(&row.summary).truncate()).on_hover_text(&row.summary);
                    });
                }
            });
            if let Some(i)=self.detail && let Some(row)=self.rows.get(i){
                ui.separator();
                egui::ScrollArea::vertical().id_salt(("detail",i)).max_height(105.).show(ui,|ui|{
                    ui.strong(row.path.display().to_string());
                    for line in row.summary.split(" · "){ui.label(line);}
                });
            }
            let n=self.rows.iter().filter(|r|r.selected).count();
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                let title=if undo{format!("Review undo for {n} photos…")}else{format!("Review {n} imports…")};
                if ui.add_enabled(n>0,egui::Button::new(title)).clicked(){self.confirm=true}
                if ui.button("Close").clicked(){self.visible=false;}
            });
        });
        if self.job.is_none() && (!self.visible || modal.should_close()) {
            *self = Default::default();
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn packet(fields: &str, nodes: &str) -> String {
        format!(
            r#"<rdf:Description xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:c="{CRS}" {fields}>{nodes}</rdf:Description>"#
        )
    }
    #[test]
    fn ignores_local_adjustments() {
        let c=parse(&packet("c:Exposure2012='+1.25' c:CameraProfile='Adobe Color'","<c:MaskGroupBasedCorrections><rdf:Description c:Exposure2012='-3'/></c:MaskGroupBasedCorrections><c:Vibrance>20</c:Vibrance>")).unwrap();
        let r = c.recipe().unwrap();
        assert_eq!((r.exposure, r.vibrance), (1.25, 20.));
        assert_eq!(c.report.len(), 2);
    }
    #[test]
    fn channel_curves_and_global_controls() {
        let nodes = "<c:ToneCurvePV2012Blue><rdf:Seq><rdf:li>0, 0</rdf:li><rdf:li>128, 180</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></c:ToneCurvePV2012Blue>";
        let c = parse(&packet(
            "c:Dehaze='12' c:ColorGradeMidtoneHue='300' c:SaturationAdjustmentBlue='-15'",
            nodes,
        ))
        .unwrap();
        let r = serde_json::to_value(c.recipe().unwrap().advanced).unwrap();
        assert_eq!(r["effects"][2], 12);
        assert_eq!(r["mixer"][5][1], -15);
        assert_eq!(r["grade"][1][0], 300);
        assert_eq!(r["curves"][3][4], 52);
        assert!(parse(&packet("", &nodes.replace("128, 180", "0, 180"))).is_err());
        assert_eq!(
            parse(&packet("c:AlreadyApplied='True'", nodes))
                .unwrap()
                .recipe()
                .unwrap(),
            Recipe::default()
        );
        assert!(parse(&packet("c:Dehaze='NaN'", "")).is_err());
    }
    #[test]
    fn native_xmp_readback_from_real_photos() {
        let Some(root) = std::env::var_os("FASTBRIDGE_XMP_READBACK") else {
            return;
        };
        let files = std::fs::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| crate::decode::raw(p))
            .collect::<Vec<_>>();
        assert!(!files.is_empty(), "No RAW fixture photos found");
        let mut cache = HashMap::new();
        for path in files {
            let candidate =
                inspect(&path, &mut cache).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(
                candidate.data.exact.is_some(),
                "{} missing exact recipe",
                path.display()
            );
            assert_eq!(
                candidate.data.recipe().unwrap().exposure,
                0.75,
                "{}",
                path.display()
            );
        }
    }
    #[test]
    fn migration_roundtrip() {
        let Some(root) = std::env::var_os("GRAINSTRIDE_MIGRATION_TEST") else {
            return;
        };
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)")
            .unwrap();
        let files = std::fs::read_dir(root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| crate::decode::raw(p))
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 45);
        let mut rows = scan_db(files.clone(), &db).unwrap();
        for r in &mut rows {
            r.selected = r.candidate.is_some();
            assert_eq!(
                r.selected,
                !name(&r.path).contains("Neutral"),
                "{} {}",
                name(&r.path),
                r.summary
            );
        }
        assert_eq!(apply_db(&rows, &mut db).unwrap(), 40);
        assert!(apply_db(&rows, &mut db).is_err());
        let after = scan_db(files.clone(), &db).unwrap();
        assert!(after.iter().all(|r| r.candidate.is_none()));
        let receipts = after
            .iter()
            .filter_map(|r| Some((r.path.clone(), r.undo?)))
            .collect::<Vec<_>>();
        assert_eq!(receipts.len(), 40);
        assert_eq!(rollback::revert(&mut db, &receipts).unwrap(), 40);
        assert_eq!(
            scan_db(files, &db)
                .unwrap()
                .iter()
                .filter(|r| r.candidate.is_some())
                .count(),
            40
        );
        assert_eq!(apply_db(&rows, &mut db).unwrap(), 40);
        assert!(rollback::revert(&mut db, &receipts).is_err());
    }
    #[test]
    fn generate_lightroom_reopen_fixture() {
        let Some(root) = std::env::var_os("FASTBRIDGE_LIGHTROOM_REOPEN") else { return; };
        let photo = PathBuf::from(root).join("pick.NEF");
        let input = std::fs::read_to_string(photo.with_extension("xmp")).unwrap();
        let candidate = inspect(&photo, &mut HashMap::new()).unwrap();
        assert!(candidate.data.exact.is_none());
        let mut recipe = candidate.data.recipe().unwrap();
        assert!(controls::apply(&mut recipe.advanced, "HueAdjustmentBlue", -25.));
        assert!(controls::apply(&mut recipe.advanced, "ColorGradeMidtoneHue", 210.));
        assert!(controls::apply(&mut recipe.advanced, "ColorGradeMidtoneSat", 40.));
        recipe.sharpening = 55.;
        let output = export::merge_develop_for_photo(&input, &recipe, &photo).unwrap();
        let mut readback = parse_packet(&output, Some(&photo)).unwrap().0;
        assert_eq!(readback.exact, Some(recipe.clone()));
        readback.exact = None;
        let r = readback.recipe().unwrap();
        let a = serde_json::to_value(&r.advanced).unwrap();
        assert_eq!((a["mixer"][5][0].as_i64(), a["grade"][1][0].as_i64(), a["grade"][1][1].as_i64()), (Some(-25), Some(210), Some(40)));
        assert_eq!(r.sharpening, 55.);
        assert_eq!(crate::xmp::parse(&input).unwrap(), crate::xmp::parse(&output).unwrap());
        let dest = PathBuf::from(std::env::var_os("FASTBRIDGE_LIGHTROOM_REOPEN_OUTPUT").unwrap());
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(dest).unwrap().write_all(output.as_bytes()).unwrap();
    }
    #[test]
    fn genuine_lightroom_color_and_detail_round_trip() {
        let Some(root) = std::env::var_os("FASTBRIDGE_LIGHTROOM_FIXTURE") else { return; };
        let photo = PathBuf::from(root).join("pick.NEF");
        let xml = std::fs::read_to_string(photo.with_extension("xmp")).unwrap();
        let candidate = inspect(&photo, &mut HashMap::new()).unwrap();
        assert!(candidate.data.exact.is_none(), "fixture must be Adobe-only");
        let recipe = candidate.data.recipe().unwrap();
        let advanced = serde_json::to_value(&recipe.advanced).unwrap();
        assert_eq!(advanced["mixer"][5][0], -40);
        assert_eq!(advanced["grade"][1][0], 312);
        assert_eq!(advanced["grade"][1][1], 62);
        assert_eq!((recipe.sharpening, recipe.radius, recipe.detail, recipe.masking, recipe.chroma), (76., 1., 25., 0., 25.));
        let out = export::merge_develop_for_photo(&xml, &recipe, &photo).unwrap();
        let mut readback = parse_packet(&out, Some(&photo)).unwrap().0;
        assert_eq!(readback.exact, Some(recipe.clone()));
        readback.exact = None;
        let translated = readback.recipe().unwrap();
        let advanced = serde_json::to_value(&translated.advanced).unwrap();
        assert_eq!(advanced["mixer"][5][0], -40);
        assert_eq!(advanced["grade"][1][0], 312);
        assert_eq!(advanced["grade"][1][1], 62);
        assert_eq!((translated.sharpening, translated.radius, translated.detail, translated.masking, translated.chroma), (76., 1., 25., 0., 25.));
        assert_eq!(crate::xmp::parse(&xml).unwrap(), crate::xmp::parse(&out).unwrap());
    }
    #[test]
    fn native_neutral_reset_import_and_undo() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-neutral-reset-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let photo = dir.join("photo.nef");
        let sidecar = dir.join("photo.xmp");
        std::fs::copy("samples/Nikon D40X.NEF", &photo).unwrap();
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)").unwrap();

        // Adobe-only neutral values do not establish an explicit native reset.
        std::fs::write(&sidecar, packet("c:Exposure2012='0' c:UnknownSetting='1'", "")).unwrap();
        assert!(scan_db(vec![photo.clone()], &db).unwrap()[0].candidate.is_none());

        let xml = export::merge_develop(&packet("", ""), &Recipe::default()).unwrap();
        std::fs::write(&sidecar, &xml).unwrap();
        let mut rows = scan_db(vec![photo.clone()], &db).unwrap();
        assert!(rows[0].candidate.as_ref().unwrap().data.exact.is_some());
        rows[0].selected = true;
        std::fs::write(&sidecar, packet("c:Exposure2012='1'", "")).unwrap();
        assert!(apply_db(&rows, &mut db).is_err());
        assert!(!existing(&db, &photo).unwrap());
        std::fs::write(&sidecar, xml).unwrap();
        assert_eq!(apply_db(&rows, &mut db).unwrap(), 1);
        let (record, present) = super::super::record_with_presence(&db, &photo, stamp(&photo).unwrap()).unwrap();
        assert!(present);
        assert_eq!(record.recipe, Recipe::default());
        let ticket = rollback::ticket(&db, &photo).unwrap().unwrap();
        assert_eq!(rollback::revert(&mut db, &[(photo.clone(), ticket)]).unwrap(), 1);
        assert!(!existing(&db, &photo).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn reviewed_copy_rechecks_master_and_xmp_without_overwriting_master() {
        let dir = std::env::temp_dir().join(format!(
            "fastbridge-reviewed-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let photo = dir.join("photo.nef");
        let sidecar = dir.join("photo.xmp");
        std::fs::write(&photo, b"test raw").unwrap();
        std::fs::write(&sidecar, packet("c:Exposure2012='1'", "")).unwrap();
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT NOT NULL)").unwrap();
        let mut master = Recipe::default();
        master.exposure = -1.;
        persist(&db, &photo, stamp(&photo).unwrap(), master.clone()).unwrap();
        let mut rows = scan_db(vec![photo.clone()], &db).unwrap();
        assert!(rows[0].copy.is_some());
        rows[0].selected = true;
        let mut changed_master = master.clone();
        changed_master.exposure = -2.;
        persist(&db, &photo, stamp(&photo).unwrap(), changed_master.clone()).unwrap();
        assert!(apply_copies(&rows, &mut db).is_err());
        assert_eq!(
            super::super::load(&db, &photo, stamp(&photo).unwrap()).unwrap(),
            changed_master
        );
        let mut rows = scan_db(vec![photo.clone()], &db).unwrap();
        rows[0].selected = true;
        std::fs::write(&sidecar, packet("c:Exposure2012='2'", "")).unwrap();
        assert!(apply_copies(&rows, &mut db).is_err());
        let mut rows = scan_db(vec![photo.clone()], &db).unwrap();
        rows[0].selected = true;
        assert_eq!(apply_copies(&rows, &mut db).unwrap(), 1);
        assert_eq!(
            super::super::load(&db, &photo, stamp(&photo).unwrap()).unwrap(),
            changed_master
        );
        let copies =
            super::super::versions::import_snapshot(&db, &photo, stamp(&photo).unwrap()).unwrap();
        assert!(
            copies.contains(
                &rows[0]
                    .copy
                    .as_ref()
                    .unwrap()
                    .candidate
                    .data
                    .recipe()
                    .unwrap()
            )
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skips_baked_and_invalid() {
        assert!(
            parse(&packet("c:AlreadyApplied='True' c:Exposure2012='2'", ""))
                .unwrap()
                .mapped
                .is_empty()
        );
        for v in ["NaN", "-6", "abc"] {
            assert!(parse(&packet(&format!("c:Exposure2012='{v}'"), "")).is_err());
        }
    }
}
