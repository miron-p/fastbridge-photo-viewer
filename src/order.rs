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
#[derive(Default)]
pub struct Facts {
    pub requested: bool,
    manual_ready: bool,
    counts: HashMap<usize, Counts>,
    pub manual: HashMap<PathBuf, usize>,
    rows: HashMap<PathBuf, [String; 5]>,
    job: Option<mpsc::Receiver<HashMap<PathBuf, [String; 5]>>>,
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
        let order = &mut self.desk.captions.order;
        let old = *order;
        ui.menu_button("Sort", |ui| {
            for (i, s) in [
                "Path",
                "Filename",
                "Type",
                "Rating",
                "Label",
                "Capture time",
                "Lens",
                "Camera",
                "Manual (drag thumbnails)",
            ]
            .iter()
            .enumerate()
            {
                ui.selectable_value(&mut order.field, i, *s);
            }
            ui.checkbox(&mut order.reverse, "Descending");
            ui.small("Camera fields are read in the background on demand.");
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
        if let Some(rx) = &facts.job {
            match rx.try_recv() {
                Ok(map) => {
                    facts.rows = map;
                    facts.job = None;
                    self.org.dirty = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => facts.job = None,
                _ => {}
            }
        } else if facts.rows.is_empty()
            && ((5..=7).contains(&self.desk.captions.order.field)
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
                || self.desk.captions.second == desk::Caption::Camera)
        {
            let paths = self.org.all.as_ref().unwrap_or(&self.paths).clone();
            let (tx, rx) = mpsc::channel();
            facts.job = Some(rx);
            let ctx = ctx.clone();
            let cancel = self.nav.fact_cancel.clone();
            std::thread::spawn(move || {
                speed::background_io();
                let connection = desk::db().ok();
                let mut map = HashMap::new();
                for p in paths {
                    if speed::cancelled(&cancel) {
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
    pub(crate) fn loading(&self) -> bool {
        self.job.is_some()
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
        match self.field {
            1 => paths.sort_by_cached_key(|p| name(p).to_lowercase()),
            2 => paths.sort_by_cached_key(|p| decode::extension(p).to_ascii_lowercase()),
            3 => paths.sort_by_key(|p| org.mark(p).map_or(0, |m| m.stars)),
            4 => paths.sort_by_cached_key(|p| org.mark(p).map(|m| m.label.clone())),
            8 => paths.sort_by_key(|p| facts.manual.get(p).copied().unwrap_or(usize::MAX)),
            5..=7 => {
                paths.sort_by_cached_key(|p| facts.rows.get(p).map(|v| v[self.field - 5].clone()))
            }
            _ => {}
        }
        if self.reverse {
            paths.reverse();
        }
    }
}

const COLS: [&str; 10] = [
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
        self.field <= 8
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
            7 => m.map_or(0, |m| m.stars).to_string(),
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
                        let empty = catalog::Mark::default();
                        for path in self.org.all.as_ref().unwrap_or(&self.paths) {
                            if other.matches(path, self.org.mark(path).unwrap_or(&empty))
                                && facts.accept(path, &other.facets)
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
fn matching_facets() {
    let p = PathBuf::from("a.cr2");
    let facts = Facts::default();
    assert!(facts.accept(&p, &[(0, "ARW".into()), (0, "CR2".into())]));
    assert!(!facts.accept(&p, &[(0, "CR2".into()), (5, "400".into())]));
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
