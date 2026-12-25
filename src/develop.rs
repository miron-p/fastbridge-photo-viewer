//! CPU reference renderer. Pixels remain linear through geometry and tone mapping.
pub(crate) mod batch;
mod identity;
pub(crate) use identity::{file_id, same_photo};
mod process;
pub(crate) mod versions;
use super::*;
use image::{ImageBuffer, Rgb};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::io::Write;
pub type Linear = ImageBuffer<Rgb<u16>, Vec<u16>>;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    // Missing in recipes from 0.8.3 and earlier. Preserve their original response.
    #[serde(default)]
    pub soft_tone: bool,
    #[serde(default)]
    pub display_chroma: bool,
    #[serde(default)]
    pub recover: bool,
    #[serde(default)]
    pub camera_colour: bool,
    /// Camera chart correction, signed Q12 residual from identity.
    pub calibration: [i16; 9],
    #[serde(default)]
    pub refined_detail: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub process18: bool,
    // Missing in existing recipes: preserve their original vignette rendering.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finish_process: bool,
    #[serde(default, skip_serializing_if = "advanced::neutral")]
    pub advanced: advanced::Advanced,
    pub temperature: f32,
    pub tint: f32,
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub vibrance: f32,
    pub saturation: f32,
    pub angle: f32,
    pub crop: [f32; 4],
    pub turns: u8,
    pub distortion: f32,
    pub ca_red: f32,
    pub ca_blue: f32,
    pub vignette: f32,
    pub horizontal: f32,
    pub vertical: f32,
    pub luminance: f32,
    pub chroma: f32,
    pub sharpening: f32,
    pub radius: f32,
    pub detail: f32,
    pub masking: f32,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            soft_tone: true,
            display_chroma: true,
            recover: false,
            camera_colour: true,
            calibration: [0; 9],
            refined_detail: true,
            process18: true,
            finish_process: true,
            advanced: Default::default(),
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            angle: 0.0,
            distortion: 0.0,
            ca_red: 0.0,
            ca_blue: 0.0,
            vignette: 0.0,
            horizontal: 0.0,
            vertical: 0.0,
            luminance: 0.0,
            chroma: 0.0,
            sharpening: 0.0,
            radius: 1.0,
            detail: 25.0,
            masking: 0.0,
            crop: [0.; 4],
            turns: 0,
        }
    }
}
pub(crate) type Stamp = (u64, u128);
pub(crate) mod migration;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finish_revisions: Option<u64>,
    // v9 bit zero describes the current recipe, bits 1..32 the saved revisions.
    // This distinguishes a missing group payload from an intentionally blank edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group_revisions: Option<u64>,
    version: u32,
    stamp: Stamp,
    recipe: Recipe,
    #[serde(default, deserialize_with = "history::restore")]
    history: Vec<Recipe>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable {
    grainstride: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grouped: Option<bool>,
    settings: Recipe,
}
const CURRENT_RECIPE: u32 = 10;
mod history;
pub(crate) use history::{stack_bytes, trim_live_history};
impl Recipe {
    fn preview_neutral(&self) -> bool {
        let mut r = self.clone();
        r.finish_process = true;
        r == Self::default()
    }
    pub(crate) fn storage_version(&self) -> u32 {
        if self.finish_process {
            10
        } else if advanced::uses_groups(&self.advanced) {
            9
        } else if self.advanced.has_source_paths() {
            8
        } else {
            7
        }
    }
    pub(crate) fn validate(self) -> Result<Self> {
        self.check_ranges()?;
        Ok(self)
    }
    pub(crate) fn check_ranges(&self) -> Result<()> {
        let valid = [
            self.distortion,
            self.ca_red,
            self.ca_blue,
            self.vignette,
            self.horizontal,
            self.vertical,
            self.temperature,
            self.tint,
            self.contrast,
            self.shadows,
            self.highlights,
            self.whites,
            self.blacks,
            self.saturation,
            self.vibrance,
        ]
        .iter()
        .all(|v| (-100.0..=100.0).contains(v))
            && [self.luminance, self.chroma, self.detail, self.masking]
                .iter()
                .all(|v| (0.0..=100.0).contains(v))
            && (0.0..=150.).contains(&self.sharpening)
            && (0.5..=3.0).contains(&self.radius)
            && (-5.0..=5.0).contains(&self.exposure)
            && (-45.0..=45.0).contains(&self.angle)
            && self.turns < 4
            && self.crop.iter().all(|v| (0.0..=0.99).contains(v))
            && self.crop[0] + self.crop[2] <= 0.99
            && self.crop[1] + self.crop[3] <= 0.99;
        if valid
            && self.calibration.iter().all(|v| (-8192..=8192).contains(v))
            && advanced::valid(&self.advanced)
        {
            Ok(())
        } else {
            Err("Settings are outside the supported ranges".into())
        }
    }
    pub(crate) fn merge(mut self, from: Recipe, groups: [bool; 6]) -> Self {
        if groups[0] || groups[4] {
            self.process18 = from.process18;
        }
        if groups[0] {
            self.soft_tone = from.soft_tone;
            self.recover = from.recover;
            self.exposure = from.exposure;
            self.contrast = from.contrast;
            self.highlights = from.highlights;
            self.shadows = from.shadows;
            self.whites = from.whites;
            self.blacks = from.blacks;
        }
        if groups[1] {
            self.camera_colour = from.camera_colour;
            self.calibration = from.calibration;
            self.temperature = from.temperature;
            self.tint = from.tint;
            self.vibrance = from.vibrance;
            self.saturation = from.saturation;
            self.display_chroma = from.display_chroma;
        }
        if groups[2] {
            self.crop = from.crop;
            self.turns = from.turns;
            self.angle = from.angle;
            self.horizontal = from.horizontal;
            self.vertical = from.vertical;
        }
        if groups[3] {
            self.distortion = from.distortion;
            self.ca_red = from.ca_red;
            self.ca_blue = from.ca_blue;
            self.vignette = from.vignette;
        }
        if groups[5] {
            self.advanced = from.advanced;
            self.finish_process = from.finish_process;
        }
        if groups[4] {
            self.refined_detail = from.refined_detail;
            self.luminance = from.luminance;
            self.chroma = from.chroma;
            self.sharpening = from.sharpening;
            self.radius = from.radius;
            self.detail = from.detail;
            self.masking = from.masking;
        }
        self
    }
}
fn stamp(p: &Path) -> Result<Stamp> {
    let m = p.metadata().map_err(err)?;
    Ok((
        m.len(),
        m.modified()
            .map_err(err)?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos(),
    ))
}
fn record(db: &rusqlite::Connection, p: &Path, s: Stamp) -> Result<Record> {
    Ok(record_with_presence(db, p, s)?.0)
}
fn record_with_presence(db: &rusqlite::Connection, p: &Path, s: Stamp) -> Result<(Record, bool)> {
    let value: Option<String> = db
        .query_row(
            "SELECT v FROM recipes WHERE path=?",
            [catalog::key(p)],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    Ok((checked_record(value.as_deref(), p, s)?, value.is_some()))
}
fn checked_record(value: Option<&str>, p: &Path, s: Stamp) -> Result<Record> {
    let Some(v) = value else {
        return Ok(Record {
            version: 1,
            group_revisions: None,
            finish_revisions: None,
            stamp: s,
            recipe: Recipe::default(),
            history: vec![],
        });
    };
    let rec: Record = serde_json::from_str(v).map_err(|e| {
        format!(
            "Cannot read settings or masks for {}. Original settings retained. {e}",
            name(p)
        )
    })?;
    if !(1..=CURRENT_RECIPE).contains(&rec.version) || rec.stamp != s {
        return Err(format!(
            "Source or recipe changed for {}. Original settings retained.",
            name(p)
        ));
    }
    rec.check_groups()?;
    history::check_saved_size(&rec.history, v.len())?;
    rec.recipe.check_ranges()?;
    for r in &rec.history {
        r.check_ranges()?;
    }
    Ok(rec)
}
fn load(db: &rusqlite::Connection, p: &Path, s: Stamp) -> Result<Recipe> {
    Ok(record(db, p, s)?.recipe)
}
pub(crate) fn saved_recipe(path: &Path) -> Result<Recipe> {
    load(&desk::db()?, path, stamp(path)?)
}
pub(crate) fn saved_recipe_if_present(path: &Path) -> Result<Option<Recipe>> {
    let db = desk::db()?;
    let value: Option<String> = db.query_row(
        "SELECT v FROM recipes WHERE path=?", [catalog::key(path)], |r| r.get(0),
    ).optional().map_err(err)?;
    match value {
        None => Ok(None),
        Some(v) => Ok(Some(checked_record(Some(&v), path, stamp(path)?)?.recipe)),
    }
}
fn persist_draft(
    db: &rusqlite::Connection,
    p: &Path,
    s: Stamp,
    photo_id: crate::metadata::PhotoId,
    initial: &Recipe,
    initial_exists: bool,
    recipe: &Recipe,
) -> Result<()> {
    let (current, exists) = record_with_presence(db, p, s)?;
    if file_id(p)? != photo_id || current.recipe != *initial || exists != initial_exists {
        return Err(format!(
            "{} changed elsewhere. Save your settings to a file before reopening.",
            name(p)
        ));
    }
    persist(db, p, s, recipe.clone())
}
#[test]
fn editor_cannot_replace_a_newer_saved_edit() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        .unwrap();
    let p = Path::new("README.md");
    let s = stamp(p).unwrap();
    let original = Recipe::default();
    let updated = Recipe {
        exposure: 0.25,
        ..Default::default()
    };
    let id = file_id(p).unwrap();
    persist_draft(&db, p, s, id, &original, false, &updated).unwrap();
    assert!(persist_draft(&db, p, s, id, &original, false, &original).is_err());
    assert_eq!(load(&db, p, s).unwrap().exposure, 0.25);
}
#[test]
fn stale_editor_cannot_replace_new_neutral_record() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)").unwrap();
    let p = Path::new("README.md");
    let s = stamp(p).unwrap();
    let id = file_id(p).unwrap();
    let initial = Recipe::default();
    persist(&db, p, s, initial.clone()).unwrap();
    let changed = Recipe { exposure: 1., ..initial.clone() };
    assert!(persist_draft(&db, p, s, id, &initial, false, &changed).is_err());
    assert_eq!(load(&db, p, s).unwrap(), initial);
}
#[test]
fn neutral_saved_record_remains_distinct_from_absent_record() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        .unwrap();
    let p = Path::new("README.md");
    let s = stamp(p).unwrap();
    let (fresh, exists) = record_with_presence(&db, p, s).unwrap();
    assert!(!exists);
    assert_eq!(fresh.recipe, Recipe::default());

    persist(&db, p, s, Recipe::default()).unwrap();
    let (saved, exists) = record_with_presence(&db, p, s).unwrap();
    assert!(exists);
    assert_eq!(saved.recipe, Recipe::default());
    assert!(saved.history.is_empty());
    let index = Edits::from_connection(&db).unwrap();
    assert_eq!(index.saved(p), Some(Recipe::default()));
    assert!(!index.contains(p));
    assert!(index.get(p).is_none());
    let profile = Recipe { exposure: 1., ..Default::default() };
    assert_eq!(recipe_or_initial(&fresh, false, || profile.clone()), profile);
    assert_eq!(recipe_or_initial(&saved, true, || panic!("saved recipe used profile")), Recipe::default());
    assert!(record_with_presence(&db, p, (s.0 + 1, s.1)).is_err());
}
#[test]
fn legacy_finish_process_survives_neutral_and_active_reopen() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)").unwrap();
    let p = Path::new("README.md");
    let s = stamp(p).unwrap();
    let mut json = serde_json::to_value(Recipe::default()).unwrap();
    json.as_object_mut().unwrap().remove("finish_process");
    let legacy: Recipe = serde_json::from_value(json).unwrap();
    assert!(!legacy.finish_process);
    let legacy_record = Record { version: 7, group_revisions: None, finish_revisions: None, stamp: s, recipe: legacy.clone(), history: vec![] };
    db.execute("INSERT INTO recipes VALUES(?,?)", rusqlite::params![catalog::key(p), serde_json::to_string(&legacy_record).unwrap()]).unwrap();
    let idx = Edits::from_connection(&db).unwrap();
    assert_eq!(idx.saved(p), Some(legacy.clone()));
    assert!(idx.get(p).is_none());
    let mut edit = load(&db, p, s).unwrap();
    edit.exposure = 0.5;
    persist(&db, p, s, edit.clone()).unwrap();
    assert_eq!(load(&db, p, s).unwrap(), edit);
    assert!(!edit.finish_process);
    let mut modern = edit.clone();
    modern.finish_process = true;
    persist(&db, p, s, modern.clone()).unwrap();
    let reopened = record(&db, p, s).unwrap();
    assert_eq!(reopened.version, 10);
    assert_eq!(reopened.recipe, modern);
    assert!(reopened.history.iter().any(|r| !r.finish_process));
    let mut damaged = serde_json::to_value(&reopened).unwrap();
    damaged["recipe"].as_object_mut().unwrap().remove("finish_process");
    db.execute("UPDATE recipes SET v=? WHERE path=?", rusqlite::params![damaged.to_string(), catalog::key(p)]).unwrap();
    assert!(record(&db, p, s).is_err());
    assert!(Edits::from_connection(&db).unwrap().saved(p).is_none());
}
fn persist(db: &rusqlite::Connection, p: &Path, s: Stamp, recipe: Recipe) -> Result<()> {
    if stamp(p)? != s {
        return Err("Source changed during editing".into());
    }
    let (mut rec, exists) = record_with_presence(db, p, s)?;
    if exists && recipe == rec.recipe {
        return Ok(());
    }
    if rec.recipe != Recipe::default() {
        rec.history.push(rec.recipe);
    }
    history::trim_saved(&mut rec.history)?;
    rec.recipe = recipe.validate()?;
    // All versions retained in history must be readable too.
    rec.version = rec
        .history
        .iter()
        .map(Recipe::storage_version)
        .fold(rec.recipe.storage_version(), u32::max);
    rec.group_revisions = rec.groups();
    rec.finish_revisions = rec.finishes();
    db.execute(
        "INSERT OR REPLACE INTO recipes VALUES(?,?)",
        rusqlite::params![catalog::key(p), serde_json::to_string(&rec).map_err(err)?],
    )
    .map_err(err)?;
    Ok(())
}
fn recipe_or_initial(rec: &Record, exists: bool, initial: impl FnOnce() -> Recipe) -> Recipe {
    if exists { rec.recipe.clone() } else { initial() }
}
fn sync_to(
    db: &rusqlite::Connection,
    files: &[PathBuf],
    r: Recipe,
    groups: [bool; 6],
) -> Result<()> {
    if !groups.contains(&true) {
        return Ok(());
    }
    for p in files {
        let s = stamp(p)?;
        let dest = load(db, p, s)?.merge(r.clone(), groups);
        persist(db, p, s, dest)?;
    }
    Ok(())
}

