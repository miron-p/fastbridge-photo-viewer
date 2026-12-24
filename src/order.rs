use super::*;
use std::collections::HashMap;
#[derive(Default, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Order {
    field: usize,
    reverse: bool,
}
#[derive(Default)]
struct Counts {
    filter: organize::Filter,
    revision: u64,
    len: usize,
    records: usize,
    values: std::collections::BTreeMap<String, usize>,
}
// Numeric identifiers are persisted in named layouts. Keep the original
// identifiers even when moving common choices up the menu.
const IMPORT_TIME: usize = 9;
const FILE_SIZE: usize = 10;
const MODIFIED: usize = 11;
const CREATED: usize = 12;
const FIELDS: [(usize, &str); 13] = [
    (1, "Filename"),
    (5, "Capture time"),
    (IMPORT_TIME, "Import time"),
    (MODIFIED, "Date modified"),
    (CREATED, "Date created"),
    (FILE_SIZE, "File size"),
    (2, "Type"),
    (3, "Rating"),
    (4, "Label"),
    (6, "Lens"),
    (7, "Camera"),
    (0, "Path"),
    (8, "Manual (drag thumbnails)"),
];

type Time = std::time::SystemTime;
type FileRows = HashMap<PathBuf, FileFacts>;
#[derive(Default)]
struct FileFacts {
    size: Option<u64>,
    modified: Option<Time>,
    created: Option<Time>,
    imported: Option<Time>,
}

// Match a verified receipt after rename but reject a replacement at the
// same path. No photo paths, sidecars or image data go into this table.
fn receipt_key(id: metadata::PhotoId) -> [u8; 32] {
    let mut key = [0; 32];
    for (bytes, value) in key.chunks_exact_mut(8).zip([id.0, id.1, id.2, id.3]) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
    key
}

#[derive(Default)]
pub(crate) struct ImportTimes(Vec<(metadata::PhotoId, i64)>);
impl ImportTimes {
    pub(crate) fn verified(&mut self, p: &Path, id: metadata::PhotoId) {
        if id.1 != 0
            && decode::supported(p)
            && let Some(nanos) = Time::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_nanos()).ok())
        {
            self.0.push((id, nanos));
        }
    }

    fn write(&self, db: &mut rusqlite::Connection) -> rusqlite::Result<()> {
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS import_times (identity BLOB PRIMARY KEY, ns INTEGER NOT NULL) WITHOUT ROWID")?;
        {
            let mut add = tx.prepare("INSERT OR REPLACE INTO import_times VALUES (?,?)")?;
            for &(id, time) in &self.0 {
                add.execute(rusqlite::params![receipt_key(id).as_slice(), time])?;
            }
        }
        tx.commit()
    }

    // One transaction on the import worker, never block browsing on a receipt.
    pub(crate) fn save(self) {
        if self.0.is_empty() {
            return;
        }
        #[cfg(not(test))]
        let db = desk::db();
        #[cfg(test)]
        let db = rusqlite::Connection::open_in_memory();
        if let Ok(mut db) = db {
            let _ = self.write(&mut db);
        }
    }
}

fn lookup_import(q: &mut rusqlite::Statement<'_>, id: metadata::PhotoId) -> Option<Time> {
    let ns = q
        .query_row([receipt_key(id).as_slice()], |r| r.get::<_, u64>(0))
        .ok()?;
    std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(ns))
}