// Keep sensor-space masks and healing samples fixed. Only output-space
// margins and perspective axes follow the quarter turn.
fn quarter_turn(mut r: Recipe, clockwise: bool) -> Recipe {
    let [l, t, right, b] = r.crop;
    let (x, y) = (r.horizontal, r.vertical);
    if clockwise {
        r.turns = (r.turns + 1) % 4;
        r.crop = [b, l, t, right];
        (r.horizontal, r.vertical) = (-y, x);
    } else {
        r.turns = (r.turns + 3) % 4;
        r.crop = [t, right, b, l];
        (r.horizontal, r.vertical) = (y, -x);
    }
    r
}
pub(crate) fn rotate_selection(files: &[PathBuf], clockwise: bool, edits: &Edits) -> Result<()> {
    let mut db = desk::db()?;
    let tx = db.transaction().map_err(err)?;
    for path in files {
        let s = stamp(path)?;
        let (rec, exists) = record_with_presence(&tx, path, s)?;
        if edits.saved(path) != exists.then_some(rec.recipe.clone()) {
            return Err("Saved adjustments changed. Refresh before rotating.".into());
        }
        let r = recipe_or_initial(&rec, exists, || crate::profiles::initial(&tx, path).unwrap_or_default());
        persist(&tx, path, s, quarter_turn(r, clockwise))?;
    }
    tx.commit().map_err(err)
}

#[test]
fn rotate_keeps_crop_perspective_and_sensor_mask_registered() {
    let source = Linear::from_fn(160, 96, |x, y| {
        Rgb([(x * 311) as u16, (y * 410) as u16, ((x + y) * 215) as u16])
    });
    let mut r = Recipe {
        crop: [0.125, 0.25, 0.25, 0.125],
        horizontal: 25.,
        vertical: -10.,
        angle: 3.,
        ..Default::default()
    };
    advanced::migration::gradients(
        &mut r.advanced,
        &[advanced::migration::Gradient {
            color: None,
            components: Vec::new(),
            component_ratio: None,
            brush: None,
            points: [[0.1, 0.2], [0.8, 0.7]],
            axis: None,
            radial_angle: 0.,
            luminance: None,
            invert: false,
            feather: 100,
            hidden: false, amount: 100,
            exposure: 140,
            saturation: 0,
            light: [0; 5],
            name: None, correction_id: None, component_id: None, baseline: None,
        }],
    );
    let expected = image::imageops::rotate90(&render(&source, r.clone(), 256));
    let rotated = quarter_turn(r.clone(), true);
    assert_eq!(quarter_turn(rotated.clone(), false), r);
    let actual = render(&source, rotated, 256);
    assert_eq!(actual.dimensions(), expected.dimensions());
    let error = actual
        .as_raw()
        .iter()
        .zip(expected.as_raw())
        .map(|(&a, &b)| a.abs_diff(b))
        .max()
        .unwrap();
    assert!(error < 64, "Post-rotation sample error {error}");
}

mod index;
use index::Indexed;
type EditMap = std::collections::HashMap<Vec<u8>, (Stamp, Indexed)>;
#[derive(Clone, Default, PartialEq)]
pub struct Edits(Arc<EditMap>);
#[test]
fn paired_preview_prefers_jpeg_until_raw_is_edited() {
    let raw = PathBuf::from("samples/Nikon D40X.NEF");
    if !raw.is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("fastbridge-preview-pair-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let jpeg = dir.join("Nikon D40X.JPG");
    image::RgbImage::new(32, 16).save(&jpeg).unwrap();
    let mut store = speed::Store::new();
    store.enabled = false;
    store.pairs = Arc::new([(raw.clone(), jpeg.clone())].into());
    let token = Default::default();
    let (preview, origin) = store.read_with_origin(&raw, false, true, &token).unwrap();
    assert_eq!(origin, jpeg);
    let warm = store.cached_preview(&raw, &token).unwrap();
    assert!(Arc::ptr_eq(&warm.img, &preview.img));
    assert_eq!(preview.img.dimensions(), (32, 16));
    assert!(preview.dims.starts_with("JPEG preview"));
    assert!(
        !store
            .read(&jpeg, false, true, &token)
            .unwrap()
            .dims
            .starts_with("JPEG preview")
    );
    assert_ne!(
        store
            .read(&raw, true, false, &token)
            .unwrap()
            .img
            .dimensions(),
        (32, 16)
    );
    assert!(preview.thumb.is_some());
    let recipe = Recipe {
        exposure: 1.,
        ..Default::default()
    };
    store.edits = Edits(Arc::new(
        [(
            catalog::key(&raw).to_vec(),
            (stamp(&raw).unwrap(), recipe.into()),
        )]
        .into(),
    ));
    assert!(store.cached_preview(&raw, &token).is_none());
    let (adjusted, origin) = store.read_with_origin(&raw, false, false, &token).unwrap();
    let warm = store.cached_preview(&raw, &token).unwrap();
    assert!(Arc::ptr_eq(&warm.img, &adjusted.img));
    assert_eq!(origin, raw);
    assert!(adjusted.detail.starts_with("ADJUSTED"));
    store.edits = Default::default();
    std::fs::remove_file(jpeg).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_ne!(
        store
            .read(&raw, false, false, &token)
            .unwrap()
            .img
            .dimensions(),
        (32, 16)
    );
}
impl Edits {
    pub(crate) fn new() -> Result<Self> {
        let c = desk::db()?;
        Self::from_connection(&c)
    }
    fn from_connection(c: &rusqlite::Connection) -> Result<Self> {
        // History is validated on opening an edit. Avoid materializing up
        // to 32 old recipes per row just to show the current preview.
        #[derive(Deserialize)]
        struct Current {
            group_revisions: Option<u64>,
            finish_revisions: Option<u64>,
            version: u32,
            stamp: Stamp,
            recipe: Recipe,
        }
        let mut q = c.prepare("SELECT path,v FROM recipes").map_err(err)?;
        let mut rows = q.query([]).map_err(err)?;
        let mut map = std::collections::HashMap::new();
        while let Some(row) = rows.next().map_err(err)? {
            let v = row.get_ref(1).map_err(err)?.as_str().map_err(err)?;
            if let Ok(rec) = serde_json::from_str::<Current>(v)
                && (1..=CURRENT_RECIPE).contains(&rec.version)
                && history::matches_current(rec.version, rec.group_revisions, &rec.recipe)
                && history::matches_finish(rec.version, rec.finish_revisions, &rec.recipe)
                && rec.recipe.check_ranges().is_ok()
            {
                map.insert(row.get(0).map_err(err)?, (rec.stamp, rec.recipe.into()));
            }
        }
        Ok(Self(Arc::new(map)))
    }
    pub fn contains(&self, p: &Path) -> bool {
        self.0.get(catalog::key(p)).is_some_and(|(_, r)| !r.preview_neutral())
    }
    pub fn get(&self, p: &Path) -> Option<Recipe> {
        let (s, r) = self.0.get(catalog::key(p))?;
        (stamp(p).ok() == Some(*s) && !r.preview_neutral()).then(|| r.expand())
    }
    fn saved(&self, p: &Path) -> Option<Recipe> {
        let (s, r) = self.0.get(catalog::key(p))?;
        (stamp(p).ok() == Some(*s)).then(|| r.expand())
    }
}
impl Browser {
    // A single edit must not deserialize the entire catalog on the UI thread.
    pub fn update_saved(&mut self, changed: &[PathBuf]) {
        self.org.dirty = true;
        self.org.tag_revision = self.org.tag_revision.wrapping_add(1);
        self.extra.release_content_preview();
        let updates = (|| -> Result<Vec<_>> {
            let db = desk::db()?;
            changed
                .iter()
                .map(|p| {
                    let s = stamp(p)?;
                    let (rec, exists) = record_with_presence(&db, p, s)?;
                    Ok((catalog::key(p).to_vec(), s, exists.then_some(rec.recipe)))
                })
                .collect()
        })();
        let Ok(rows) = updates else {
            self.refresh_edits();
            return;
        };
        self.nav.tiles.edits = Default::default();
        let index = Arc::make_mut(&mut self.store.edits.0);
        for (key, s, r) in rows {
            if let Some(r) = r {
                index.insert(key, (s, r.into()));
            } else {
                index.remove(&key);
            }
        }
        self.nav.tiles.edits = self.store.edits.clone();
    }
    pub fn refresh_edits(&mut self) {
        self.org.dirty = true;
        self.org.tag_revision = self.org.tag_revision.wrapping_add(1);
        self.extra.release_content_preview();
        match Edits::new() {
            Ok(index) => {
                self.store.edits = index.clone();
                self.nav.tiles.edits = index;
            }
            Err(e) => self.desk.message = e,
        }
    }
    pub fn is_edited(&self, p: &Path) -> bool {
        self.store.edits.contains(p)
    }
    pub fn edits_changed(&mut self) {
        self.refresh_edits();
        self.nav.tiles.clear();
        self.ahead.cancel();
        self.store.clear(false);
        self.desk.compare = Default::default();
        self.select(self.selected);
        self.nav.ctx.request_repaint();
    }
    pub fn recipe_menu(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.paths.get(self.selected).cloned() else {
            return;
        };
        if ui
            .add_enabled(
                self.is_edited(&p),
                egui::Button::new("Copy Develop Settings"),
            )
            .clicked()
        {
            self.copied = self.store.edits.get(&p);
            ui.close_menu();
        }
        let paste = ui
            .add_enabled(
                self.copied.is_some(),
                egui::Button::new("Paste Develop Settings"),
            )
            .clicked();
        if ui.button("Undo last settings batch").clicked() {
            self.request_restore();
            ui.close_menu();
        }
        if paste {
            self.paste_plan = Some(Box::new(batch::Paste::new(
                self.copied.clone().unwrap(),
                self.selection(),
            )));
            ui.close_menu();
            return;
        }
        let reset = ui
            .button("Clear Develop Settings")
            .on_hover_text("Keeps earlier versions in the local catalog")
            .clicked();
        if reset {
            let recipe = Recipe::default();
            let selection = self.selection();
            let res = (|| -> Result<()> {
                let mut c = desk::db()?;
                let tx = c.transaction().map_err(err)?;
                sync_to(&tx, &selection, recipe, [true; 6])?;
                tx.commit().map_err(err)
            })();
            match res {
                Ok(()) => self.edits_changed(),
                Err(e) => self.desk.message = e,
            }
            ui.close_menu();
        }
    }
}

pub struct Histogram {
    pub(crate) bins: [[u32; 256]; 3],
    total: u32,
    low: u32,
    high: u32,
}
impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: [[0; 256]; 3],
            total: 0,
            low: 0,
            high: 0,
        }
    }
}
impl Histogram {
    pub fn clipped(&self) -> [bool; 2] {
        [self.low > 0, self.high > 0]
    }
    fn add(&mut self, c: [u8; 3]) {
        for (i, v) in c.into_iter().enumerate() {
            self.bins[i][v as usize] += 1;
        }
        self.total += 1;
        self.low += u32::from(c.contains(&0));
        self.high += u32::from(c.contains(&255));
    }
    pub fn ui(&self, ui: &mut egui::Ui) {
        self.draw(ui, 92.);
        if self.total > 0 {
            let [low, high] = self.clip_percentages();
            ui.small(format!(
                "Clipped    Shadows {low:.2}%     Highlights {high:.2}%"
            ));
        }
    }
    pub(crate) fn clip_percentages(&self) -> [f32; 2] {
        let k = 100. / self.total.max(1) as f32;
        [self.low as f32 * k, self.high as f32 * k]
    }
    pub(crate) fn draw(&self, ui: &mut egui::Ui, height: f32) {
        let (r, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::hover(),
        );
        let painter = ui.painter_at(r);
        let dark = ui.visuals().dark_mode;
        painter.rect_filled(r, 2., crate::bg());
        for k in 1..4 {
            painter.vline(
                r.left() + r.width() * k as f32 / 4.,
                r.y_range(),
                egui::Stroke::new(1_f32, crate::fg().gamma_multiply(0.17)),
            );
        }
        let max = self
            .bins
            .iter()
            .flat_map(|b| &b[1..255])
            .max()
            .copied()
            .unwrap_or(1)
            .max(1) as f32;
        for (i, bins) in self.bins.iter().enumerate() {
            // Additive channels on a light surround would disappear into white.
            let color = if dark {
                [
                    C::from_rgb(181, 52, 54),
                    C::from_rgb(52, 164, 76),
                    C::from_rgb(54, 91, 201),
                ][i]
            } else {
                [
                    C::from_rgb(181, 24, 39),
                    C::from_rgb(0, 115, 58),
                    C::from_rgb(17, 72, 196),
                ][i]
            };
            let fill = C::from_rgba_unmultiplied(color.r(), color.g(), color.b(), if dark { 85 } else { 75 });
            // Connected triangles cover every subpixel between bins. A small
            // three-bin average removes isolated spikes without changing data.
            let mut mesh = egui::Mesh::default();
            let mut outline = Vec::with_capacity(256);
            for x in 0usize..256 {
                let left = bins[x.saturating_sub(1)] as f32;
                let right = bins[(x + 1).min(255)] as f32;
                let n = (left + 2. * bins[x] as f32 + right) / 4.;
                let height = (n / max).min(1.).sqrt() * r.height();
                let px = r.left() + x as f32 * r.width() / 255.;
                let top = egui::pos2(px, r.bottom() - height);
                outline.push(top);
                mesh.colored_vertex(top, fill);
                mesh.colored_vertex(egui::pos2(px, r.bottom()), fill);
                if x > 0 {
                    let j = (x * 2) as u32;
                    mesh.add_triangle(j - 2, j - 1, j);
                    mesh.add_triangle(j, j - 1, j + 1);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
            painter.add(egui::Shape::line(outline, egui::Stroke::new(1_f32, color.gamma_multiply(0.75))));
        }
    }
}
impl Browser {
    pub fn histogram(&mut self, ui: &mut egui::Ui) {
        let Some(p) = &self.photo else {
            ui.label("Waiting for preview…");
            return;
        };
        if self
            .hist_cache
            .as_ref()
            .is_none_or(|(g, e, _)| *g != self.generation || *e != self.ev)
        {
            let mut h = Histogram::default();
            let gain = 2f32.powf(self.ev / 2.2);
            for px in p.img.pixels().step_by((p.img.len() / 4 / 100000).max(1)) {
                h.add(std::array::from_fn(|i| (px[i] as f32 * gain).round() as u8));
            }
            self.hist_cache = Some((self.generation, self.ev, h));
        }
        ui.small("Preview   /   RGB");
        self.hist_cache.as_ref().unwrap().2.ui(ui);
    }
    pub fn raw_editor(&mut self, ctx: &egui::Context) {
        if self.focus_existing_develop(ctx) {
            return;
        }
        let Some(p) = self
            .paths
            .get(self.selected)
            .filter(|p| decode::supported(p))
        else {
            self.desk.message = "Select a supported photograph first".into();
            return;
        };
        let working_pick = if matches!(
            self.path_source,
            Some(crate::working_set::PathSource::WorkingSet)
        ) {
            let id = self
                .working_pick
                .as_ref()
                .filter(|(path, _)| path == p)
                .map(|(_, id)| id.clone());
            let mut candidates = self
                .working_set
                .picks()
                .iter()
                .filter(|pick| &pick.path == p);
            let pick = if let Some(id) = id {
                candidates
                    .find(|pick| pick.version.as_ref().map(|v| v.id.clone()) == id)
                    .cloned()
            } else {
                let matches: Vec<_> = candidates.collect();
                matches
                    .iter()
                    .find(|pick| pick.version.is_none())
                    .copied()
                    .or_else(|| (matches.len() == 1).then(|| matches[0]))
                    .cloned()
            };
            if pick.is_none() {
                self.desk.message =
                    "Select a specific Working Set pick in the strip before opening Develop."
                        .into();
                return;
            }
            pick
        } else {
            None
        };
        self.ahead.cancel();
        self.spare = None;
        self.inspect.release();
        self.desk.compare = Default::default();
        self.review.reset();
        let others = self.selection().into_iter().filter(|q| q != p).collect();
        let rs = self
            .engine
            .as_ref()
            .filter(|_| !self.cpu && self.desk.camera.gpu)
            .map(|g| (g.rs.clone(), g.sensor.clone()));
        match Editor::new(
            p.clone(),
            ctx.clone(),
            rs,
            others,
            &self.desk.camera,
            &self.desk.output_defaults,
        ) {
            Ok(mut e) => {
                if let Some(pick) = &working_pick {
                    let visible: std::collections::HashSet<_> = self.paths.iter().collect();
                    let picks: Vec<_> = self
                        .working_set
                        .picks()
                        .iter()
                        .filter(|p| visible.contains(&p.path))
                        .cloned()
                        .collect();
                    let identity = (
                        pick.path.clone(),
                        pick.version.as_ref().map(|v| v.id.clone()),
                    );
                    e.use_working_strip(&picks, Some(&identity));
                    if let Some(version) = &pick.version {
                        if let Err(why) = e.open_identified_copy(&version.id, version.digest) {
                            self.desk.message =
                                format!("Could not open copy “{}”: {why}", version.label);
                            return;
                        }
                    }
                    self.working_pick = Some(identity);
                }
                e.copied = self.copied.clone();
                self.reset_editor_view();
                self.editor = Some(e)
            }
            Err(e) => self.desk.message = e,
        }
    }
}

pub fn edited_pixels(
    path: &Path,
    recipe: Recipe,
    edge: u32,
    token: &speed::Cancel,
) -> Result<RgbaImage> {
    edited_image(path, recipe, edge, token).map(image::DynamicImage::into_rgba8)
}
pub(crate) fn edited_image(
    path: &Path,
    recipe: Recipe,
    edge: u32,
    token: &speed::Cancel,
) -> Result<image::DynamicImage> {
    let src = decode::linear_recipe(path, token, recipe.clone())?;
    if speed::cancelled(token) {
        return Err("Superseded".into());
    }
    let rgb = render_checked(&src, recipe, edge, Some(token));
    if speed::cancelled(token) {
        return Err("Superseded".into());
    }
    drop(src);
    Ok(image::DynamicImage::ImageRgb16(rgb))
}
pub fn edited_photo(
    path: &Path,
    r: Recipe,
    edge: u32,
    tile: bool,
    token: &speed::Cancel,
) -> Result<Photo> {
    let start = Instant::now();
    let src = decode::linear_recipe(path, token, r.clone())?;
    if speed::cancelled(token) {
        return Err("Superseded".into());
    }
    let [w, h] = dimensions(&src, r.clone());
    let rgb = render_checked(&src, r, edge, Some(token));
    if speed::cancelled(token) {
        return Err("Superseded".into());
    }
    drop(src);
    let img = Arc::new(image::DynamicImage::ImageRgb16(rgb).into_rgba8());
    let thumb = tile.then(|| library::tile(&small_preview(&img)));
    Ok(Photo {
        metadata: "Local development settings".into(),
        dims: format!("{w} × {h}"),
        detail: format!(
            "ADJUSTED   /   {w} × {h}   /   {} ms",
            start.elapsed().as_millis()
        ),
        img,
        thumb,
    })
}
fn srgb(x: f32) -> u16 {
    let x = x.clamp(0., 1.);
    let y = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (y * 65535.).round() as u16
}
pub fn transfer() -> &'static [u16] {
    static LUT: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    LUT.get_or_init(|| (0..65536).map(|i| srgb(i as f32 / 65535.)).collect())
}
pub(crate) mod camera_colour;
mod tone;
pub(crate) use tone::mapping;
pub fn render(src: &Linear, r: Recipe, edge: u32) -> Linear {
    render_checked(src, r, edge, None)
}
fn render_checked(src: &Linear, r: Recipe, edge: u32, token: Option<&speed::Cancel>) -> Linear {
    let mut image = render_part(src, r.clone(), edge, None);
    finish_detail(src, r, edge, &mut image, token);
    image
}
fn finish_detail(
    src: &Linear,
    r: Recipe,
    edge: u32,
    img: &mut Linear,
    token: Option<&speed::Cancel>,
) {
    if !detail::active(r.clone()) && advanced::neutral(&r.advanced) {
        return;
    }
    let [w, h] = dimensions(src, r.clone());
    let scale = (edge as f32 / w.max(h) as f32).min(1.);
    detail::apply(img, r.clone(), scale);
    let (a, b) = img.dimensions();
    advanced::apply_source(
        img,
        r,
        scale,
        [0, 0, a, b],
        [src.width(), src.height()],
        [a, b],
        Some(src),
        token,
    );
}
pub(crate) fn native_tile(src: &Linear, r: Recipe, area: [u32; 4]) -> Linear {
    if !detail::active(r.clone()) && advanced::neutral(&r.advanced) {
        return render_part(src, r, u32::MAX, Some(area));
    }
    let [x, y, w, h] = area;
    let [width, height] = dimensions(src, r.clone());
    let margin = detail::halo(r.clone()) + advanced::halo(&r.advanced);
    let left = x.saturating_sub(margin);
    let top = y.saturating_sub(margin);
    let bounds = [
        left,
        top,
        (x + w + margin).min(width) - left,
        (y + h + margin).min(height) - top,
    ];
    let mut tile = render_part(src, r.clone(), u32::MAX, Some(bounds));
    detail::apply(&mut tile, r.clone(), 1.);
    advanced::apply_source(
        &mut tile,
        r,
        1.,
        bounds,
        [src.width(), src.height()],
        [width, height],
        Some(src),
        None,
    );
    image::imageops::crop_imm(&tile, x - left, y - top, w, h).to_image()
}
pub(crate) fn dimensions(src: &Linear, r: Recipe) -> [u32; 2] {
    let (w, h) = src.dimensions();
    let (w, h) = if r.turns % 2 == 1 { (h, w) } else { (w, h) };
    let [l, t, a, b] = r.crop;
    [
        ((w as f32) * (1. - l - a)).round().max(1.) as u32,
        ((h as f32) * (1. - t - b)).round().max(1.) as u32,
    ]
}
pub(crate) fn render_part(src: &Linear, r: Recipe, edge: u32, region: Option<[u32; 4]>) -> Linear {
    let (w, h) = (src.width() as f32, src.height() as f32);
    let (ow, oh) = if r.turns % 2 == 1 { (h, w) } else { (w, h) };
    let [l, t, right, bottom] = r.crop;
    let (cw, ch) = (ow * (1. - l - right), oh * (1. - t - bottom));
    let scale = (edge as f32 / cw.max(ch)).min(1.);
    let (dw, dh) = (
        (cw * scale).round().max(1.) as u32,
        (ch * scale).round().max(1.) as u32,
    );
    let (sin, cos) = r.angle.to_radians().sin_cos();
    let zoom = cos.abs() + sin.abs() * (ow / oh).max(oh / ow);
    let (r, lut) = mapping(r);
    let ev = r.exposure.exp2();
    let warm = (r.temperature / 150.).exp2();
    let tint = (r.tint / 180.).exp2();
    let gains = [ev * warm * tint, ev / tint, ev / warm * tint];
    let lens = crate::optics::Lens::new(r.clone(), w, h);
    let spots = advanced::prepare_spots(src, &r.advanced);
    let [x0, y0, rw, rh] = region.unwrap_or([0, 0, dw, dh]);
    // At sensor resolution with no geometry edits the grid is already
    // aligned. Avoid bilinear reads and coordinate round-off.
    let direct = dw == src.width()
        && dh == src.height()
        && r.turns == 0
        && r.angle == 0.
        && r.crop == [0.; 4]
        && r.ca_red == 0.
        && r.ca_blue == 0.
        && r.horizontal == 0.
        && r.vertical == 0.
        && r.distortion == 0.
        && r.vignette == 0.
        && spots.is_empty();
    let calibrated = r.calibration != [0; 9];
    let matrix = r.calibration.map(|v| v as f32 / 4096.);
    let local = advanced::LinearMasks::new(&r, src);
    let recover = r.process18 && r.recover;
    let simple = !recover
        && local.is_none()
        && direct
        && !calibrated
        && gains == [1.; 3]
        && r.saturation == 0.
        && r.vibrance == 0.
        && r.highlights == 0.
        && r.shadows == 0.
        && r.whites == 0.
        && r.blacks == 0.
        && r.contrast == 0.;
    let pixel = |x: u32, y: u32| {
        let (x, y) = (x + x0, y + y0);
        let c = if direct {
            let raw = src[(x, y)].0;
            if simple {
                return Rgb(raw.map(|v| lut[v as usize]));
            }
            if recover {
                let v = process::recover(src, x, y, raw.map(|v| v as f32));
                std::array::from_fn(|k| v[k] * gains[k] / 65535.)
            } else {
                std::array::from_fn(|k| raw[k] as f32 * gains[k] / 65535.)
            }
        } else {
            let u = ((x as f32 + 0.5) / dw as f32 * cw + l * ow - ow * 0.5) / zoom;
            let v = ((y as f32 + 0.5) / dh as f32 * ch + t * oh - oh * 0.5) / zoom;
            let (u, v) = lens.project(u, v, ow, oh);
            let (u, v) = (cos * u + sin * v, cos * v - sin * u);
            let (u, v) = match r.turns % 4 {
                1 => (v, -u),
                2 => (-u, -v),
                3 => (-v, u),
                _ => (u, v),
            };
            let (u, v, gain) = lens.map(u, v);
            let sample = |scale: f32| -> [f32; 3] {
                let a = (u * scale + w * 0.5 - 0.5).clamp(0., w - 1.);
                let b = (v * scale + h * 0.5 - 0.5).clamp(0., h - 1.);
                let x = a as u32;
                let y = b as u32;
                let xx = (x + 1).min(src.width() - 1);
                let yy = (y + 1).min(src.height() - 1);
                let (dx, dy) = (a.fract(), b.fract());
                let v: [f32; 3] = std::array::from_fn(|k| {
                    let row = |j| src[(x, j)][k] as f32 * (1. - dx) + src[(xx, j)][k] as f32 * dx;
                    row(y) * (1. - dy) + row(yy) * dy
                });
                let v = if recover {
                    process::recover(src, x, y, v)
                } else {
                    v
                };
                std::array::from_fn(|k| v[k] * gains[k] * gain / 65535.)
            };
            let mut c = sample(1.);
            if lens.fringe[0] != 0. {
                c[0] = sample(1. + lens.fringe[0])[0];
            }
            if lens.fringe[1] != 0. {
                c[2] = sample(1. + lens.fringe[1])[2];
            }
            if !spots.is_empty() {
                advanced::retouch(&spots, src, [u + w * 0.5, v + h * 0.5], &mut c, gains, gain);
            }
            c
        };
        let c = if let Some(local) = &local {
            local.apply(
                src,
                (x as f32 + 0.5) / dw as f32,
                (y as f32 + 0.5) / dh as f32,
                c,
            )
        } else {
            c
        };
        let c = if calibrated {
            std::array::from_fn::<_, 3, _>(|i| {
                (c[i] + matrix[i * 3] * c[0] + matrix[i * 3 + 1] * c[1] + matrix[i * 3 + 2] * c[2])
                    .max(0.)
            })
        } else {
            c
        };
        let lum = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
        let hi = lum.clamp(0., 1.);
        let lo = 1. - hi;
        let tone = (1.
            + 0.009 * r.highlights * hi
            + 0.012 * r.shadows * lo * lo * lo
            + 0.006 * r.whites * hi * hi)
            .max(0.);
        let sat = (c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])).min(1.);
        let display = r.display_chroma && r.vibrance != 0.;
        // Retain the linear boost for cool colours. Move warm hues progressively
        // into the gentler post-transfer adjustment to protect skin tones.
        let protect = display && r.vibrance > 0.;
        let warm_share = if protect {
            (1.4 * (c[0] - c[2]) / (sat + 0.002)).clamp(0., 1.)
        } else if display {
            ((c[0] - c[2]) * 6.).clamp(0., 1.)
        } else {
            0.
        };
        let shadow_weight = if protect {
            (lum * 20.).clamp(0., 1.)
        } else {
            1.
        };
        let chroma = (1. + r.saturation / 100.)
            * (1. + (1. - warm_share) * shadow_weight * r.vibrance / 100. * (1. - sat));
        let linear = c.map(|v| {
            let value = lum + (v - lum) * chroma;
            let linear = (value * tone - 0.18) * (1. + r.contrast * 0.009)
                + 0.18
                + r.blacks * 0.00055 * lo * lo;
            linear
        });
        let mapped = if recover {
            process::shoulder(linear)
        } else {
            linear
        }
        .map(|v| lut[(v.clamp(0., 1.) * 65535.).round() as usize]);
        Rgb(if warm_share > 0. {
            tone::vibrance(
                mapped,
                warm_share * r.vibrance * if protect { 0.005 } else { 0.01 },
            )
        } else {
            mapped
        })
    };
    if region.is_some() || u64::from(rw) * u64::from(rh) < 4_000_000 {
        return ImageBuffer::from_fn(rw, rh, pixel);
    }
    // Keep a single result allocation. The worker cap leaves room for
    // the editor and simultaneous batch jobs on high core-count hosts.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .div_ceil(3)
        .min(4);
    let mut out = Linear::new(rw, rh);
    let stride = rw as usize * 3;
    let rows = (rh as usize).div_ceil(workers);
    std::thread::scope(|scope| {
        let pixel = &pixel;
        for (i, chunk) in out.as_mut().chunks_mut(rows * stride).enumerate() {
            scope.spawn(move || {
                for (j, row) in chunk.chunks_exact_mut(stride).enumerate() {
                    for (x, rgb) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                        *rgb = pixel(x as u32, (i * rows + j) as u32).0;
                    }
                }
            });
        }
    });
    out
}
#[cfg(test)]
fn export(path: &Path, img: &Linear) -> Result<()> {
    export_tagged(
        path,
        img,
        crate::colour::Space::Srgb,
        300,
        &Default::default(),
    )
}
pub(crate) fn export_tagged(
    path: &Path,
    img: &Linear,
    space: crate::colour::Space,
    ppi: u16,
    fields: &crate::output::Fields,
) -> Result<()> {
    export_tagged_checked(path, img, space, ppi, fields, || Ok(()))
}
pub(crate) fn export_tagged_checked(
    path: &Path,
    img: &Linear,
    space: crate::colour::Space,
    ppi: u16,
    fields: &crate::output::Fields,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    use tiff::{
        encoder::{TiffEncoder, colortype::RGB16},
        tags::Tag,
    };
    if !matches!(decode::extension(path).as_str(), "tif" | "tiff") {
        return Err("Choose a .tif or .tiff name".into());
    }
    if path.try_exists().map_err(err)? {
        return Err("File exists. Choose a new name.".into());
    }
    crate::output::stage::write(path, check, |out| {
        let mut encoder = TiffEncoder::new(&mut *out).map_err(err)?;
        let mut image = encoder
            .new_image::<RGB16>(img.width(), img.height())
            .map_err(err)?;
        let profile = space.bytes()?;
        image
            .encoder()
            .write_tag(Tag::IccProfile, profile.as_slice())
            .map_err(err)?;
        image.resolution(
            tiff::tags::ResolutionUnit::Inch,
            tiff::encoder::Rational {
                n: u32::from(ppi),
                d: 1,
            },
        );
        for (tag, s) in [Tag::Copyright, Tag::Artist, Tag::Make, Tag::Model]
            .into_iter()
            .zip(&fields.0)
        {
            if !s.is_empty() {
                image.encoder().write_tag(tag, s.as_str()).map_err(err)?;
            }
        }
        image
            .encoder()
            .write_tag(
                Tag::ImageDescription,
                format!("FastBridge / {}", space.name()).as_str(),
            )
            .map_err(err)?;
        image.write_data(img.as_raw()).map_err(err)?;
        out.flush().map_err(err)
    })
}