#[derive(Default)]
pub struct Facts {
    files: FileRows,
    files_job: Option<mpsc::Receiver<(FileRows, bool)>>,
    checked_imports: bool,
    pub requested: bool,
    manual_ready: bool,
    counts: HashMap<usize, Counts>,
    pub manual: HashMap<PathBuf, usize>,
    rows: HashMap<PathBuf, [String; 5]>,
    job: Option<mpsc::Receiver<HashMap<PathBuf, [String; 5]>>>,
    job_cancel: Option<speed::Cancel>,
}
fn info(p: &Path) -> [String; 5] {
    use exif::{In, Tag};
    let file = std::fs::File::open(p).ok();
    let ex = file.and_then(|f| {
        crate::quick_exif::read(
            &mut std::io::BufReader::new(f),
            crate::quick_exif::Fields::Browse,
        )
    });
    [
        Tag::DateTimeOriginal,
        Tag::LensModel,
        Tag::Model,
        Tag::PhotographicSensitivity,
        Tag::FNumber,
    ]
    .map(|t| {
        ex.as_ref()
            .and_then(|e| e.get_field(t, In::PRIMARY))
            .map(|f| f.display_value().to_string().trim_matches('"').to_owned())
            .unwrap_or_default()
    })
}
impl Browser {
    pub fn order_menu(&mut self, ui: &mut egui::Ui) {
        self.sort_button(ui, "Sort");
    }
    pub(crate) fn sort_button(&mut self, ui: &mut egui::Ui, title: &str) {
        let order = &mut self.desk.captions.order;
        let old = *order;
        ui.menu_button(title, |ui| {
            for (field,label) in FIELDS {
                let response=ui.selectable_value(&mut order.field, field, label);
                if response.clicked() {
                    ui.close_menu();
                }
                if field==IMPORT_TIME {
                    response.on_hover_text("FastBridge import time when recorded. Other photos use file creation time when available.");
                }
            }
            ui.separator();
            for (reverse,label) in [(false,"Ascending"),(true,"Descending")] {
                if ui.selectable_value(&mut order.reverse, reverse,label).clicked(){ui.close_menu();}
            }
        });
        if order.field == 8 && (old.field != 8 || !self.nav.facts.manual_ready) {
            self.org.dirty = true;
            self.nav.facts.manual_ready = true;
            self.nav.facts.manual = desk::db()
                .and_then(|c| {
                    desk::get::<Vec<PathBuf>>(&c, &format!("manual:{}", self.nav.folder.display()))
                })
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(i, p)| (p, i))
                .collect();
        }
        if *order != old {
            self.org.dirty = true;
            self.nav.reveal = true;
        }
    }
    pub fn update_facts(&mut self, ctx: &egui::Context) {
        if self.nav.scan.is_some() || self.paths.is_empty() && self.org.all.is_none() {
            return;
        }
        let facts = &mut self.nav.facts;
        let field = self.desk.captions.order.field;
        let other_facts = (5..=7).contains(&field)
            || facts.requested
            || !self.org.filter.facets.is_empty()
            || self.desk.details
                && self
                    .desk
                    .captions
                    .columns
                    .iter()
                    .any(|&v| (2..=6).contains(&v))
            || self.desk.captions.extra == desk::Caption::Camera
            || self.desk.captions.second == desk::Caption::Camera;
        if !other_facts
            && !(self.org.filter.search_metadata && !self.org.filter.text.trim().is_empty())
        {
            if let Some(cancel) = facts.job_cancel.take() {
                speed::stop(&cancel);
                facts.job = None;
            }
        }
        if let Some(rx) = &facts.files_job {
            match rx.try_recv() {
                Ok((rows, imports)) => {
                    facts.files = rows;
                    facts.checked_imports = imports;
                    facts.files_job = None;
                    self.org.dirty |= (IMPORT_TIME..=CREATED).contains(&field);
                }
                Err(mpsc::TryRecvError::Disconnected) => facts.files_job = None,
                _ => {}
            }
        }
        if facts.files_job.is_none()
            && (IMPORT_TIME..=CREATED).contains(&field)
            && (facts.files.is_empty() || field == IMPORT_TIME && !facts.checked_imports)
        {
            let paths = self.org.all.as_ref().unwrap_or(&self.paths).clone();
            if paths.is_empty() {
                return;
            }
            let cancel = self.nav.fact_cancel.clone();
            let ctx = ctx.clone();
            let (tx, rx) = mpsc::channel();
            facts.files_job = Some(rx);
            std::thread::spawn(move || {
                speed::background_io();
                let imports = field == IMPORT_TIME;
                let db = imports.then(desk::db).and_then(Result::ok);
                let mut query = db.as_ref().and_then(|db| {
                    db.prepare("SELECT ns FROM import_times WHERE identity=?")
                        .ok()
                });
                let mut rows = HashMap::with_capacity(paths.len());
                for path in paths {
                    if speed::cancelled(&cancel) {
                        return;
                    }
                    let meta = path.metadata().ok();
                    let imported = query
                        .as_mut()
                        .and_then(|q| lookup_import(q, develop::file_id(&path).ok()?));
                    rows.insert(
                        path,
                        FileFacts {
                            size: meta.as_ref().map(|m| m.len()),
                            modified: meta.as_ref().and_then(|m| m.modified().ok()),
                            created: meta.as_ref().and_then(|m| m.created().ok()),
                            imported,
                        },
                    );
                }
                let _ = tx.send((rows, imports));
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &facts.job {
            match rx.try_recv() {
                Ok(map) => {
                    facts.rows = map;
                    facts.job = None;
                    facts.job_cancel = None;
                    self.org.dirty = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    facts.job = None;
                    facts.job_cancel = None;
                }
                _ => {}
            }
        } else if facts.rows.is_empty()
            && ((5..=7).contains(&self.desk.captions.order.field)
                || facts.requested
                || self.org.filter.search_metadata && !self.org.filter.text.trim().is_empty()
                || !self.org.filter.facets.is_empty()
                || self.desk.details
                    && self
                        .desk
                        .captions
                        .columns
                        .iter()
                        .any(|&v| (2..=6).contains(&v))
                || self.desk.captions.extra == desk::Caption::Camera
                || self.desk.captions.second == desk::Caption::Camera)
        {
            let paths = self.org.all.as_ref().unwrap_or(&self.paths).clone();
            let (tx, rx) = mpsc::channel();
            facts.job = Some(rx);
            let ctx = ctx.clone();
            let cancel = self.nav.fact_cancel.clone();
            let job_cancel = speed::Cancel::default();
            facts.job_cancel = Some(job_cancel.clone());
            std::thread::spawn(move || {
                speed::background_io();
                let connection = desk::db().ok();
                let mut map = HashMap::new();
                for p in paths {
                    if speed::cancelled(&cancel) || speed::cancelled(&job_cancel) {
                        return;
                    }
                    let mut v = info(&p);
                    if let Some(date) = connection
                        .as_ref()
                        .and_then(|c| metadata::capture_override(c, &p).ok().flatten())
                    {
                        v[0] = date;
                    }
                    map.insert(p, v);
                }
                let _ = tx.send(map);
                ctx.request_repaint();
            });
        }
    }
}
impl Facts {
    pub(crate) fn search(&self, p: &Path, query: &str) -> bool {
        self.rows
            .get(p)
            .is_some_and(|row| row.iter().any(|value| value.to_lowercase().contains(query)))
    }
    pub(crate) fn loading(&self) -> bool {
        self.job.is_some() || self.files_job.is_some()
    }
    pub fn caption(&self, p: &Path) -> String {
        self.rows
            .get(p)
            .map(|a| {
                a.iter()
                    .filter(|x| !x.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("   ·   ")
            })
            .unwrap_or_default()
    }
}
impl Order {
    pub(crate) fn uses_marks(self) -> bool {
        matches!(self.field, 3 | 4)
    }
    pub fn active(self) -> bool {
        self != Self::default()
    }
    pub fn sort(self, paths: &mut [PathBuf], org: &organize::Organizer, facts: &Facts) {
        // Missing timestamps always come last. Equal keys retain folder
        // order in either direction, including bursts captured in one second.
        fn by_value<T: Ord>(
            paths: &mut [PathBuf],
            reverse: bool,
            key: impl Fn(&Path) -> Option<T>,
        ) {
            if reverse {
                paths.sort_by_cached_key(|p| std::cmp::Reverse(key(p)));
            } else {
                paths.sort_by_cached_key(|p| {
                    let value = key(p);
                    (value.is_none(), value)
                });
            }
        }
        match self.field {
            IMPORT_TIME | MODIFIED | CREATED => {
                return by_value(paths, self.reverse, |p| {
                    let row = facts.files.get(p)?;
                    match self.field {
                        IMPORT_TIME => row.imported.or(row.created),
                        MODIFIED => row.modified,
                        _ => row.created,
                    }
                });
            }
            FILE_SIZE => return by_value(paths, self.reverse, |p| facts.files.get(p)?.size),
            5 => {
                return by_value(paths, self.reverse, |p| {
                    let capture = &facts.rows.get(p)?[0];
                    // EXIF dates, displayed dates and local overrides use different separators.
                    let digits: String = capture
                        .chars()
                        .filter(char::is_ascii_digit)
                        .take(14)
                        .collect();
                    (digits.len() >= 8).then_some(digits)
                });
            }
            1 => paths.sort_by_cached_key(|p| name(p).to_lowercase()),
            2 => paths.sort_by_cached_key(|p| decode::extension(p).to_ascii_lowercase()),
            3 => paths.sort_by_key(|p| org.mark(p).map_or(0, |m| m.rating())),
            4 => paths.sort_by_cached_key(|p| org.mark(p).map(|m| m.label.clone())),
            8 => paths.sort_by_key(|p| facts.manual.get(p).copied().unwrap_or(usize::MAX)),
            6..=7 => {
                paths.sort_by_cached_key(|p| facts.rows.get(p).map(|v| v[self.field - 5].clone()))
            }
            _ => {}
        }
        if self.reverse {
            paths.reverse();
        }
    }
}

pub(crate) const COLS: [&str; 10] = [
    "Type", "Folder", "Date", "Lens", "Camera", "ISO", "Aperture", "Stars", "Label", "Keywords",
];
pub fn columns_ui(ui: &mut egui::Ui, cols: &mut Vec<usize>) {
    ui.collapsing("Details columns", |ui| {
        cols.retain(|i| *i < COLS.len());
        let mut remove = None;
        for i in 0..cols.len() {
            ui.horizontal(|ui| {
                ui.label(COLS[cols[i]]);
                if ui.small_button("↑").clicked() && i > 0 {
                    cols.swap(i, i - 1);
                }
                if ui.small_button("↓").clicked() && i + 1 < cols.len() {
                    cols.swap(i, i + 1);
                }
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            cols.remove(i);
        }
        for (i, label) in COLS.iter().enumerate() {
            if !cols.contains(&i) && ui.button(format!("+ {label}")).clicked() {
                cols.push(i);
            }
        }
    });
}
impl Order {
    pub(crate) fn valid_layout(self, columns: &[usize]) -> bool {
        self.field <= CREATED
            && columns.len() <= COLS.len()
            && columns
                .iter()
                .enumerate()
                .all(|(i, k)| *k < COLS.len() && !columns[..i].contains(k))
    }
    pub fn manual(self) -> bool {
        self.field == 8
    }
}
impl Facts {
    fn value(&self, p: &Path, k: usize, m: Option<&catalog::Mark>) -> String {
        let v = match k {
            0 => decode::extension(p).to_uppercase(),
            1 => p.parent().map(name).unwrap_or_default(),
            2..=6 => self
                .rows
                .get(p)
                .map(|row| {
                    if k == 2 {
                        row[0].split_whitespace().next().unwrap_or_default().into()
                    } else {
                        row[k - 2].clone()
                    }
                })
                .unwrap_or_default(),
            7 => m.map_or(0, |m| m.rating()).to_string(),
            8 => m.map(|m| m.label.clone()).unwrap_or_default(),
            9 => m.map(|m| m.keywords.join(", ")).unwrap_or_default(),
            _ => String::new(),
        };
        if v.is_empty() { "Unknown".into() } else { v }
    }
    pub fn columns(&self, p: &Path, keys: &[usize], m: Option<&catalog::Mark>) -> Vec<String> {
        keys.iter()
            .filter(|&&k| k < COLS.len())
            .map(|&k| format!("{} {}", COLS[k], self.value(p, k, m)))
            .collect()
    }
    pub fn accept(&self, p: &Path, filters: &[(usize, String)]) -> bool {
        filters.iter().enumerate().all(|(i, (key, _))| {
            filters[..i].iter().any(|(k, _)| k == key) || {
                let v = self.value(p, *key, None);
                filters.iter().any(|(k, t)| k == key && *t == v)
            }
        })
    }
}
impl Browser {
    pub fn facets_ui(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Camera and file filters", |ui| {
            let facts = &mut self.nav.facts;
            facts.requested = true;
            if facts.rows.is_empty() && !self.paths.is_empty() {
                ui.small("Reading EXIF on demand…");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(300));
            }
            ui.small("Any checked value within a field. Match all fields.");
            for k in [0, 5, 3, 6, 2] {
                ui.collapsing(COLS[k], |ui| {
                    let len = self.org.all.as_ref().unwrap_or(&self.paths).len();
                    if !facts.counts.get(&k).is_some_and(|c| {
                        c.revision == self.org.tag_revision
                            && c.len == len
                            && c.records == facts.rows.len()
                            && c.filter == self.org.filter
                    }) {
                        let mut counts = std::collections::BTreeMap::new();
                        let mut other = self.org.filter.clone();
                        other.facets.retain(|(f, _)| *f != k);
                        other.text = other.text.trim().to_lowercase();
                        other.keyword = other.keyword.trim().to_lowercase();
                        let mut basic = other.clone();
                        basic.text.clear();
                        let empty = catalog::Mark::default();
                        for path in self.org.all.as_ref().unwrap_or(&self.paths) {
                            let mark = self.org.mark(path).unwrap_or(&empty);
                            if other.matches_search(
                                &basic,
                                path,
                                mark,
                                facts,
                                other.uses_edits() && self.store.edits.contains(path),
                            ) && facts.accept(path, &other.facets)
                            {
                                *counts.entry(facts.value(path, k, None)).or_insert(0usize) += 1;
                            }
                        }
                        for (f, v) in &self.org.filter.facets {
                            if *f == k {
                                counts.entry(v.clone()).or_default();
                            }
                        }
                        facts.counts.insert(
                            k,
                            Counts {
                                filter: self.org.filter.clone(),
                                revision: self.org.tag_revision,
                                len,
                                records: facts.rows.len(),
                                values: counts,
                            },
                        );
                    }
                    let counts = &facts.counts[&k].values;
                    egui::ScrollArea::vertical()
                        .id_salt(k)
                        .max_height(140.)
                        .show(ui, |ui| {
                            for (v, n) in counts {
                                let pair = (k, v.clone());
                                let filters = &mut self.org.filter.facets;
                                let mut selected = filters.contains(&pair);
                                if ui.checkbox(&mut selected, format!("{v} ({n})")).changed() {
                                    if selected {
                                        filters.push(pair);
                                    } else {
                                        filters.retain(|p| p != &pair);
                                    }
                                    self.org.dirty = true;
                                }
                            }
                        });
                });
            }
        });
    }
    pub fn manual_move(&mut self, src: PathBuf, dst: usize) {
        let Some(from) = self.paths.iter().position(|p| p == &src) else {
            return;
        };
        if from == dst {
            return;
        }
        let mut reordered = self.paths.clone();
        reordered.remove(from);
        reordered.insert(dst, src);
        if self.desk.captions.order.reverse {
            reordered.reverse();
        }
        let mut paths = self.org.all.as_ref().unwrap_or(&self.paths).clone();
        paths.sort_by_key(|p| self.nav.facts.manual.get(p).copied().unwrap_or(usize::MAX));
        merge_visible(&mut paths, reordered);
        if let Err(e) = desk::db()
            .and_then(|c| desk::put(&c, &format!("manual:{}", self.nav.folder.display()), &paths))
        {
            self.desk.message = e;
            return;
        }
        self.nav.facts.manual = paths.into_iter().enumerate().map(|(i, p)| (p, i)).collect();
        self.org.dirty = true;
    }
}
#[test]
fn rejected_rating_is_below_unrated_and_shown_as_minus_one() {
    let rejected = catalog::Mark { stars: 4, reject: true, ..Default::default() };
    let unrated = catalog::Mark::default();
    assert!(rejected.rating() < unrated.rating());
    assert_eq!(Facts::default().value(Path::new("photo.nef"), 7, Some(&rejected)), "-1");
}
#[test]
fn matching_facets() {
    let p = PathBuf::from("a.cr2");
    let facts = Facts::default();
    assert!(facts.accept(&p, &[(0, "ARW".into()), (0, "CR2".into())]));
    assert!(!facts.accept(&p, &[(0, "CR2".into()), (5, "400".into())]));
}

#[test]
fn metadata_search_combines_with_existing_criteria() {
    let path = PathBuf::from("photo.nef");
    let mut facts = Facts::default();
    facts.rows.insert(
        path.clone(),
        [
            "2024:05:01".into(),
            "Nikkor 50".into(),
            "Nikon Z f".into(),
            "400".into(),
            "2.8".into(),
        ],
    );
    let mark = catalog::Mark {
        stars: 4,
        keywords: vec!["portrait".into()],
        ..Default::default()
    };
    let mut filter = organize::Filter::default();
    filter.text = "nikon".into();
    let mut basic = filter.clone();
    basic.text.clear();
    assert!(!filter.matches_search(&basic, &path, &mark, &facts, false));
    filter.search_metadata = true;
    assert!(filter.matches_search(&basic, &path, &mark, &facts, false));
    assert!(facts.accept(&path, &[(0, "NEF".into()), (3, "Nikkor 50".into())]));
    assert!(!facts.accept(&path, &[(0, "JPG".into()), (3, "Nikkor 50".into())]));
    filter.text = "portrait".into();
    assert!(filter.matches_search(&basic, &path, &mark, &facts, false));
}
fn merge_visible(all: &mut [PathBuf], moved: Vec<PathBuf>) {
    let visible: std::collections::HashSet<_> = moved.iter().cloned().collect();
    let slots = all.iter_mut().filter(|p| visible.contains(*p));
    for (slot, next) in slots.zip(moved) {
        *slot = next;
    }
}
#[test]
fn filtered_reorder_preserves_hidden_slots() {
    let mut all = ["a", "hidden", "b", "c"].map(PathBuf::from);
    merge_visible(&mut all, vec!["c".into(), "a".into(), "b".into()]);
    assert_eq!(all, ["c", "hidden", "a", "b"].map(PathBuf::from));
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    #[test]
    fn import_index_rejects_replaced_files_and_sidecars() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let mut ledger = ImportTimes::default();
        let id = (1, 2, 3, 4);
        ledger.verified(Path::new("IMG.NEF"), id);
        ledger.verified(Path::new("IMG.xmp"), (1, 3, 3, 4));
        ledger.verified(Path::new("IMG.jpg"), (1, 0, 3, 4));
        assert_eq!(ledger.0.len(), 1);
        ledger.write(&mut db).unwrap();
        let mut query = db
            .prepare("SELECT ns FROM import_times WHERE identity=?")
            .unwrap();
        assert_eq!(
            lookup_import(&mut query, id)
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            ledger.0[0].1 as u128
        );
        for changed in [(1, 3, 3, 4), (1, 2, 3, 5), (2, 2, 3, 4), (1, 2, 4, 4)] {
            assert_eq!(lookup_import(&mut query, changed), None);
        }
    }

    #[test]
    fn import_time_prefers_receipts_and_unavailable_dates_stay_last() {
        let org = organize::Organizer::isolated(egui::Context::default());
        let initial = ["z.nef", "a.nef", "m.nef"].map(PathBuf::from);
        let mut facts = Facts::default();
        let early = std::time::UNIX_EPOCH;
        let mid = early + std::time::Duration::from_secs(10);
        let late = early + std::time::Duration::from_secs(20);
        facts.files.insert(
            initial[0].clone(),
            FileFacts {
                size: Some(1024),
                created: Some(early),
                modified: Some(early),
                imported: Some(late),
            },
        );
        facts.files.insert(
            initial[1].clone(),
            FileFacts {
                size: Some(21),
                created: Some(mid),
                modified: Some(mid),
                imported: None,
            },
        );
        for (i, capture) in ["2026-03-01T04:30:00", "2026:03:01 02:10:00"]
            .iter()
            .enumerate()
        {
            let mut row: [String; 5] = Default::default();
            row[0] = capture.to_string();
            facts.rows.insert(initial[i].clone(), row);
        }
        for (field, first) in [
            (IMPORT_TIME, 1),
            (FILE_SIZE, 1),
            (MODIFIED, 0),
            (CREATED, 0),
            (5, 1),
        ] {
            for reverse in [false, true] {
                let mut paths = initial.clone();
                Order { field, reverse }.sort(&mut paths, &org, &facts);
                assert_eq!(paths[0], initial[if reverse { 1 - first } else { first }]);
                assert_eq!(paths[2], initial[2]);
            }
        }
        let mut paths = initial.clone();
        Order {
            field: 1,
            reverse: false,
        }
        .sort(&mut paths, &org, &facts);
        assert_eq!(paths, ["a.nef", "m.nef", "z.nef"].map(PathBuf::from));
    }
    #[test]
    fn all_sort_fields_survive_layout_serialization() {
        for (field, _) in FIELDS {
            let order = Order {
                field,
                reverse: true,
            };
            let saved = serde_json::to_string(&order).unwrap();
            let loaded: Order = serde_json::from_str(&saved).unwrap();
            assert!(loaded == order && loaded.valid_layout(&[1, 2]));
            assert_eq!(loaded.manual(), field == 8);
        }
        assert!(
            !Order {
                field: CREATED + 1,
                reverse: false
            }
            .valid_layout(&[])
        );
    }
}