#[derive(Clone, PartialEq)]
struct Request {
    mask_gesture: Option<u64>,
    eye: Option<camera::eyes::Target>,
    baseline: Option<Arc<Recipe>>,
    split: bool,
    recipe: Recipe,
    clip: [bool; 2],
    diagnostic: auto::Diagnostic,
    edge: u32,
    gpu: bool,
}
enum Job {
    Preview(Request),
    Detail(Request, [u32; 4]),
}
enum Reply {
    Ready(bool, Arc<Linear>, Option<decode::as_shot::Reading>),
    Source(decode::RawSettings, Arc<Linear>),
    Fallback(String),
    Preview(
        Request,
        egui::ColorImage,
        Option<RgbaImage>,
        Box<Histogram>,
        [u32; 2],
        f32,
    ),
    Detail(Request, [u32; 4], egui::ColorImage),

    Failed(String),
}
// Isolate comparison pixels from the displayed/clean buffers used for
// browser previews. Releasing the eye simply drops this extra texture.
pub(crate) struct EyeFrame {
    pub target: camera::eyes::Target,
    pub texture: egui::TextureHandle,
    pub dims: [u32; 2],
    pub detail: Option<([u32; 4], egui::TextureHandle)>,
}
// Borrow only for the current egui pass. Browser owns the texture, which
// can be recycled on navigation. Never use these pixels as an editable source.
pub(crate) struct OpeningPreview {
    pub id: egui::TextureId,
    pub size: egui::Vec2,
    pub uv: egui::Pos2,
}
pub struct Editor {
    pub(crate) opening: Option<OpeningPreview>,
    pub(crate) eye_frame: Option<Box<EyeFrame>>,
    pub file: PathBuf,
    pub recipe: Recipe,
    pub before: bool,
    pub clipping: [bool; 2],
    pub diagnostic: auto::Diagnostic,
    pub loupe_size: u32,
    pub alt_preview: bool,
    pub original: Option<Arc<Linear>>,
    sensor_settings: decode::RawSettings,
    pub source: [u32; 2],
    pub output: output::Dialog,
    pub defaults: output::Defaults,
    pub presets: presets::Library,
    pub show_detail: bool,
    pub show_optics: bool,
    pub show_grid: bool,
    pub texture: Option<egui::TextureHandle>,
    clean: Option<RgbaImage>,
    displayed: Option<Arc<egui::ColorImage>>,
    pub hist: Histogram,
    pub status: String,
    pub exporting: bool,
    pub state: camera::State,
    pub gpu: bool,
    pub gpu_available: bool,
    pub versions: Vec<Recipe>,
    pub(crate) named: versions::Named,
    pub sync_count: usize,
    pub(crate) sync: batch::Plan,
    pub(crate) browse_writing: bool,
    pub(crate) sync_from: Option<Box<Recipe>>,
    pub(crate) copied: Option<Recipe>,
    pub(crate) single_paste: Option<Box<batch::Transfer>>,
    pub dimensions: [u32; 2],
    pub region: Option<[u32; 4]>,
    pub detail: Option<([u32; 4], egui::TextureHandle)>,
    pub saved: bool,
    pub finishing: bool,
    pub roll: roll::Session,
    pub initial: Recipe,
    pub(crate) initial_display: Recipe,
    pub(crate) initial_exists: bool,
    pub(crate) others: Vec<PathBuf>,
    pub(crate) stamp: Stamp,
    pub(crate) photo_id: crate::metadata::PhotoId,
    tx: mpsc::Sender<Job>,
    rx: mpsc::Receiver<Reply>,
    cancel: speed::Cancel,
    busy: bool,
    last: Option<Request>,
    failed: bool,
    ready: bool,
    quality: u32,
    settled: u32,
    adaptive: bool,
}
impl Drop for Editor {
    fn drop(&mut self) {
        speed::stop(&self.cancel);
        if let Some(pixels) = self.original.take() {
            remember_source(SourceEntry {
                path: self.file.clone(),
                stamp: self.stamp,
                id: self.photo_id,
                settings: self.sensor_settings,
                source: SharedSource {
                    pixels,
                    white: self.state.as_shot.clone(),
                },
                used: Instant::now(),
                ttl: SOURCE_TTL,
            });
        }
    }
}
fn display(img: &Linear, q: &Request, mut hist: Option<&mut Histogram>) -> egui::ColorImage {
    let pixels = img
        .enumerate_pixels()
        .map(|(x, y, p)| {
            let rgb = p.0.map(|v| (v >> 8) as u8);
            if let Some(h) = hist.as_deref_mut() {
                h.add(rgb)
            }
            match q.diagnostic {
                auto::Diagnostic::Focus(_)
                | auto::Diagnostic::Dust(_)
                | auto::Diagnostic::Gray
                | auto::Diagnostic::Edges
                | auto::Diagnostic::Masking => auto::gray(img, x, y, &q.recipe, q.diagnostic),
                auto::Diagnostic::PointRange(_) => egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                mode => auto::warning(rgb, q.clip, mode),
            }
        })
        .collect();
    egui::ColorImage {
        size: [img.width() as usize, img.height() as usize],
        pixels,
    }
}
struct SharedSource {
    pixels: Arc<Linear>,
    white: Option<decode::as_shot::Reading>,
}
#[test]
#[ignore = "Set FASTBRIDGE_RAW_TRIAL to a local RAW"]
fn raw_reopen_trial() {
    let path = PathBuf::from(std::env::var_os("FASTBRIDGE_RAW_TRIAL").unwrap());
    let id = file_id(&path).unwrap();
    let st = stamp(&path).unwrap();
    let settings = decode::RawSettings::from(&Recipe::default());
    let mut white = None;
    let start = Instant::now();
    let pixels = Arc::new(
        decode::editor_source(&path, &speed::Cancel::default(), settings, Some(&mut white))
            .unwrap(),
    );
    let decode = start.elapsed();
    let first = render(&pixels, Recipe::default(), 1600);
    let cold = start.elapsed();
    let entry = || SourceEntry {
        path: path.clone(),
        id,
        stamp: st,
        settings,
        source: SharedSource {
            pixels: pixels.clone(),
            white: white.clone(),
        },
        used: Instant::now(),
        ttl: SOURCE_TTL,
    };
    remember_source(entry());
    let start = Instant::now();
    let hit = take_source(
        &path,
        stamp(&path).unwrap(),
        file_id(&path).unwrap(),
        settings,
    )
    .unwrap();
    let lookup = start.elapsed();
    let second = render(&hit.pixels, Recipe::default(), 1600);
    println!(
        "Decode {decode:?}, cold with preview {cold:?}, lookup {lookup:?}, warm with preview {:?}, source {} bytes",
        start.elapsed(),
        entry().bytes()
    );
    assert!(first == second);
    remember_source(entry());
    assert!(take_source(&path, (st.0 + 1, st.1), id, settings).is_none());
    remember_source(entry());
    trim_sources(500.);
    assert!(take_source(&path, st, id, settings).is_none());
}
struct SourceEntry {
    path: PathBuf,
    stamp: Stamp,
    id: crate::metadata::PhotoId,
    settings: decode::RawSettings,
    source: SharedSource,
    used: Instant,
    ttl: std::time::Duration,
}
impl SourceEntry {
    fn bytes(&self) -> usize {
        self.source.pixels.as_raw().len() * 2
    }
}
static SOURCES: std::sync::Mutex<Vec<SourceEntry>> = std::sync::Mutex::new(Vec::new());
static WARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
const SOURCE_TTL: std::time::Duration = std::time::Duration::from_secs(60);
pub(crate) fn warm_sources(enabled: bool) {
    WARM.store(enabled, std::sync::atomic::Ordering::Relaxed);
    if !enabled {
        clear_sources();
    }
}
pub(crate) fn clear_sources() {
    SOURCES.lock().unwrap().clear();
}
const REOPEN_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) fn trim_sources(mb: f64) {
    if mb > 385. {
        trim_recent(&mut SOURCES.lock().unwrap(), mb);
    }
}
fn trim_recent(entries: &mut Vec<SourceEntry>, mb: f64) {
    let mut estimate = mb;
    while estimate > 385. && !entries.is_empty() {
        // Allow a quick return to the last photo after closing Develop.
        // Shorten the timer too, so idle browsers release it without repainting.
        if entries.len() == 1 && mb < 450. {
            entries[0].ttl = REOPEN_GRACE;
            if entries[0].used.elapsed() < REOPEN_GRACE {
                break;
            }
        }
        estimate -= entries.remove(0).bytes() as f64 / 1048576.;
    }
}
const SOURCE_LIMIT: usize = 288 << 20;
fn remember_source(entry: SourceEntry) {
    let mut entries = SOURCES.lock().unwrap();
    if !WARM.load(std::sync::atomic::Ordering::Relaxed)
        || entry.id.1 == 0
        || entry.bytes() > SOURCE_LIMIT
    {
        return;
    }
    entries.retain(|e| e.path != entry.path && e.used.elapsed() < e.ttl);
    while entries.len() >= 2
        || entries.iter().map(SourceEntry::bytes).sum::<usize>() + entry.bytes() > SOURCE_LIMIT
    {
        entries.remove(0);
    }
    entries.push(entry);
    static TIMER: std::sync::Once = std::sync::Once::new();
    TIMER.call_once(|| {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                SOURCES.lock().unwrap().retain(|e| e.used.elapsed() < e.ttl);
            }
        });
    });
}
fn take_source(
    path: &Path,
    stamp: Stamp,
    id: crate::metadata::PhotoId,
    settings: decode::RawSettings,
) -> Option<SharedSource> {
    let mut entries = SOURCES.lock().unwrap();
    let index = entries.iter().position(|e| e.path == path)?;
    let entry = entries.remove(index);
    entry.reuse(stamp, id, settings)
}
impl SourceEntry {
    fn reuse(
        self,
        stamp: Stamp,
        id: crate::metadata::PhotoId,
        settings: decode::RawSettings,
    ) -> Option<SharedSource> {
        (self.stamp == stamp
            && self.id == id
            && (!decode::raw(&self.path) || self.settings == settings)
            && self.used.elapsed() < self.ttl)
            .then_some(self.source)
    }
}

#[test]
fn reuse_decoded_source_checks_identity_and_sensor_settings() {
    let pixels = Arc::new(Linear::new(3, 2));
    let stamp = (12, 31);
    let id = (1, 2, 12, 31);
    let settings = decode::RawSettings::from(&Recipe::default());
    let changed = decode::RawSettings::from(&Recipe {
        recover: true,
        ..Default::default()
    });
    let entry = |path: &str| SourceEntry {
        path: PathBuf::from(path),
        stamp,
        id,
        settings,
        source: SharedSource {
            pixels: pixels.clone(),
            white: None,
        },
        used: Instant::now(),
        ttl: SOURCE_TTL,
    };
    for file in ["photo.jpg", "photo.heic", "photo.tif", "photo.avif"] {
        let hit = entry(file).reuse(stamp, id, changed).unwrap();
        assert!(Arc::ptr_eq(&pixels, &hit.pixels));
        assert!(entry(file).reuse((12, 32), id, settings).is_none());
        assert!(entry(file).reuse(stamp, (1, 3, 12, 31), settings).is_none());
    }
    assert!(entry("photo.NEF").reuse(stamp, id, changed).is_none());
    assert!(entry("photo.NEF").reuse(stamp, id, settings).is_some());
    let mut recent = vec![entry("old.jpg"), entry("recent.NEF")];
    trim_recent(&mut recent, 417.);
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].path, PathBuf::from("recent.NEF"));
    assert_eq!(recent[0].ttl, REOPEN_GRACE);
    recent[0].used -= REOPEN_GRACE;
    trim_recent(&mut recent, 417.);
    assert!(recent.is_empty());
    recent.push(entry("recent.NEF"));
    trim_recent(&mut recent, 450.);
    assert!(recent.is_empty());

    let mut expired = entry("photo.png");
    expired.used -= SOURCE_TTL;
    assert!(expired.reuse(stamp, id, settings).is_none());
}
fn worker(
    p: PathBuf,
    shared: Option<SharedSource>,
    mut sensor_settings: decode::RawSettings,
    rs: Option<(eframe::egui_wgpu::RenderState, adjust::Slot)>,
    token: speed::Cancel,
    jobs: mpsc::Receiver<Job>,
    reply: impl Fn(Reply),
) {
    let (mut src, white) = if let Some(shared) = shared {
        (shared.pixels, shared.white)
    } else {
        let mut white = None;
        match decode::editor_source(&p, &token, sensor_settings, Some(&mut white)) {
            Ok(i) => (Arc::new(i), white),
            Err(e) => {
                reply(Reply::Failed(e));
                return;
            }
        }
    };
    if speed::cancelled(&token) {
        return;
    }
    let mut gpu = rs.and_then(|(rs, slot)| {
        let r = adjust::Adjust::new(rs, slot);
        match r {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("Develop GPU disabled: {e}");
                reply(Reply::Fallback(e));
                None
            }
        }
    });
    reply(Reply::Ready(gpu.is_some(), src.clone(), white));
    let trace = std::env::var_os("GRAINSTRIDE_RAW_TEST").is_some();
    while let Ok(job) = jobs.recv() {
        if speed::cancelled(&token) {
            break;
        }
        let wanted = match &job {
            Job::Preview(q) | Job::Detail(q, _) => decode::RawSettings::from(&q.recipe),
        };
        if wanted != sensor_settings && decode::raw(&p) {
            // A CPU-only interval could recycle an earlier upload address.
            if let Some(g) = gpu.as_mut() {
                g.invalidate_source();
            }
            match decode::linear_settings(&p, &token, wanted) {
                Ok(i) => {
                    src = Arc::new(i);
                    sensor_settings = wanted;
                    reply(Reply::Source(wanted, src.clone()));
                }
                Err(e) => {
                    reply(Reply::Failed(e));
                    return;
                }
            }
        }
        match job {
            Job::Preview(mut q) => {
                let start = Instant::now();
                let img = if let Some(g) = gpu.as_mut().filter(|_| {
                    q.gpu
                        && !(q.recipe.process18 && q.recipe.recover)
                        && q.recipe.calibration == [0; 9]
                        && !advanced::linear(&q.recipe.advanced)
                        && !advanced::has_spots(&q.recipe.advanced)
                }) {
                    match g.render(&src, q.recipe.clone(), q.edge) {
                        Ok(mut i) => {
                            finish_detail(&src, q.recipe.clone(), q.edge, &mut i, None);
                            i
                        }
                        Err(e) => {
                            gpu = None;
                            q.gpu = false;
                            eprintln!("GPU fallback: {e}");
                            reply(Reply::Fallback(e));
                            render(&src, q.recipe.clone(), q.edge)
                        }
                    }
                } else {
                    render(&src, q.recipe.clone(), q.edge)
                };
                if speed::cancelled(&token) {
                    return;
                }
                let mut hist = Box::<Histogram>::default();
                let image = if let auto::Diagnostic::PointRange(i) = q.diagnostic {
                    for p in img.pixels() {
                        hist.add(p.0.map(|v| (v >> 8) as u8));
                    }
                    let mut view = q.recipe.clone();
                    view.advanced.visualize = Some(i);
                    let range = render_checked(&src, view, q.edge, Some(&token));
                    display(&range, &q, None)
                } else {
                    display(&img, &q, Some(&mut hist))
                };
                // Diagnostic overlays are never part of a saved preview.
                let clean = (q.clip.contains(&true) || q.diagnostic != auto::Diagnostic::Normal)
                    .then(|| {
                        RgbaImage::from_fn(img.width(), img.height(), |x, y| {
                            let [r, g, b] = img[(x, y)].0.map(|v| (v >> 8) as u8);
                            image::Rgba([r, g, b, 255])
                        })
                    });
                let ms = start.elapsed().as_secs_f32() * 1000.;
                if trace {
                    println!("Editor preview gpu={} edge={} {:.2} ms", q.gpu, q.edge, ms);
                }
                reply(Reply::Preview(
                    q.clone(),
                    image,
                    clean,
                    hist,
                    dimensions(&src, q.recipe),
                    ms,
                ));
            }
            Job::Detail(q, area) => {
                let mut view = q.recipe.clone();
                if let auto::Diagnostic::PointRange(i) = q.diagnostic {
                    view.advanced.visualize = Some(i);
                }
                let mut img = native_tile(&src, view, area);
                if q.split {
                    let base = q
                        .baseline
                        .as_deref()
                        .cloned()
                        .unwrap_or_default()
                        .merge(q.recipe.clone(), [false, false, true, true, false, false]);
                    let before = native_tile(&src, base, area);
                    for (x, y, p) in img.enumerate_pixels_mut() {
                        if x < area[2] / 2 {
                            *p = before[(x, y)]
                        }
                    }
                }
                let image = display(&img, &q, None);
                reply(Reply::Detail(q, area, image));
            }
        }
    }
}
impl Editor {
    pub(crate) fn new(
        file: PathBuf,
        ctx: egui::Context,
        rs: Option<(eframe::egui_wgpu::RenderState, adjust::Slot)>,
        others: Vec<PathBuf>,
        prefs: &desk::CameraPrefs,
        defaults: &output::Defaults,
    ) -> Result<Self> {
        Self::open_document(file, ctx, rs, others, prefs, defaults, None, None)
    }

    pub(crate) fn open_document(
        file: PathBuf,
        ctx: egui::Context,
        rs: Option<(eframe::egui_wgpu::RenderState, adjust::Slot)>,
        others: Vec<PathBuf>,
        prefs: &desk::CameraPrefs,
        defaults: &output::Defaults,
        version: Option<(&Editor, &Recipe)>,
        previous: Option<&Editor>,
    ) -> Result<Self> {
        let photo_id = file_id(&file)?;
        let s = stamp(&file)?;
        if let Some((owner, _)) = version
            && (owner.file != file || owner.photo_id != photo_id || owner.stamp != s)
        {
            return Err("The source changed. Reopen it before comparing versions.".into());
        }
        let db = desk::db()?;
        let (rec, exists) = record_with_presence(&db, &file, s)?;
        // A rejected switch must not launch a RAW worker or consume the draft.
        if let Some(e) = previous {
            if same_photo(e.photo_id, photo_id)
                || e.roll
                    .drafts
                    .iter()
                    .any(|(path, d)| path != &file && same_photo(d.photo_id, photo_id))
            {
                return Err("This photo is already open under another filename.".into());
            }
            if e.roll
                .drafts
                .get(&file)
                .is_some_and(|d| d.photo_id != photo_id || d.stamp != s || d.initial != rec.recipe || d.initial_exists != exists)
            {
                return Err(
                    "File changed since editing. Check the original before continuing.".into(),
                );
            }
        }
        let defaulted = recipe_or_initial(&rec, exists, || crate::profiles::initial(&db, &file).unwrap_or_default());
        let (tx, jobs) = mpsc::channel();
        let (send, rx) = mpsc::channel();
        let cancel = speed::Cancel::default();
        let token = cancel.clone();
        let p = file.clone();
        let sensor_settings = decode::RawSettings::from(version.map_or(&defaulted, |(_, r)| r));
        let shared = version
            .and_then(|(owner, _)| {
                if owner.sensor_settings != sensor_settings && decode::raw(&file) {
                    return None;
                }
                Some(SharedSource {
                    pixels: owner.original.clone()?,
                    white: owner.state.as_shot.clone(),
                })
            })
            .or_else(|| take_source(&file, s, photo_id, sensor_settings));
        std::thread::spawn(move || {
            worker(p, shared, sensor_settings, rs, token, jobs, move |r| {
                let _ = send.send(r);
                ctx.request_repaint();
            })
        });
        Ok(Self {
            file,
            recipe: defaulted.clone(),
            before: false,
            clipping: [
                prefs.clipping || prefs.shadows,
                prefs.clipping || prefs.highlights,
            ],
            diagnostic: auto::Diagnostic::Normal,
            loupe_size: prefs.loupe_size.clamp(160, 512),
            alt_preview: prefs.alt_preview,
            original: None,
            sensor_settings,
            source: [0; 2],
            output: Default::default(),
            defaults: defaults.clone(),
            presets: presets::Library::load(),
            show_detail: prefs.show_detail,
            show_optics: prefs.show_optics,
            show_grid: prefs.show_grid,
            texture: None,
            opening: None,
            clean: None,
            displayed: None,
            eye_frame: None,
            hist: Default::default(),
            status: "Loading source…".into(),
            exporting: false,
            state: {
                let mut state = camera::State::default();
                state.compact = prefs.compact;
                state.split_loupe = prefs.split_loupe;
                state.focus_strength = prefs.focus_strength.min(100);
                state.advanced_ui.pen_pressure = prefs.pen_pressure;
                state.advanced_ui.overlay = prefs.mask_overlay.min(3);
                state.advanced_ui.keep_overlay_on_adjustment = prefs.keep_overlay_on_adjustment;
                state
            },
            stamp: s,
            photo_id,
            tx,
            rx,
            cancel,
            busy: false,
            last: None,
            failed: false,
            gpu: false,
            gpu_available: false,
            versions: rec.history,
            named: versions::Named::new(),
            sync_count: others.len(),
            others,
            sync: Default::default(),
            browse_writing: false,
            sync_from: None,
            copied: None,
            single_paste: None,
            dimensions: [0; 2],
            region: None,
            detail: None,
            saved: false,
            finishing: false,
            roll: roll::Session {
                filenames: prefs.filenames,
                ..Default::default()
            },
            initial: rec.recipe,
            initial_display: defaulted,
            initial_exists: exists,
            ready: false,
            quality: 720,
            settled: prefs.edge.clamp(1024, 2048),
            adaptive: prefs.adaptive,
        })
    }
    // Only reuse a converged, overlay-free image matching the committed settings.
    pub fn browser_preview(&mut self, edge: u32) -> Option<(PathBuf, Recipe, Photo)> {
        let q = self.last.as_ref()?;
        if !self.saved || q.recipe != self.recipe || q.recipe.preview_neutral() {
            return None;
        }
        let display = self.displayed.as_ref()?;
        let [w, h] = self.dimensions;
        let img = self.clean.take().unwrap_or_else(|| {
            RgbaImage::from_fn(display.width() as u32, display.height() as u32, |x, y| {
                image::Rgba(display[(x as usize, y as usize)].to_array())
            })
        });
        let img = if img.width().max(img.height()) > edge {
            image::DynamicImage::ImageRgba8(img)
                .thumbnail(edge, edge)
                .into_rgba8()
        } else {
            img
        };
        Some((
            self.file.clone(),
            self.recipe.clone(),
            Photo {
                metadata: "Local development settings".into(),
                dims: format!("{w} × {h}"),
                detail: "ADJUSTED".into(),
                img: Arc::new(img),
                thumb: None,
            },
        ))
    }
    pub fn changed_paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.file.clone()];
        paths.extend(self.roll.drafts.keys().cloned());
        if self.sync.active() {
            paths.extend(self.sync.approved_paths());
        }
        paths
    }
    pub fn save(&mut self) -> Result<()> {
        if self.browse_writing && self.sync.active() {
            return Err(
                "Finish the Browse batch before saving another Sync. Your edits are still open."
                    .into(),
            );
        }
        if self.named.separate || self.named.branch.is_some() {
            return Err("Use Save version to keep changes to this copy.".into());
        }
        if self.failed || self.texture.is_none() {
            return Err("Wait for a valid preview".into());
        }
        let mut c = desk::db()?;
        let tx = c.transaction().map_err(err)?;
        for (file, draft) in &self.roll.drafts {
            if draft.dirty() {
                persist_draft(
                    &tx,
                    file,
                    draft.stamp,
                    draft.photo_id,
                    &draft.initial,
                    draft.initial_exists,
                    &draft.recipe,
                )?;
            }
        }
        persist_draft(
            &tx,
            &self.file,
            self.stamp,
            self.photo_id,
            &self.initial,
            self.initial_exists,
            &self.recipe,
        )?;
        self.sync.apply(
            &tx,
            &self.others,
            self.sync_from.as_deref().unwrap_or(&self.recipe),
        )?;
        tx.commit().map_err(err)?;
        self.saved = true;
        Ok(())
    }
    pub fn import_recipe(&mut self, path: PathBuf) {
        self.status = match read_portable(&path) {
            Ok(r) => {
                self.recipe = r;
                "Settings loaded".into()
            }
            Err(e) => e,
        }
    }
    pub fn export_recipe(&mut self, path: PathBuf) {
        self.status = match write_portable(&path, self.recipe.clone()) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => e,
        }
    }
    pub fn auto_tone(&mut self) {
        let Some(src) = &self.original else { return };
        let base = self
            .recipe
            .clone()
            .merge(Recipe::default(), [true, false, false, false, false, true]);
        let input = render_part(src, base, 400, None);
        self.status = if auto::tone(&input, &mut self.recipe) {
            "Auto tone applied"
        } else {
            "Insufficient tonal range"
        }
        .into();
    }
    pub fn straighten(&mut self, axis: auto::Axis) {
        let Some(src) = &self.original else { return };
        let base = Recipe {
            angle: 0.,
            ..self.recipe.clone()
        };
        let reference = render_part(src, base, 512, None);
        if let Some(angle) = auto::angle(&reference, axis) {
            self.recipe.angle = angle;
            self.status = format!("Straightened {angle:+.2}°");
        } else {
            self.status = "No clear reference lines. Angle unchanged.".into();
        }
    }
    pub fn pick_white(&mut self, sample: crate::precision::Sample) {
        if let Some((t, tint)) = sample.balance {
            self.recipe.temperature = t;
            self.recipe.tint = tint;
            self.status = "White balance sampled".into();
        } else {
            self.status = "Choose a neutral area away from clipped light or shadow".into();
        }
    }
    pub fn invalidate_display(&mut self) {
        self.eye_frame = None;
        self.detail = None;
        // The retained editor samples are unproofed sRGB. Reapply proof
        // and display transforms without scheduling another RAW render.
        if let Some(img) = self.displayed.clone()
            && self.texture.is_some()
        {
            let pixels = self.display_pixels(img);
            if let Some(t) = &mut self.texture {
                t.set(pixels, Default::default());
            }
        } else {
            self.last = None;
            self.texture = None;
        }
    }
    pub(crate) fn scope_texture(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        Some(camera::scope::texture(
            ctx,
            self.displayed.as_deref()?,
            self.clean.as_ref(),
        ))
    }
    pub(crate) fn mirror_source(&self) -> Option<Arc<egui::ColorImage>> {
        self.displayed.clone()
    }
    fn display_pixels(&mut self, img: Arc<egui::ColorImage>) -> egui::ImageData {
        let img = self.state.proof.render(&img).map(Arc::new).unwrap_or(img);
        egui::ImageData::Color(colour::texture(&img).map(Arc::new).unwrap_or(img))
    }
    fn current(&self) -> Recipe {
        if self.before {
            self.named.baseline.as_deref().cloned().unwrap_or_default()
        } else {
            self.recipe.clone()
        }
    }
    pub(crate) fn settled_for_test(&self) -> bool {
        assert!(!self.failed, "{}", self.status);
        self.texture.is_some()
            && !self.busy
            && self
                .last
                .as_ref()
                .is_some_and(|q| q.recipe == self.current() && q.edge == self.settled)
    }
    fn matching_eye(&self, q: &Request) -> bool {
        q.eye.is_some_and(|target| {
            Some(target) == self.state.advanced_ui.eyes.target
                && !self.before
                && !self.saved
                && q.clip == self.clipping
                && q.diagnostic == self.diagnostic
                && q.gpu == self.gpu
                && q.recipe == target.preview(&self.recipe)
        })
    }
    pub fn tick(&mut self, ctx: &egui::Context) -> bool {
        let (focused, down) = ctx.input(|i| (i.focused, i.pointer.primary_down()));
        self.state.advanced_ui.eyes.update(
            focused && !self.saved && !self.finishing && !self.output.visible(),
            down,
            false,
        );
        if self.state.advanced_ui.eyes.target.is_none() {
            self.eye_frame = None;
        }
        while !self.failed {
            match self.rx.try_recv() {
                Ok(Reply::Ready(g, src, white)) => {
                    self.state.as_shot = white;
                    self.source = [src.width(), src.height()];
                    self.original = Some(src);
                    self.ready = true;
                    self.gpu_available = g;
                    self.gpu = g;
                }
                Ok(Reply::Source(sensor_settings, src)) => {
                    // A second toggle may have arrived while decoding. Always
                    // reconcile the preview against the new source.
                    self.last = None;
                    self.original = Some(src);
                    self.sensor_settings = sensor_settings;
                }
                Ok(Reply::Fallback(e)) => {
                    self.gpu = false;
                    self.gpu_available = false;
                    self.status = format!("CPU fallback · {e}");
                }
                Ok(Reply::Failed(e)) => {
                    self.status = e;
                    self.failed = true;
                }
                Ok(Reply::Preview(q, img, clean, h, dims, ms)) => {
                    self.busy = false;
                    if let Some(target) = q.eye {
                        if self.matching_eye(&q) {
                            let pixels = self.display_pixels(Arc::new(img));
                            self.eye_frame = Some(Box::new(EyeFrame {
                                target,
                                dims,
                                texture: ctx.load_texture(
                                    "panel comparison",
                                    pixels,
                                    Default::default(),
                                ),
                                detail: None,
                            }));
                        }
                        continue;
                    }
                    // Rendering can take longer than a pointer interval. Show
                    // intermediate progress only while the same gesture owns
                    // the canvas. Keep q.recipe intact so the scheduler still
                    // requests the latest edit and Done waits for exact pixels.
                    let live_mask = q.mask_gesture.is_some()
                        && q.mask_gesture == self.state.mask_gesture()
                        && focused
                        && down
                        && !self.before
                        && !self.saved
                        && !self.finishing
                        && !q.split
                        && q.diagnostic == auto::Diagnostic::Normal
                        && self.state.advanced_ui.eyes.target.is_none()
                        && !ctx.input(|i| {
                            i.key_pressed(egui::Key::Escape)
                                || i.events.iter().any(|e| {
                                    matches!(
                                        e,
                                        egui::Event::Touch {
                                            phase: egui::TouchPhase::Cancel,
                                            ..
                                        }
                                    )
                                })
                        });
                    if (!live_mask && q.recipe != self.current())
                        || q.clip != self.clipping
                        || q.diagnostic != self.diagnostic
                        || q.split != (self.state.compare_loupe() && !self.before)
                        || q.gpu != self.gpu
                    {
                        continue;
                    }
                    self.state.scope = None;
                    self.clean = clean;
                    self.last = Some(q.clone());
                    self.hist = *h;
                    self.dimensions = dims;
                    if q.edge < self.settled {
                        self.quality = if ms > 34. {
                            512
                        } else if ms < 14. {
                            960
                        } else {
                            720
                        };
                    }
                    if !self.exporting {
                        self.status = format!(
                            "{} · sRGB · {} × {} · {:.1} ms",
                            if q.gpu
                                && !(q.recipe.process18 && q.recipe.recover)
                                && q.recipe.calibration == [0; 9]
                                && !advanced::linear(&q.recipe.advanced)
                                && !advanced::has_spots(&q.recipe.advanced)
                            {
                                "GPU"
                            } else {
                                "CPU"
                            },
                            img.width(),
                            img.height(),
                            ms
                        );
                    }
                    let img = Arc::new(img);
                    self.displayed = Some(img.clone());
                    let img = self.display_pixels(img);
                    if let Some(t) = &mut self.texture {
                        // A full egui replacement allocates another GPU texture.
                        // Update all pixels in place while the canvas size is stable.
                        if t.size() == img.size() {
                            t.set_partial([0, 0], img, Default::default());
                        } else {
                            t.set(img, Default::default());
                        }
                    } else {
                        self.texture = Some(ctx.load_texture("develop", img, Default::default()));
                    }
                }
                Ok(Reply::Detail(q, area, img)) => {
                    self.busy = false;
                    if q.eye.is_some() {
                        if self.region == Some(area)
                            && self.matching_eye(&q)
                            && let Some(frame) = &mut self.eye_frame
                            && Some(frame.target) == q.eye
                        {
                            let img = self.state.proof.render(&img).unwrap_or(img);
                            frame.detail = Some((
                                area,
                                ctx.load_texture(
                                    "panel comparison detail",
                                    colour::texture(&img).unwrap_or(img),
                                    egui::TextureOptions::NEAREST,
                                ),
                            ));
                        }
                        continue;
                    }
                    if self.region == Some(area)
                        && q.baseline == self.named.baseline
                        && q.split == (self.state.compare_loupe() && !self.before)
                        && self.current() == q.recipe
                        && self.clipping == q.clip
                        && self.diagnostic == q.diagnostic
                    {
                        let img = self.state.proof.render(&img).unwrap_or(img);
                        self.detail = Some((
                            area,
                            ctx.load_texture(
                                "native edit",
                                colour::texture(&img).unwrap_or(img),
                                egui::TextureOptions::NEAREST,
                            ),
                        ));
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.failed = true;
                    self.exporting = false;
                    self.status = "Decoder stopped".into();
                }
                Err(_) => break,
            }
        }
        if self.failed || self.texture.is_some() {
            self.opening = None;
        }
        if !self.finishing && self.ui(ctx) && !self.saved {
            return true;
        }
        if self.saved {
            self.before = false;
            if self.failed
                || self.recipe.preview_neutral()
                || self
                    .last
                    .as_ref()
                    .is_some_and(|q| q.recipe == self.recipe && q.edge >= self.settled)
            {
                self.finishing = false;
                return true;
            }
            self.finishing = true;
            self.region = None;
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(t) = &self.texture {
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Image::new(t)
                                .max_size(ui.available_size())
                                .maintain_aspect_ratio(true),
                        );
                    });
                }
            });
        }
        let export = self.named.export.as_ref().unwrap_or(&self.recipe);
        self.output.ui(
            ctx,
            &self.file,
            if self.named.export.is_some() {
                &[]
            } else {
                &self.others
            },
            export.clone(),
            &mut self.status,
            self.original.as_ref().filter(|_| {
                self.sensor_settings == decode::RawSettings::from(export)
                    || !decode::raw(&self.file)
            }),
        );
        if !self.output.visible() {
            self.named.export = None;
        }
        self.exporting = self.output.busy();
        let recipe = self.current();
        let changed = self.last.as_mut().is_none_or(|q| {
            if (q.split && q.baseline != self.named.baseline)
                || q.clip != self.clipping
                || q.diagnostic != self.diagnostic
                || q.split != (self.state.compare_loupe() && !self.before)
                || q.gpu != self.gpu
            {
                return true;
            }
            if q.recipe == recipe {
                return false;
            }
            if self.before
                || q.split
                || q.diagnostic != auto::Diagnostic::Normal
                || self.state.advanced_ui.eyes.target.is_some()
                || !advanced::overlay_only(&q.recipe, &recipe)
            {
                return true;
            }
            // The mask overlay has its own texture. Keep the matching photo
            // and its histogram at full quality, including on the Done path.
            q.recipe = recipe.clone();
            false
        });
        if changed || self.region.is_none() {
            self.detail = None;
        }
        let eye = self.state.advanced_ui.eyes.target;
        if changed
            || self
                .eye_frame
                .as_ref()
                .is_some_and(|f| Some(f.target) != eye)
        {
            self.eye_frame = None;
        }
        let second_drag = std::mem::take(&mut self.state.second_drag);
        if !self.busy && !self.exporting && !self.failed && self.ready {
            let held = second_drag || ctx.input(|i| i.pointer.primary_down());
            let mut q = Request {
                mask_gesture: self.state.mask_gesture(),
                eye: None,
                baseline: self.named.baseline.clone(),
                split: self.state.compare_loupe() && !self.before,
                recipe,
                clip: self.clipping,
                diagnostic: self.diagnostic,
                edge: if !self.finishing && held && self.adaptive && self.region.is_none() {
                    self.quality
                } else {
                    self.settled
                },
                gpu: self.gpu,
            };
            if let Some(target) = eye
                && !changed
                && !self.finishing
                && !self.before
            {
                let area = self
                    .region
                    .filter(|a| (1..=2048).contains(&a[2]) && (1..=2048).contains(&a[3]));
                let detail = area.filter(|a| {
                    self.eye_frame
                        .as_ref()
                        .and_then(|f| f.detail.as_ref())
                        .is_none_or(|(last, _)| last != a)
                });
                if self.eye_frame.is_none() || detail.is_some() {
                    q.eye = Some(target);
                    q.recipe = target.preview(&self.recipe);
                    q.split = false;
                    q.edge = self.settled;
                    let job = match detail {
                        Some(area) if self.eye_frame.is_some() => Job::Detail(q, area),
                        _ => Job::Preview(q),
                    };
                    self.busy = self.tx.send(job).is_ok();
                }
            } else if changed
                || ((self.finishing || !held)
                    && self.last.as_ref().is_some_and(|last| last.edge != q.edge))
            {
                self.busy = self.tx.send(Job::Preview(q)).is_ok();
            } else if let Some(area) = self.region
                && self.detail.as_ref().is_none_or(|(a, _)| *a != area)
                && area[2] <= 2048
                && area[3] <= 2048
                && area[2] > 0
                && area[3] > 0
            {
                self.busy = self.tx.send(Job::Detail(q, area)).is_ok();
            }
        }
        false
    }
}
fn read_portable(path: &Path) -> Result<Recipe> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .map_err(err)?
        .take(history::PORTABLE_LIMIT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(err)?;
    if data.len() > history::PORTABLE_LIMIT {
        return Err("Settings file too large".into());
    }
    let v: Portable = serde_json::from_slice(&data).map_err(err)?;
    if v.settings.advanced.uses_depth() {
        return Err("Use a photo-specific named version for depth edits.".into());
    }
    if !(1..=CURRENT_RECIPE).contains(&v.grainstride) {
        return Err("Unsupported settings version".into());
    }
    if (v.grainstride == 9) != (advanced::uses_groups(&v.settings.advanced) && !v.settings.finish_process)
        || (v.grainstride == 10) != v.settings.finish_process
        || v.grouped != (v.grainstride == 10).then(|| advanced::uses_groups(&v.settings.advanced)) {
        return Err("Missing or incompatible mask groups in settings".into());
    }
    v.settings.validate()
}
fn write_portable(path: &Path, r: Recipe) -> Result<()> {
    if r.advanced.uses_depth() {
        return Err("Use a photo-specific named version for depth edits.".into());
    }
    if decode::extension(path) != "json" {
        return Err("Choose a new JSON filename".into());
    }
    let document = Portable {
        grainstride: r.storage_version(),
        grouped: r.finish_process.then(|| advanced::uses_groups(&r.advanced)),
        settings: r.validate()?,
    };
    let mut bytes = serde_json::to_vec_pretty(&document).map_err(err)?;
    if bytes.len() > history::PORTABLE_LIMIT {
        bytes = serde_json::to_vec(&document).map_err(err)?;
        if bytes.len() > history::PORTABLE_LIMIT {
            return Err("Settings file too large".into());
        }
    }
    let mut f = std::fs::File::create_new(path).map_err(err)?;
    f.write_all(&bytes).map_err(err)?;
    f.sync_all().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference() {
        assert_eq!(srgb(0.), 0);
        assert_eq!(srgb(1.), 65535);
        assert_eq!(srgb(0.18), 30235);
        let i = ImageBuffer::from_fn(20, 10, |x, y| Rgb([x as u16 * 1000, y as u16 * 1000, 1234]));
        let r = Recipe {
            turns: 1,
            ..Default::default()
        };
        let o = render(&i, r, 100);
        assert_eq!(o.dimensions(), (10, 20));
        assert_eq!(o[(0, 0)][1], srgb(9000. / 65535.));
        let crop = Recipe {
            crop: [0.1, 0., 0.2, 0.2],
            ..Default::default()
        };
        assert_eq!(render(&i, crop, 100).dimensions(), (14, 8));
    }
    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "grainstride05-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.ARW");
        std::fs::write(&file, b"mock").unwrap();
        let s = stamp(&file).unwrap();
        let db = dir.join("catalog.db");
        let recipe = Recipe {
            exposure: 0.7,
            shadows: 23.,
            temperature: 18.,
            turns: 3,
            ..Default::default()
        };
        persist(&catalog::open(&db).unwrap(), &file, s, recipe.clone()).unwrap();
        let c = catalog::open(&db).unwrap();
        let r = load(&c, &file, s).unwrap();
        assert_eq!(r, recipe);
        let src = ImageBuffer::from_fn(80, 60, |x, y| Rgb([x as u16 * 520, y as u16 * 520, 10000]));
        let p = dir.join("sample.tif");
        export(&p, &render(&src, r, 100)).unwrap();
        assert!(export(&p, &src).is_err());
        let read = image::open(&p).unwrap().into_rgb16();
        assert_eq!(read, render(&src, recipe, 100));
        persist(&c, &file, s, Default::default()).unwrap();
        assert_eq!(load(&c, &file, s).unwrap(), Recipe::default());
        drop(c);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "uses the five local public camera samples"]
    fn camera_families() {
        let files = decode::files(Path::new("samples")).unwrap();
        assert_eq!(files.len(), 5);
        for p in files {
            let src = decode::linear(&p, &Default::default()).unwrap();
            if decode::extension(&p) == "nef" {
                let dir =
                    std::env::temp_dir().join(format!("grainstride-nef-{}", std::process::id()));
                std::fs::create_dir(&dir).unwrap();
                let db = dir.join("catalog.db");
                let out = dir.join("test.tiff");
                let s = stamp(&p).unwrap();
                let recipe = Recipe {
                    advanced: serde_json::from_str(
                        r#"{"groups":{"version":1,"layers":[[7,{"kind":"Luminance","locked":true,"exposure":40}],[8,{"operation":2,"kind":"Color","locked":true}]]}}"#
                    ).unwrap(),
                    exposure: 0.25,
                    distortion: 28.,
                    ca_red: 18.,
                    ca_blue: -9.,
                    vignette: 11.,
                    horizontal: 7.,
                    vertical: -6.,
                    sharpening: 42.,
                    masking: 23.,
                    chroma: 48.,
                    luminance: 25.,
                    temperature: 5.,
                    shadows: 18.,
                    turns: 1,
                    angle: 1.5,
                    crop: [0.05, 0.02, 0.1, 0.02],
                    ..Default::default()
                };
                persist(&catalog::open(&db).unwrap(), &p, s, recipe.clone()).unwrap();
                let r = load(&catalog::open(&db).unwrap(), &p, s).unwrap();
                assert_eq!(r, recipe);
                let portable = dir.join("masks.json");
                write_portable(&portable, r.clone()).unwrap();
                assert_eq!(read_portable(&portable).unwrap(), r);
                let rendered = render(&src, r, u32::MAX);
                export(&out, &rendered).unwrap();
                let read = image::open(&out).unwrap();
                assert_eq!(read.color(), image::ColorType::Rgb16);
                assert!(read.into_rgb16() == rendered);
                let mut tiff =
                    tiff::decoder::Decoder::new(std::fs::File::open(&out).unwrap()).unwrap();
                assert!(
                    tiff.get_tag_u8_vec(tiff::tags::Tag::IccProfile)
                        .unwrap()
                        .len()
                        > 128
                );
                drop(tiff);
                assert_eq!(s, stamp(&p).unwrap());
                std::fs::remove_dir_all(dir).unwrap();
            }
            let proxy = render(&src, Recipe::default(), 420);
            assert!(proxy.as_raw().iter().any(|v| *v > 10000));
            let out =
                PathBuf::from("target").join(format!("reference-{}.png", decode::extension(&p)));
            image::DynamicImage::ImageRgb16(proxy)
                .into_rgb8()
                .save(out)
                .unwrap();
        }
    }
}
#[cfg(test)]
mod regression06 {
    use super::*;
    #[test]
    fn modern_portable_rejects_stripped_groups() {
        let dir = std::env::temp_dir().join(format!("fastbridge-portable-groups-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("grouped.json");
        let mut r = Recipe::default();
        r.advanced = serde_json::from_str(r#"{"groups":{"version":1,"layers":[[9,{"kind":"Linear","exposure":40}]]}}"#).unwrap();
        write_portable(&path, r.clone()).unwrap();
        assert_eq!(read_portable(&path).unwrap(), r);
        let mut doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        doc["settings"].as_object_mut().unwrap().remove("advanced");
        std::fs::write(&path, doc.to_string()).unwrap();
        assert!(read_portable(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn raster_recipes_and_native_pixels() {
        let dir = std::env::temp_dir().join(format!("grainstride-raster-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let db = dir.join("catalog.db");
        let recipe = Recipe {
            exposure: 0.65,
            finish_process: false,
            sharpening: 65.,
            radius: 1.7,
            detail: 33.,
            masking: 19.,
            luminance: 28.,
            chroma: 49.,
            distortion: 27.,
            ca_red: -4.,
            ca_blue: 5.,
            vignette: 11.,
            horizontal: -3.,
            vertical: 21.,
            temperature: 14.,
            angle: 3.,
            turns: 1,
            crop: [0.02, 0.12, 0., 0.04],
            ..Default::default()
        };
        let portable = dir.join("edit.json");
        write_portable(&portable, recipe.clone()).unwrap();
        assert!(write_portable(&portable, Recipe::default()).is_err());
        assert_eq!(read_portable(&portable).unwrap(), recipe);
        let mut v: Portable = serde_json::from_slice(&std::fs::read(&portable).unwrap()).unwrap();
        assert_eq!(v.grainstride, 7);
        v.grainstride = 9;
        std::fs::write(&portable, serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(read_portable(&portable).is_err(), "v9 requires mask groups");
        v.grainstride = CURRENT_RECIPE + 1;
        std::fs::write(&portable, serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(read_portable(&portable).is_err());
        std::fs::write(&portable, r#"{"grainstride":1,"settings":{"exposure":8}}"#).unwrap();
        assert!(read_portable(&portable).is_err());
        let img = image::RgbImage::from_fn(247, 153, |x, y| Rgb([x as u8, y as u8, (x + y) as u8]));
        for ext in ["jpg", "tiff", "png", "webp"] {
            let p = dir.join(format!("photo.{ext}"));
            img.save(&p).unwrap();
            let original = std::fs::read(&p).unwrap();
            let s = stamp(&p).unwrap();
            let src = decode::linear(&p, &Default::default()).unwrap();
            let full = render(&src, recipe.clone(), u32::MAX);
            assert!(
                native_tile(&src, recipe.clone(), [12, 23, 44, 55])
                    == image::imageops::crop_imm(&full, 12, 23, 44, 55).to_image()
            );
            let conn = catalog::open(&db).unwrap();
            let legacy = serde_json::json!({"version":1,"stamp":s,"recipe":recipe});
            conn.execute(
                "INSERT INTO recipes VALUES(?,?)",
                rusqlite::params![catalog::key(&p), legacy.to_string()],
            )
            .unwrap();
            sync_to(
                &conn,
                std::slice::from_ref(&p),
                Recipe::default(),
                [true, false, false, false, false, false],
            )
            .unwrap();
            let updated = Recipe {
                exposure: 0.,
                ..recipe.clone()
            };
            assert_eq!(load(&conn, &p, s).unwrap(), updated);
            persist(&conn, &p, s, Recipe::default()).unwrap();
            drop(conn);
            let conn = catalog::open(&db).unwrap();
            let rec = record(&conn, &p, s).unwrap();
            assert_eq!(rec.history, vec![recipe.clone(), updated]);
            assert_eq!(rec.recipe, Recipe::default());
            assert!(persist(&conn, &p, (s.0 + 1, s.1), recipe.clone()).is_err());
            assert_eq!(std::fs::read(&p).unwrap(), original);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
#[cfg(test)]
mod regression07 {
    use super::*;
    #[test]
    fn legacy_recipes_and_invalid_ranges() {
        let old: Recipe = serde_json::from_str(r#"{"temperature":0.0,"exposure":0.5}"#).unwrap();
        assert_eq!(
            old,
            Recipe {
                exposure: 0.5,
                soft_tone: false,
                display_chroma: false,
                camera_colour: false,
                refined_detail: false,
                process18: false,
                finish_process: false,
                ..Default::default()
            }
        );
        assert!(!detail::active(old));
        for (key, value) in [
            ("radius", 0.),
            ("distortion", -101.),
            ("ca_red", 110.),
            ("sharpening", 151.),
            ("masking", -1.),
            ("chroma", -1.),
            ("luminance", 111.),
            ("horizontal", 101.),
            ("detail", 101.),
        ] {
            let r: Recipe = serde_json::from_value(serde_json::json!({(key):value})).unwrap();
            assert!(r.validate().is_err(), "{key}");
        }
    }
    #[test]
    fn native_tiles_match_combined_render_on_edges_and_interior() {
        let image = Linear::from_fn(663, 719, |x, y| {
            Rgb(std::array::from_fn(|k| {
                ((x * 943 + y * 3709 + x * y * 17 + k as u32 * 7919) % 65536) as u16
            }))
        });
        let r = Recipe {
            turns: 1,
            angle: 5.,
            crop: [0.02, 0.07, 0.1, 0.03],
            distortion: 35.,
            horizontal: 20.,
            vertical: -60.,
            ca_red: 62.,
            ca_blue: -73.,
            vignette: 39.,
            sharpening: 73.,
            radius: 3.,
            masking: 11.,
            chroma: 73.,
            luminance: 32.,
            ..Default::default()
        };
        let full = render(&image, r.clone(), u32::MAX);
        let (w, h) = full.dimensions();
        for [x, y, a, b] in [
            [0, 0, 20, 20],
            [17, 14, 130, 501],
            [w - 51, h - 38, 51, 38],
            [1, 1, 1, 1],
        ] {
            let tile = native_tile(&image, r.clone(), [x, y, a, b]);
            assert!(
                tile == image::imageops::crop_imm(&full, x, y, a, b).to_image(),
                "{x},{y}"
            );
        }
    }
}
