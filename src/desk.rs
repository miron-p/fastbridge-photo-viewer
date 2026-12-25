use super::*;
#[path = "desk_actions.rs"]
mod actions;
#[path = "maintenance.rs"]
mod maintenance;
#[path = "productivity.rs"]
mod productivity;
use crate::browser_ui::edited_badge;

pub(crate) struct WorkingOutputChoice {
    snapshot: Vec<crate::working_set::Pick>,
    selected: Vec<bool>,
    route_named: bool,
}
impl WorkingOutputChoice {
    fn new(snapshot: Vec<crate::working_set::Pick>, route_named: bool) -> Self {
        let selected = vec![true; snapshot.len()];
        Self {
            snapshot,
            selected,
            route_named,
        }
    }
    fn chosen(&self) -> Vec<crate::working_set::Pick> {
        self.snapshot
            .iter()
            .zip(&self.selected)
            .filter_map(|(p, selected)| selected.then(|| p.clone()))
            .collect()
    }
}

#[test]
fn working_output_choice_keeps_order_and_distinct_versions() {
    use crate::working_set::{CopyVersion, Pick};
    let path = std::path::PathBuf::from("photo.jpg");
    let picks = vec![
        Pick {
            path: path.clone(),
            version: None,
        },
        Pick {
            path: path.clone(),
            version: Some(CopyVersion {
                label: "B&W".into(),
                id: "one".into(),
                digest: 1,
            }),
        },
        Pick {
            path,
            version: Some(CopyVersion {
                label: "Colour".into(),
                id: "two".into(),
                digest: 2,
            }),
        },
    ];
    let mut choice = WorkingOutputChoice::new(picks.clone(), false);
    choice.selected[1] = false;
    assert_eq!(choice.chosen(), vec![picks[0].clone(), picks[2].clone()]);
    choice.selected.fill(false);
    assert!(choice.chosen().is_empty());
    choice.selected.fill(true);
    assert_eq!(choice.chosen(), picks);
}

fn plain_develop_key(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Key { key: egui::Key::D, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none())
}

fn collection_source_label(name: &str) -> String {
    format!("Collection: {name}")
}

fn collection_scope_name(label: &str) -> &str {
    label.strip_prefix("Collection: ").unwrap_or(label)
}

#[test]
fn collection_scope_identity_keeps_the_full_name() {
    let name = "Collection: family";
    let label = collection_source_label(name);
    assert_eq!(collection_scope_name(&label), name);
    assert_ne!(label, collection_source_label("family"));
}

#[test]
fn develop_shortcut_uses_press_modifiers() {
    let press = |modifiers, repeat| egui::Event::Key {
        key: egui::Key::D,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers,
    };
    assert!(plain_develop_key(&press(egui::Modifiers::NONE, false)));
    assert!(!plain_develop_key(&press(egui::Modifiers::ALT, false)));
    assert!(!plain_develop_key(&press(egui::Modifiers::NONE, true)));
}
use actions::Slides;
use egui::{Key, Modifiers, Ui, vec2};
use hotkeys::TabAction;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

// Adapter selection precedes window creation. Never run schema creation,
// block on a busy profile or load the full preferences on this path.
#[cfg(windows)]
pub(crate) fn prefer_vulkan() -> bool {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Graphics {
        prefer_vulkan: bool,
    }
    let Some(path) = catalog::location() else {
        return false;
    };
    let Ok(db) = catalog::connect(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return false;
    };
    db.busy_timeout(std::time::Duration::ZERO).is_ok()
        && get::<Graphics>(&db, "prefs").is_ok_and(|p| p.prefer_vulkan)
}
pub fn db() -> Result<Connection, String> {
    catalog::open(&catalog::location().ok_or("No catalog location")?)
}
pub fn get<T: serde::de::DeserializeOwned + Default>(c: &Connection, k: &str) -> Result<T, String> {
    let v: Option<String> = c
        .query_row("SELECT v FROM browser04 WHERE k=?", [k], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    match v {
        Some(v) => serde_json::from_str(&v).map_err(|e| e.to_string()),
        None => Ok(T::default()),
    }
}
pub fn put(c: &Connection, k: &str, v: &impl Serialize) -> Result<(), String> {
    let s = serde_json::to_string(v).map_err(|e| e.to_string())?;
    c.execute("INSERT OR REPLACE INTO browser04 VALUES (?,?)", [k, &s])
        .map_err(|e| e.to_string())?;
    Ok(())
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Layout {
    preset: Workspace,
    captions: Captions,
    details: bool,
    dock: dock::Dock,
    focus: bool,
    film: bool,
    hidden: bool,
    edge: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review_options: Option<ReviewOptions>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ReviewOptions {
    pub quad: bool,
    pub independent: bool,
    pub survey: bool,
    pub linked: bool,
    pub follow_loupe: bool,
    pub zoom: u8,
}

impl Layout {
    pub(crate) fn for_view(base: usize, options: &str) -> Self {
        serde_json::from_str::<Self>(options)
            .ok()
            .filter(Self::valid)
            .unwrap_or_else(|| {
                Workspace::ORDER
                    .get(base)
                    .copied()
                    .unwrap_or_default()
                    .layout()
            })
    }
    pub(crate) fn sketch(&self, ui: &mut Ui, base: usize, rect: egui::Rect) {
        use egui::{Align2, FontId, Rect};
        let paint = ui.painter_at(rect);
        let fg = ui.visuals().text_color();
        let tile = ui.visuals().widgets.inactive.bg_fill;
        let accent = ui.visuals().selection.bg_fill;
        let block = |r: Rect, selected: bool| {
            if r.width() > 2. && r.height() > 2. {
                paint.rect_filled(r.shrink(1.), 2., if selected { accent } else { tile });
            }
        };
        let grid = |r: Rect, cols: usize, rows: usize| {
            let step = r.size() / vec2(cols as f32, rows as f32);
            for y in 0..rows {
                for x in 0..cols {
                    block(
                        Rect::from_min_size(
                            r.min + vec2(x as f32 * step.x, y as f32 * step.y),
                            step,
                        ),
                        x == 0 && y == 0,
                    );
                }
            }
        };
        let mut area = rect.shrink(4.);
        let o = self.review_options.unwrap_or_default();
        if base == 8 {
            grid(area, 2, if o.quad { 2 } else { 1 });
            return;
        }
        if base == 9 {
            if o.survey {
                grid(area, 3, 3);
            } else {
                for i in [-2i32, 2, -1, 1, 0] {
                    let center = area.center() + vec2(area.width() * 0.16 * i as f32, 0.);
                    let size = area.size() * vec2(0.35, 1.) * (1. - 0.16 * i.abs() as f32);
                    let card = Rect::from_center_size(center, size);
                    paint.rect_filled(card, 2., ui.visuals().extreme_bg_color);
                    block(card, i == 0);
                }
            }
            return;
        }
        let width = ui.ctx().screen_rect().width().max(540.);
        let scale = area.width() / width;
        if !self.hidden {
            for (side, (w, split, labels)) in self
                .dock
                .sketch_sides(self.focus, width)
                .into_iter()
                .enumerate()
            {
                if labels == [None, None] {
                    continue;
                }
                let mut col = area;
                let extent = (scale * w).min(rect.width() * 0.36);
                if side == 0 {
                    col.max.x = area.left() + extent;
                    area.min.x = col.right() + 2.;
                } else {
                    col.min.x = area.right() - extent;
                    area.max.x = col.left() - 2.;
                }
                let divided = labels.iter().all(Option::is_some);
                for (i, label) in labels.into_iter().enumerate() {
                    let Some(label) = label else { continue };
                    let mut r = col;
                    if divided {
                        let y = col.top() + split * col.height();
                        if i == 0 {
                            r.max.y = y;
                        } else {
                            r.min.y = y;
                        }
                    }
                    block(r, false);
                    if r.height() > 14. && r.width() > label.len() as f32 * 5.5 + 4. {
                        paint.text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            label,
                            FontId::proportional(10.),
                            fg,
                        );
                    }
                }
            }
        }
        if self.focus {
            if self.film && !self.hidden {
                let mut strip = area;
                strip.min.y = area.bottom() - area.height() * 0.22;
                grid(strip, (strip.width() / 22.).round().max(1.) as usize, 1);
                area.max.y = strip.top() - 2.;
            }
            block(area, true);
        } else if self.details {
            grid(area, 1, 5);
        } else {
            let cols = (area.width() / (scale * self.edge)).floor().clamp(1., 16.) as usize;
            grid(
                area,
                cols,
                (area.height() / (scale * self.edge)).ceil().clamp(1., 6.) as usize,
            );
        }
    }
    pub(crate) fn valid(&self) -> bool {
        (90.0..=300.0).contains(&self.edge)
            && self.captions.order.valid_layout(&self.captions.columns)
            && self.dock.valid_layout()
            && self.review_options.is_none_or(|o| o.zoom <= 2)
    }
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            preset: Default::default(),
            captions: Default::default(),
            dock: Default::default(),
            details: false,
            focus: false,
            film: false,
            review_options: None,
            hidden: false,
            edge: 155.,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Captions {
    pub order: order::Order,
    pub columns: Vec<usize>,
    pub only: bool,
    pub tiles: bool,
    pub compact_grid: bool,
    pub list: bool,
    pub filename: bool,
    pub badges: bool,
    pub advance: bool,
    pub extra: Caption,
    pub second: Caption,
    pub hover_info: bool,
    pub hide_empty: bool,
    pub metadata_view: u8,
    pub metadata_fields: MetadataFields,
    pub serial_export: bool,
    pub warm_raw: bool,
    pub preview_quality: u8,
}
impl Default for Captions {
    fn default() -> Self {
        Self {
            order: Default::default(),
            columns: vec![0, 1],
            only: false,
            tiles: true,
            compact_grid: false,
            list: false,
            filename: true,
            badges: true,
            advance: false,
            extra: Caption::None,
            second: Caption::None,
            hover_info: true,
            hide_empty: true,
            metadata_view: 0,
            metadata_fields: Default::default(),
            serial_export: false,
            warm_raw: true,
            preview_quality: 0,
        }
    }
}
/// Display choices use only information already loaded for the selected photo.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct MetadataFields {
    pub filename: bool,
    pub file_type: bool,
    pub dimensions: bool,
    pub exposure: bool,
    pub adjusted: bool,
}
impl Default for MetadataFields {
    fn default() -> Self {
        Self {
            filename: true,
            file_type: true,
            dimensions: true,
            exposure: true,
            adjusted: true,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Caption {
    None,
    Folder,
    Format,
    Keywords,
    Camera,
    Label,
}
impl Captions {
    pub(crate) fn preview_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (id, label, tip) in [
                (
                    0,
                    "Auto",
                    "Small in Browse, large in Review and on high DPI",
                ),
                (
                    1,
                    "Fast",
                    "Prefer the embedded RAW preview at up to 1024 px in Browse",
                ),
                (
                    2,
                    "HQ",
                    "Develop unpaired RAW files on demand. Up to 2560 px. Uses more CPU and memory.",
                ),
            ] {
                ui.selectable_value(&mut self.preview_quality, id, label)
                    .on_hover_text(tip);
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, keys: &crate::hotkeys::Keys) {
        ui.checkbox(
            &mut self.only,
            format!("Thumbnails Only   {}", keys.tab_hint(TabAction::Thumbnails)),
        );
        ui.checkbox(&mut self.tiles, "Show tile backgrounds");
        ui.checkbox(&mut self.filename, "Show filenames");
        ui.checkbox(&mut self.advance, "Advance after keyboard rating or reject");
        ui.checkbox(&mut self.badges, "Show ratings, labels and edit badges");
        order::columns_ui(ui, &mut self.columns);
        ui.checkbox(&mut self.hover_info, "Show details on hover");
        for (i, field) in [&mut self.extra, &mut self.second].into_iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.label(["First caption", "Second caption"][i]);
                ui.horizontal_wrapped(|ui| {
                    for (v, s) in [
                        (Caption::None, "None"),
                        (Caption::Folder, "Folder"),
                        (Caption::Format, "File type"),
                        (Caption::Keywords, "Keywords"),
                        (Caption::Camera, "Camera / lens / time"),
                        (Caption::Label, "Label"),
                    ] {
                        ui.selectable_value(field, v, s);
                    }
                });
            });
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraPrefs {
    pub compact: bool,
    pub filenames: bool,
    pub shadows: bool,
    pub highlights: bool,
    pub alt_preview: bool,
    pub loupe_size: u32,
    pub split_loupe: bool,
    pub focus_strength: u8,
    pub pen_pressure: bool,
    pub mask_overlay: usize,
    pub keep_overlay_on_adjustment: bool,
    pub show_detail: bool,
    pub show_optics: bool,
    pub show_grid: bool,
    pub gpu: bool,
    pub clipping: bool,
    pub adaptive: bool,
    pub edge: u32,
}
impl Default for CameraPrefs {
    fn default() -> Self {
        Self {
            shadows: false,
            compact: false,
            filenames: false,
            highlights: false,
            alt_preview: true,
            loupe_size: 300,
            split_loupe: false,
            focus_strength: 60,
            pen_pressure: false,
            mask_overlay: 0,
            keep_overlay_on_adjustment: false,
            show_detail: false,
            show_optics: false,
            show_grid: false,
            gpu: true,
            clipping: false,
            adaptive: true,
            edge: 1600,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    label_names: [String; 5],
    import: ingest::Defaults,
    slides: Slides,
    monitor: Option<PathBuf>,
    keys: hotkeys::Keys,
    startup: u8,
    output_defaults: output::Defaults,
    appearance: theme::Appearance,
    camera: CameraPrefs,
    layout: Layout,
    external: Option<PathBuf>,
    pairs: bool,
    ram: usize,
    ahead: usize,
    disk: bool,
    disk_gib: u64,
    prefer_vulkan: bool,
    adobe_xmp_naming: bool,
    xmp_develop: bool,
    offer_adobe_edits: bool,
    #[serde(skip)]
    xmp: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            label_names: crate::organize::default_names(),
            import: Default::default(),
            monitor: None,
            keys: Default::default(),
            startup: 1,
            slides: Slides::default(),
            output_defaults: Default::default(),
            appearance: Default::default(),
            camera: Default::default(),
            layout: Layout::default(),
            external: None,
            pairs: true,
            ram: speed::DEFAULT_MIB,
            ahead: 2,
            disk: true,
            disk_gib: 3,
            prefer_vulkan: false,
            adobe_xmp_naming: true,
            xmp_develop: false,
            offer_adobe_edits: true,
            xmp: true,
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Tab {
    #[serde(default)]
    scroll: f32,
    folder: PathBuf,
    target: Option<PathBuf>,
    recursive: bool,
    filter: organize::Filter,
    layout: Layout,
}
#[derive(Default)]
pub struct Desk {
    pub(crate) adobe_xmp_naming: bool,
    pub(crate) xmp_develop: bool,
    pub(crate) offer_adobe_edits: bool,
    pub(crate) panel_rects: [Option<egui::Rect>; 4],
    pub(crate) maximized: Option<Maximized>,
    pub scrub: Option<PathBuf>,
    pub scroll: f32,
    pub restore: Option<f32>,
    closed: Vec<Tab>,
    pub tools: productivity::Tools,
    pub maintenance: maintenance::Maintenance,
    slides: Slides,
    recent: Vec<PathBuf>,
    playing: Option<Instant>,
    paused: bool,
    monitor: Option<PathBuf>,
    pub keys: hotkeys::Keys,
    startup: u8,
    pub output_defaults: output::Defaults,
    pub export_dialog: output::Dialog,
    pub(crate) export_job: Option<(PathBuf, Vec<PathBuf>, develop::Recipe)>,
    preset: Workspace,
    appearance: theme::Appearance,
    pub camera: CameraPrefs,
    disk_gib: u64,
    prefer_vulkan: bool,
    pub popup: context::ImageMenu,
    pub multi: BTreeSet<PathBuf>,
    pub anchor: Option<usize>,
    pub(crate) first: Option<PathBuf>,
    pub hidden: bool,
    pub return_focus: bool,
    pub panel_key: bool,
    focus_search: bool,
    pub film: bool,
    pub details: bool,
    pub captions: Captions,
    pairs: bool,
    pub external: Option<PathBuf>,
    pub sequences: crate::sequences::Dialog,
    pub manual: Vec<Vec<PathBuf>>,
    pub groups: HashMap<PathBuf, Arc<Vec<PathBuf>>>,
    pub expanded: HashSet<PathBuf>,
    tabs: Vec<Tab>,
    tab: usize,
    pub(crate) layouts: Vec<(String, Layout)>,
    pub compare: compare::Comparison,
    pub rename: rename::Dialog,
    draft: Option<Prefs>,
    section: usize,
    search: String,
    pub message: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Maximized {
    Content,
    Group(usize),
}
impl Desk {
    fn maximize_at(&mut self, pos: Option<egui::Pos2>) {
        if self.maximized.take().is_none() {
            self.maximized = Some(
                pos.and_then(|p| {
                    self.panel_rects
                        .iter()
                        .position(|rect| rect.is_some_and(|r| r.contains(p)))
                })
                .map_or(Maximized::Content, Maximized::Group),
            );
        }
    }
    fn display_stack(&mut self, current: Option<&Path>, open: bool, all: bool) -> bool {
        if all {
            if open {
                self.expanded.extend(self.groups.keys().cloned());
            } else {
                self.expanded.clear();
            }
            return true;
        }
        let Some(p) = current.filter(|p| self.groups.contains_key(*p)) else {
            return false;
        };
        if self.expanded.contains(p) != open {
            self.toggle_group(p);
        }
        true
    }
    pub(crate) fn grid_scroll(&self) -> f32 {
        self.restore.unwrap_or(self.scroll)
    }
    pub(crate) fn restore_grid(
        &mut self,
        ready: bool,
        settled: bool,
        interacted: bool,
    ) -> Option<f32> {
        if interacted {
            self.restore = None;
        }
        if !ready {
            return None;
        }
        if settled {
            self.restore.take()
        } else {
            self.restore
        }
    }
    pub fn appearance_preview(&self, settings: bool) -> theme::Appearance {
        if settings && let Some(p) = &self.draft {
            return p.appearance;
        }
        self.appearance
    }
    pub fn clear_folder(&mut self) {
        self.sequences = Default::default();
        self.playing = None;
        self.popup = Default::default();
        self.multi.clear();
        self.anchor = None;
        self.first = None;
        self.groups.clear();
        self.expanded.clear();
        self.compare = Default::default();
    }
    pub(crate) fn pairs_enabled(&self) -> bool {
        self.pairs
    }
    pub fn may_group(&self, paths: &[PathBuf]) -> bool {
        !self.manual.is_empty()
            || (self.pairs
                && paths.iter().any(|p| jpeg(p))
                && paths.iter().any(|p| !jpeg(p) && decode::raw(p)))
    }
    pub fn grouped(&self) -> bool {
        self.pairs || !self.manual.is_empty()
    }
    pub fn toggle_group(&mut self, path: &Path) {
        if let Some(g) = self.groups.get(path) {
            let close = self.expanded.contains(path);
            for p in g.iter() {
                if close {
                    self.expanded.remove(p);
                } else {
                    self.expanded.insert(p.clone());
                }
            }
        }
    }
    pub fn regroup(&mut self, paths: &mut Vec<PathBuf>) -> crate::speed::Pairs {
        self.groups.clear();
        if !self.grouped() {
            return Default::default();
        }
        let mut hidden = HashSet::new();
        let mut previews = HashMap::new();
        let manual: HashSet<_> = self.manual.iter().flatten().collect();
        let pairs = if self.pairs_enabled() && paths.iter().any(|p| jpeg(p)) {
            paired_files(paths.iter(), &manual)
        } else {
            HashMap::new()
        };
        let mut add = |group: Vec<PathBuf>| {
            if group.len() < 2 {
                return;
            }
            let open = group.iter().any(|p| self.expanded.contains(p));
            let g = Arc::new(group);
            for (i, p) in g.iter().enumerate() {
                if !open && i > 0 {
                    hidden.insert(p.clone());
                }
                if !open
                    && i == 0
                    && let Some(jpeg) = pairs.get(p)
                {
                    previews.insert(p.clone(), jpeg.clone());
                }
                self.groups.insert(p.clone(), g.clone());
            }
        };
        for g in &self.manual {
            let mut members = Vec::new();
            for p in g.iter().filter(|p| paths.binary_search(p).is_ok()) {
                members.push(p.clone());
                if let Some(jpg) = pairs.get(p) {
                    members.push(jpg.clone());
                }
            }
            add(members);
        }
        for (raw, jpg) in &pairs {
            if !manual.contains(raw) {
                add(vec![raw.clone(), jpg.clone()]);
            }
        }
        paths.retain(|p| !hidden.contains(p));
        Arc::new(previews)
    }
}
/// Pair exactly one RAW and one JPEG per folder and ASCII-folded stem.
/// A manual stack can own a RAW together with its JPEG. A JPEG already
/// assigned manually must never be attached a second time. Count it before
/// applying exclusions so a second JPEG cannot resolve an ambiguous group.
pub(crate) fn paired_files<'a>(
    paths: impl Iterator<Item = &'a PathBuf>,
    excluded: &HashSet<&PathBuf>,
) -> HashMap<PathBuf, PathBuf> {
    // One fixed-size entry per stem avoids a separate Vec per photo.
    #[derive(Default)]
    struct Candidates<'a> {
        raw: Option<&'a PathBuf>,
        jpeg: Option<&'a PathBuf>,
        ambiguous: bool,
    }
    let mut stems = HashMap::<_, Candidates<'a>>::new();
    for path in paths {
        let is_jpeg = jpeg(path);
        if !is_jpeg && !decode::raw(path) {
            continue;
        }
        let stem = path.file_stem().unwrap_or_default().to_ascii_lowercase();
        let entry = stems.entry((path.parent(), stem)).or_default();
        let slot = if is_jpeg {
            &mut entry.jpeg
        } else {
            &mut entry.raw
        };
        if slot.replace(path).is_some() {
            entry.ambiguous = true;
        }
    }
    stems
        .into_values()
        .filter_map(|entry| {
            let (raw, jpg) = (entry.raw?, entry.jpeg?);
            (!entry.ambiguous && !excluded.contains(jpg)).then(|| (raw.clone(), jpg.clone()))
        })
        .collect()
}

pub fn jpeg(p: &Path) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"))
}
impl Browser {
    pub fn init_desk(&mut self) {
        self.desk.tabs.push(Tab::default());
        let result = (|| -> Result<(), String> {
            let c = db()?;
            self.desk.rename.recover(&c)?;
            self.desk.maintenance.excluded = get(&c, "cache_excluded").unwrap_or_default();
            self.desk.recent = get(&c, "recent087").unwrap_or_default();
            self.desk.manual = get(&c, "stacks")?;
            self.desk.layouts = get(&c, "layouts")?;
            let mut p: Prefs = get(&c, "prefs")?;
            p.xmp = self.org.read_xmp;
            self.apply_prefs(p);
            self.desk.tools.watch(c)
        })();
        if let Err(e) = result {
            self.desk.message = e;
        }
    }
    pub(crate) fn layout(&self) -> Layout {
        Layout {
            dock: self.dock.clone(),
            preset: self.desk.preset,
            captions: self.desk.captions.clone(),
            details: self.desk.details,
            focus: self.nav.focus,
            edge: self.nav.edge,
            hidden: self.desk.hidden,
            film: self.desk.film,
            review_options: None,
        }
    }
    pub(crate) fn load_layout(&mut self, l: Layout) {
        self.desk.maximized = None;
        self.dock = l.dock;
        self.desk.preset = l.preset;
        let current = &self.desk.captions;
        self.desk.captions = Captions {
            serial_export: current.serial_export,
            warm_raw: current.warm_raw,
            hide_empty: current.hide_empty,
            metadata_view: current.metadata_view,
            metadata_fields: current.metadata_fields.clone(),
            ..l.captions
        };
        self.org.dirty = true;
        self.desk.details = l.details;
        self.nav.focus = l.focus;
        self.nav.edge = l.edge.clamp(90., 300.);
        self.desk.hidden = l.hidden;
        self.desk.film = l.film;
        self.nav.reveal = true;
        self.desk.compare = Default::default();
    }
    fn apply_prefs(&mut self, p: Prefs) {
        self.org.names = p.label_names;
        self.ingest.defaults = p.import;
        if self.desk.monitor != p.monitor {
            match colour::monitor(p.monitor.as_deref()) {
                Ok(()) => {
                    self.desk.monitor = p.monitor;
                    // The next frame invalidates every display cache together.
                    self.nav.ctx.request_repaint();
                }
                Err(e) => self.desk.message = e,
            }
        }
        self.desk.keys = p.keys;
        self.desk.keys.publish(&self.nav.ctx);
        self.desk.startup = p.startup;
        self.desk.slides = p.slides;
        self.desk.appearance = p.appearance;
        self.desk.output_defaults = p.output_defaults;
        self.desk.camera = p.camera;
        if self.desk.camera.clipping {
            self.desk.camera.shadows = true;
            self.desk.camera.highlights = true;
            self.desk.camera.clipping = false;
        }
        self.desk.captions.serial_export = p.layout.captions.serial_export;
        self.desk.captions.warm_raw = p.layout.captions.warm_raw;
        self.desk.captions.hide_empty = p.layout.captions.hide_empty;
        self.desk.captions.metadata_view = p.layout.captions.metadata_view;
        self.desk.captions.metadata_fields = p.layout.captions.metadata_fields.clone();
        self.load_layout(p.layout);
        crate::output::serial_exports(self.desk.captions.serial_export);
        crate::develop::warm_sources(self.desk.captions.warm_raw);
        self.budget = p.ram.min(256);
        self.store.resize(self.preview_budget());
        self.desk.disk_gib = p.disk_gib.clamp(1, 32);
        self.desk.prefer_vulkan = p.prefer_vulkan;
        self.desk.adobe_xmp_naming = p.adobe_xmp_naming;
        self.desk.xmp_develop = p.xmp_develop;
        self.desk.offer_adobe_edits = p.offer_adobe_edits;
        if let Some(cache) = &self.store.disk {
            cache.set_budget(self.desk.disk_gib);
        }
        self.ahead.cancel();
        self.ahead.depth = p.ahead.min(6);
        self.desk.maintenance.enabled = p.disk && std::env::var_os("GRAINSTRIDE_NO_DISK").is_none();
        self.apply_folder_cache();
        self.desk.external = p.external;
        if self.desk.pairs != p.pairs {
            self.desk.pairs = p.pairs;
            self.org.dirty = true;
        }
        if self.org.read_xmp != p.xmp {
            self.org.read_xmp = p.xmp;
            self.org
                .toggle_xmp(&self.nav.ctx, &self.paths, self.nav.scan.is_some());
        }
    }
    pub fn choose(&mut self, mut i: usize, m: Modifiers) {
        if i >= self.paths.len() {
            return;
        }
        let d = &mut self.desk;
        if m.alt
            && let Some(group) = d.groups.get(&self.paths[i])
        {
            d.multi = group.iter().cloned().collect();
            d.expanded.extend(d.multi.iter().cloned());
            self.org.dirty = true;
        } else if m.shift {
            let a = (*d.anchor.get_or_insert(self.selected)).min(self.paths.len() - 1);
            if d.multi.is_empty() {
                d.first = Some(self.paths[a].clone());
            }
            if !m.command {
                d.multi.clear();
            }
            d.multi
                .extend(self.paths[a.min(i)..=a.max(i)].iter().cloned());
        } else if m.command {
            if d.multi.is_empty() {
                d.multi.insert(self.paths[self.selected].clone());
                d.first = Some(self.paths[self.selected].clone());
            }
            if !d.multi.insert(self.paths[i].clone()) && d.multi.len() > 1 {
                d.multi.remove(&self.paths[i]);
                i = self
                    .paths
                    .iter()
                    .position(|p| p == d.multi.first().unwrap())
                    .unwrap_or(i);
            }
            d.anchor = Some(i);
        } else {
            d.multi.clear();
            d.anchor = Some(i);
            d.first = Some(self.paths[i].clone());
        }
        if self.selected != i {
            self.select(i);
        }
    }
    pub fn selection(&self) -> Vec<PathBuf> {
        if self.desk.multi.is_empty() {
            return self.paths.get(self.selected).cloned().into_iter().collect();
        }
        let mut v: Vec<_> = self.desk.multi.iter().cloned().collect();
        if let Some(p) = &self.desk.first
            && let Ok(i) = v.binary_search(p)
        {
            v.swap(0, i);
        }
        v
    }
    pub fn stack(&mut self, remove: bool) {
        let g = self.selection();
        if g.is_empty() || (!remove && g.len() < 2) {
            self.desk.message = "Select two or more photos first".into();
            return;
        }
        let mut groups = self.desk.manual.clone();
        let selected: HashSet<_> = g.iter().collect();
        groups.retain(|group| !group.iter().any(|p| selected.contains(p)));
        if !remove {
            groups.push(g.clone());
        }
        match db().and_then(|c| put(&c, "stacks", &groups)) {
            Err(e) => self.desk.message = e,
            Ok(()) => {
                self.desk.manual = groups;
                self.desk.expanded.clear();
                self.org.dirty = true;
                if let Some(i) = self.paths.iter().position(|p| p == &g[0]) {
                    self.choose(i, Modifiers::NONE);
                }
            }
        }
    }
    fn tab(&mut self, index: usize, close: bool) {
        let at = self.desk.tab;
        if close && self.desk.tabs.len() == 1 {
            return;
        }
        let t = Tab {
            scroll: self.desk.grid_scroll(),
            folder: self.nav.folder.clone(),
            target: self.paths.get(self.selected).cloned(),
            recursive: self.nav.recursive,
            filter: self.org.filter.clone(),
            layout: self.layout(),
        };
        self.desk.tabs[at] = t.clone();
        if index == self.desk.tabs.len() {
            self.desk.tabs.push(t);
            self.desk.tab = index;
            return;
        }
        if close {
            let old = self.desk.tabs.remove(at);
            self.desk.keep_closed(old);
        }
        self.desk.tab = index.min(self.desk.tabs.len() - 1);
        let t = self.desk.tabs[self.desk.tab].clone();
        self.nav.recursive = t.recursive;
        if t.filter.roots.is_empty() {
            self.navigate(t.folder);
        } else {
            self.run_roots(t.filter.roots.clone(), t.filter.rule.clone());
        }
        self.nav.target = t.target;
        self.org.filter = t.filter;
        self.load_layout(t.layout);
        self.desk.restore = Some(t.scroll);
    }
    pub(crate) fn standard_workspace(&mut self, preset: Workspace) {
        self.highlight_browse(preset as usize);
        let mut layout = preset.layout();
        layout.captions = self.desk.captions.clone();
        layout.edge = self.nav.edge;
        self.load_layout(layout);
    }
    pub(crate) fn view_options(ui: &mut Ui, base: usize, options: &mut String) -> bool {
        let mut layout = Layout::for_view(base, options);
        if matches!(base, 8 | 9) {
            let o = layout.review_options.get_or_insert_default();
            if base == 8 {
                ui.checkbox(&mut o.quad, "Start with four photos");
                ui.add_enabled_ui(!o.quad, |ui| {
                    ui.checkbox(&mut o.independent, "Pan each photo independently");
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut o.survey, false, "Carousel");
                    ui.selectable_value(&mut o.survey, true, "Survey");
                });
                ui.checkbox(&mut o.linked, "Link loupe panning");
                ui.checkbox(
                    &mut o.follow_loupe,
                    "Follow selection with the candidate loupe",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Loupe");
                    for (i, label) in ["100%", "200%", "400%"].into_iter().enumerate() {
                        ui.selectable_value(&mut o.zoom, i as u8, label);
                    }
                });
                ui.small("Select two or more photos before starting Review.");
            }
            *options = serde_json::to_string(&layout).unwrap_or_default();
            return false;
        }
        ui.label("The current panel arrangement is included.");
        ui.checkbox(&mut layout.details, "Show details");
        ui.checkbox(&mut layout.hidden, "Hide side panels");
        ui.checkbox(&mut layout.focus, "Large preview");
        ui.add_enabled_ui(layout.focus && !layout.hidden, |ui| {
            ui.checkbox(&mut layout.film, "Show filmstrip");
        });
        ui.add(egui::Slider::new(&mut layout.edge, 90.0..=300.0).text("Thumbnail size"));
        *options = serde_json::to_string(&layout).unwrap_or_default();
        layout.focus
    }
    fn standard_workspaces(&mut self, ui: &mut Ui) {
        for (i, preset) in Workspace::ORDER.into_iter().enumerate() {
            let hint = if self.desk.keys.bridge() && i < 6 {
                format!("Ctrl+F{}", i + 1)
            } else {
                String::new()
            };
            if command(ui, preset.title(), &hint) {
                self.standard_workspace(preset);
            }
        }
    }
    pub fn output_background(&mut self, ctx: &egui::Context) {
        self.desk
            .export_dialog
            .background(ctx, &mut self.desk.message);
        if !self.desk.export_dialog.retained() {
            self.desk.export_job = None;
        }
    }
    pub fn start_output(&mut self) {
        if self.desk.export_dialog.retained() {
            self.desk.export_dialog.foreground();
            return;
        }

        if let Some(path) = self.paths.get(self.selected).cloned() {
            match develop::saved_recipe(&path) {
                Ok(recipe) => {
                    let others = self
                        .selection()
                        .into_iter()
                        .filter(|p| p != &path)
                        .collect();
                    self.desk.export_job = Some((path, others, recipe));
                    self.desk
                        .export_dialog
                        .open_browser(&self.desk.output_defaults);
                }
                Err(e) => self.desk.message = e,
            }
        }
    }
    pub(crate) fn start_working_set_output(&mut self, route_named: bool) {
        if self.working_output_check.is_some() {
            return;
        }
        let snapshot = self.working_set.picks().to_vec();
        self.check_working_set_output(snapshot.clone(), snapshot, route_named);
    }
    fn check_working_set_output(
        &mut self,
        snapshot: Vec<crate::working_set::Pick>,
        picks: Vec<crate::working_set::Pick>,
        route_named: bool,
    ) {
        if self.working_output_check.is_some() {
            return;
        }
        if picks.is_empty() {
            self.desk.message = "The Working Set is empty".into();
            return;
        }
        let paths: Vec<_> = picks.iter().map(|p| p.path.clone()).collect();
        let ctx = self.nav.ctx.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let missing = paths.into_iter().filter(|p| !p.is_file()).collect();
            let _ = tx.send(missing);
            ctx.request_repaint();
        });
        self.working_output_check = Some((snapshot, picks, rx, route_named));
        self.desk.message = "Checking Working Set availability…".into();
    }
    pub(crate) fn choose_working_set_output(&mut self, route_named: bool) {
        if self.working_output_check.is_none() && !self.working_set.picks().is_empty() {
            self.working_output_choice = Some(WorkingOutputChoice::new(
                self.working_set.picks().to_vec(),
                route_named,
            ));
        }
    }
    pub(crate) fn working_output_chooser_ui(&mut self, ctx: &egui::Context) {
        let Some(mut choice) = self.working_output_choice.take() else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        let changed = choice.snapshot != self.working_set.picks();
        egui::Window::new("Choose Working Set picks")
            .open(&mut open)
            .default_width(430.)
            .show(ctx, |ui| {
                if changed {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Working Set changed. Close and reopen this picker.",
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Select all").clicked() {
                        choice.selected.fill(true);
                    }
                    if ui.button("Select none").clicked() {
                        choice.selected.fill(false);
                    }
                });
                egui::ScrollArea::vertical().max_height(340.).show_rows(
                    ui,
                    24.,
                    choice.snapshot.len(),
                    |ui, rows| {
                        for i in rows {
                            let pick = &choice.snapshot[i];
                            let version = pick
                                .version
                                .as_ref()
                                .map(|v| format!("Copy: {}", v.label))
                                .unwrap_or_else(|| "Master".into());
                            let label = format!(
                                "{} — {}",
                                version,
                                pick.path.file_name().unwrap_or_default().to_string_lossy()
                            );
                            let tooltip = format!("{}\n{}", version, pick.path.display());
                            ui.horizontal(|ui| {
                                ui.set_height(24.);
                                ui.checkbox(&mut choice.selected[i], "")
                                    .on_hover_text(&tooltip);
                                if ui
                                    .add(
                                        egui::Label::new(label)
                                            .truncate()
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(tooltip)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    choice.selected[i] = !choice.selected[i];
                                }
                            });
                        }
                    },
                );
                let count = choice.selected.iter().filter(|v| **v).count();
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                if ui
                    .add_enabled(
                        !changed && count > 0,
                        egui::Button::new(format!("Use selected ({count})")),
                    )
                    .clicked()
                {
                    submit = true;
                }
            });
        if submit {
            let picks = choice.chosen();
            self.check_working_set_output(choice.snapshot, picks, choice.route_named);
        } else if open && !cancel {
            self.working_output_choice = Some(choice);
        }
    }
    pub(crate) fn poll_working_output_check(&mut self) {
        let Some((_, _, rx, _)) = &self.working_output_check else {
            return;
        };
        let missing = match rx.try_recv() {
            Ok(missing) => missing,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.working_output_check = None;
                self.desk.message = "Working Set availability check failed; try again.".into();
                return;
            }
        };
        let (snapshot, picks, _, route_named) = self.working_output_check.take().unwrap();
        if self.editor.is_some() || self.desk.export_dialog.retained() {
            self.desk.message = "Working Set output was not opened because another edit or output is active. Start it again when ready.".into();
            return;
        }
        if snapshot != self.working_set.picks() {
            self.desk.message =
                "Working Set changed during the availability check; start output again.".into();
        } else if !missing.is_empty() {
            self.desk.message = format!(
                "{} Working Set items unavailable. Reconnect or locate the files before output.",
                missing.len()
            );
        } else {
            self.desk.message.clear();
            let named = picks.iter().any(|pick| pick.version.is_some());
            self.prepare_working_set_output(&picks);
            if route_named && named && self.desk.export_job.is_some() {
                self.studio.project_flow();
            }
        }
    }
    fn prepare_working_set_output(&mut self, picks: &[crate::working_set::Pick]) {
        if self.desk.export_dialog.retained() {
            self.desk.export_dialog.foreground();
            return;
        }
        let Some(first) = picks.first() else {
            self.desk.message = "The Working Set is empty".into();
            return;
        };
        let resolve = |pick: &crate::working_set::Pick| -> Result<develop::Recipe, String> {
            if let Some(copy) = &pick.version {
                crate::deliver::resolve_copy(
                    &pick.path,
                    &copy.label,
                    Some(&crate::deliver::CopyCheck {
                        digest: copy.digest,
                        id: Some(copy.id.clone()),
                    }),
                    develop::versions::delivery_versions,
                )
            } else {
                develop::saved_recipe(&pick.path)
            }
        };
        let recipe = match resolve(first) {
            Ok(recipe) => recipe,
            Err(e) => {
                self.desk.message = format!("Working Set not prepared: {e}");
                return;
            }
        };
        // Validate every named copy before changing the current output inputs.
        for pick in picks.iter().skip(1).filter(|p| p.version.is_some()) {
            if let Err(e) = resolve(pick) {
                self.desk.message = format!("Working Set not prepared: {e}");
                return;
            }
        }
        let copies = picks
            .iter()
            .map(|pick| {
                pick.version.as_ref().map(|v| {
                    (
                        v.label.clone(),
                        Some(crate::deliver::CopyCheck {
                            digest: v.digest,
                            id: Some(v.id.clone()),
                        }),
                    )
                })
            })
            .collect();
        self.desk.export_job = Some((
            first.path.clone(),
            picks.iter().skip(1).map(|p| p.path.clone()).collect(),
            recipe,
        ));
        self.desk
            .export_dialog
            .open_browser(&self.desk.output_defaults);
        self.desk.export_dialog.project_unrated = true;
        self.desk.export_dialog.set_project_copies(copies);
    }
    pub fn output_ui(&mut self, ctx: &egui::Context) {
        if self.desk.export_dialog.busy() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let Some((path, others, r)) = &self.desk.export_job {
            self.desk
                .export_dialog
                .ui(ctx, path, others, r.clone(), &mut self.desk.message, None);
            if !self.desk.export_dialog.retained() {
                self.desk.export_job = None;
            }
        }
    }
    pub(crate) fn file_info(&mut self) {
        if self.nav.scan.is_some() || !self.org.marks_ready_for_sidecars() {
            self.desk.message = self.org.sidecar_readiness_message().into();
            return;
        }
        let files = self
            .selection()
            .into_iter()
            .map(|p| {
                let m = self.org.mark(&p).cloned().unwrap_or_default();
                (p, m)
            })
            .collect::<Vec<_>>();
        if !files.is_empty() {
            self.metadata.open(files, self.org.read_xmp, self.desk.adobe_xmp_naming, self.desk.xmp_develop);
        }
    }
    pub(crate) fn show_places(&mut self, ctx: &egui::Context) {
        self.places.read_xmp = self.org.read_xmp;
        self.places.open(self.selection(), ctx);
    }
    fn stack_display(&mut self, open: bool, all: bool) {
        let p = self.paths.get(self.selected).map(|p| p.as_path());
        if self.desk.display_stack(p, open, all) {
            self.org.dirty = true;
        } else {
            self.desk.message = "Choose a photo in a stack.".into();
        }
    }
    fn rotate_in_catalog(&mut self, clockwise: bool) {
        let files = self.selection();
        if files.is_empty() {
            return;
        }
        match develop::rotate_selection(&files, clockwise, &self.store.edits) {
            Ok(()) => {
                self.update_saved(&files);
                self.nav.tiles.invalidate(&files);
                self.ahead.cancel();
                self.desk.compare = Default::default();
                self.select(self.selected);
                self.hist_cache = None;
                self.desk.message =
                    format!("Rotated {} locally. Originals unchanged.", files.len());
            }
            Err(e) => self.desk.message = e,
        }
    }
    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        self.poll_cache();
        self.sync_window(ctx);
        self.slide_tick(ctx);
        if self.desk.popup.is_open() || ctx.wants_keyboard_input() {
            return;
        }
        let m = ctx.input(|i| {
            i.events
                .iter()
                .find_map(|e| match e {
                    egui::Event::Key {
                        key: Key::A,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or(i.modifiers)
        });
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if let Some(action) = self.desk.keys.bridge_action(ctx) {
            use hotkeys::BridgeAction::*;
            match action {
                Stack { open, all } => self.stack_display(open, all),
                Rotate(clockwise) => self.rotate_in_catalog(clockwise),
                Workspace(i) if !self.fullscreen => {
                    self.standard_workspace(crate::desk::Workspace::ORDER[i])
                }
                Maximize if !self.fullscreen => {
                    self.desk.maximize_at(ctx.input(|i| i.pointer.hover_pos()))
                }
                _ => {}
            }
            ctx.request_repaint();
            return;
        }
        if let Some(action) = self.desk.keys.tab_action(ctx) {
            match action {
                TabAction::New => self.duplicate_tab(),
                TabAction::Reopen => self.reopen(),
                TabAction::Close => self.tab(self.desk.tab, true),
                TabAction::NewWindow => self.new_window(),
                TabAction::CloseWindow => self.close_window(ctx),
                TabAction::Thumbnails if !self.fullscreen => self.toggle_only(),
                _ => {}
            }
            return;
        }
        if m.command && m.alt && m.shift && key(Key::I) {
            self.file_info();
            return;
        }
        if m.command && !m.alt && key(Key::L) {
            if m.shift {
                self.slide_options();
            } else {
                self.start_slides(ctx);
            }
            return;
        }
        if m.shift && key(Key::F10) {
            self.desk.popup.keyboard();
            return;
        }
        if key(Key::F1) || (m.command && key(Key::K)) {
            self.settings = true;
            if key(Key::F1) || m.alt {
                self.desk.section = 3;
                self.desk.search.clear();
            }
            return;
        }
        if m.alt {
            return;
        }
        let len = self.desk.tabs.len();
        if ctx.input(|i| i.events.iter().any(plain_develop_key)) {
            self.raw_editor(ctx);
            return;
        }
        if m.command && key(Key::S) {
            self.start_output();
            return;
        }
        if m.command && key(Key::O) {
            self.pick_folder();
        } else if m.command && key(Key::F) {
            self.desk.focus_search = true;
        } else if key(Key::Tab) {
            self.desk.maximized = None;
            self.desk.panel_key = true;
            if m.command {
                self.tab(
                    (self.desk.tab + if m.shift { len - 1 } else { 1 }) % len,
                    false,
                )
            } else {
                self.desk.hidden = !self.desk.hidden
            }
        } else if m.command && key(Key::Backslash) {
            self.cycle_view(m.shift);
        } else if m.command && key(Key::ArrowUp) {
            if let Some(p) = self.nav.folder.parent() {
                self.open(p.to_owned());
            }
        } else if m.command && key(Key::A) {
            self.desk.multi.clear();
            if !m.shift {
                self.desk.multi.extend(self.paths.iter().cloned());
            }
        } else if m.command && key(Key::G) {
            self.stack(m.shift)
        } else if m.command && m.shift && key(Key::R) {
            self.start_rename();
        } else if m.command && key(Key::R) {
            self.raw_editor(ctx);
        } else if m.command && key(Key::B) {
            self.begin_review(ctx);
        } else if key(Key::Plus) || key(Key::Equals) || key(Key::Minus) {
            let sign = if key(Key::Minus) { -1. } else { 1. };
            if m.command && !self.nav.focus {
                self.nav.edge =
                    (self.nav.edge + sign * if m.shift { 40. } else { 12. }).clamp(90., 300.);
                self.keep_grid_position();
            } else if self.desk.compare.active() {
                self.desk.compare.zoom(sign)
            } else {
                self.nav.focus = true;
                let z =
                    self.review.zoom.unwrap_or(if sign > 0. { 0.5 } else { 1. }) * 2f32.powf(sign);
                self.review.zoom = (z >= 0.25).then_some(z.min(8.));
            }
        }
    }
    pub(crate) fn close_window(&mut self, ctx: &egui::Context) {
        if self.check_running_jobs(ctx) {
            return;
        }
        if self.guard_studio_close(ctx) {
            return;
        }
        if self.desk.export_dialog.busy() || self.org.pending > 0 {
            self.desk.message =
                "Finish active exports and pending catalog writes before closing".into();
            return;
        }
        self.remember_tabs();
        if !self.delivery.request_close(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    pub fn duplicate_tab(&mut self) {
        self.tab(self.desk.tabs.len(), false);
    }
    pub fn pick_folder(&mut self) {
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            self.open(p)
        }
    }
    fn key_list(&mut self) {
        self.settings = true;
        self.desk.section = 3;
        self.desk.search.clear();
    }
    pub fn menu_bar(&mut self, ctx: &egui::Context, modules: impl FnOnce(&mut Ui)) {
        egui::TopBottomPanel::top("menus")
            .frame(egui::Frame::NONE.fill(bg()).inner_margin(5.))
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    if ui.available_width() >= 1220. {
                        ui.colored_label(accent(), Text::new("FastBridge").strong().size(16.));
                    } else {
                        ui.spacing_mut().item_spacing.x = 3.;
                    }
                    ui.menu_button("File", |ui| {
                        if command(
                            ui,
                            "Reopen Closed Tab",
                            &self.desk.keys.tab_hint(TabAction::Reopen),
                        ) {
                            self.reopen();
                        }
                        if command(
                            ui,
                            "New Window",
                            &self.desk.keys.tab_hint(TabAction::NewWindow),
                        ) {
                            self.new_window();
                        }
                        if command(ui, "New Tab", &self.desk.keys.tab_hint(TabAction::New)) {
                            self.tab(self.desk.tabs.len(), false);
                        }
                        if command(ui, "Open Folder…", "Ctrl+O") {
                            self.pick_folder();
                        }
                        if command(ui, "Import from Camera or Card…", "") {
                            self.ingest.open(false);
                        }
                        ui.menu_button("Recent Folders", |ui| self.recent_menu(ui));
                        if command(ui, "Develop", "Ctrl+R") {
                            self.raw_editor(ctx);
                        }
                        if command(
                            ui,
                            if self.desk.external.is_some() {
                                "Open originals in external editor…"
                            } else {
                                "Choose external editor…"
                            },
                            "",
                        ) {
                            self.launch_external();
                        }
                        if ui
                            .add_enabled(
                                self.org.pending == 0
                                    && self.nav.scan.is_none()
                                    && !self.desk.export_dialog.busy(),
                                egui::Button::new("Manage Files…"),
                            )
                            .clicked()
                        {
                            self.files.open(self.selection(), self.nav.folder.clone());
                            ui.close_menu();
                        }
                        if command(ui, "Back Up or Relink Catalog…", "") {
                            self.relink.open();
                        }
                        if command(ui, "Adobe Migration Report…", "") {
                            self.migration.open(self.selection(), ctx);
                        }
                        if command(ui, "File Info · IPTC and XMP…", "Ctrl+Alt+Shift+I") {
                            self.file_info();
                        }
                        if command(ui, "Check Duplicates and Previews…", "") {
                            self.ingest.open(true);
                        }
                        if command(ui, "Web Gallery and Client Proofs…", "") {
                            self.gallery = Some(Box::new(gallery::Dialog::new(self.selection())));
                        }
                        if command(ui, "Export…", "Ctrl+S") {
                            self.start_output();
                        }
                        let set_count = self.working_set.picks().len();
                        if ui.add_enabled(set_count > 0, egui::Button::new(format!("Export Working Set ({set_count})…"))).clicked() {
                            self.start_working_set_output(true);
                            ui.close_menu();
                        }
                        if ui.add_enabled(set_count > 0, egui::Button::new("Choose Working Set picks…")).clicked() {
                            self.choose_working_set_output(true);
                            ui.close_menu();
                        }
                        if command(ui, "Close Tab", &self.desk.keys.tab_hint(TabAction::Close)) {
                            self.tab(self.desk.tab, true);
                        }
                        ui.separator();
                        if command(ui, "Exit", &self.desk.keys.tab_hint(TabAction::CloseWindow)) {
                            self.close_window(ctx);
                        }
                    });
                    ui.menu_button("Edit", |ui| {
                        if self.desk.keys.bridge() {
                            for (title, hint, right) in [
                                ("Rotate left", "Ctrl+[", false),
                                ("Rotate right", "Ctrl+]", true),
                            ] {
                                if command(ui, title, hint) {
                                    self.rotate_in_catalog(right);
                                }
                            }
                        }
                        ui.menu_button("Selection Sets and Pattern", |ui| self.sets_menu(ui));
                        if command(ui, "Undo catalog edit", "Ctrl+Z") {
                            self.org.undo();
                        }
                        if command(ui, "Select All", "Ctrl+A") {
                            self.desk.multi.extend(self.paths.iter().cloned());
                        }
                        if command(ui, "Deselect Others", "Ctrl+Shift+A") {
                            self.desk.multi.clear();
                        }
                        if command(ui, "Find in Folder", "Ctrl+F") {
                            self.desk.focus_search = true;
                        }
                        ui.separator();
                        if command(ui, "Keyboard Shortcuts…", "Ctrl+Alt+Shift+K") {
                            self.key_list();
                        }
                        if command(ui, "Preferences", "Ctrl+K") {
                            self.settings = true;
                        }
                    });
                    ui.menu_button("View", |ui| {
                        self.browse_view_menu(ui);
                        if command(ui, "Slideshow", "Ctrl+L") {
                            self.start_slides(ctx);
                        }
                        if command(ui, "Slideshow Options…", "Ctrl+Shift+L") {
                            self.slide_options();
                        }
                        if ui
                            .selectable_label(
                                self.desk.captions.only && !self.desk.details,
                                format!(
                                    "Thumbnails Only     {}",
                                    self.desk.keys.tab_hint(TabAction::Thumbnails)
                                ),
                            )
                            .clicked()
                        {
                            self.toggle_only();
                            ui.close_menu();
                        }
                        ui.menu_button("Thumbnail captions", |ui| {
                            self.desk.captions.ui(ui, &self.desk.keys);
                        });
                        self.content_view_menu(ui);
                        if command(ui, "Full Screen Preview", "Space") {
                            self.desk.return_focus = self.nav.focus;
                            self.fullscreen = true;
                            self.nav.focus = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                        }
                        if command(ui, "Review Mode", "Ctrl+B") {
                            self.begin_review(ctx);
                        }
                        if command(ui, "Survey selection…", "") {
                            self.begin_survey(ctx);
                        }
                        if command(ui, "Paint keywords…", "") {
                            self.begin_paint();
                        }
                        if command(ui, "Compare", "") {
                            self.toggle_compare(ctx);
                        }
                        if command(ui, "Clear Filters", "Ctrl+Alt+A") {
                            self.org.filter.clear_criteria();
                            self.org.dirty = true;
                        }
                        if ui
                            .checkbox(&mut self.nav.recursive, "Show Items from Subfolders")
                            .changed()
                        {
                            self.navigate(self.nav.folder.clone());
                        }
                        if command(ui, "Refresh", "F5") {
                            self.tree.refresh();
                            self.refresh_view();
                        }
                    });
                    ui.menu_button("Stacks", |ui| {
                        self.scrub_menu(ui);
                        if command(ui, "Auto-stack by capture time…", "") {
                            self.begin_sequences();
                        }
                        if command(ui, "Stack selected panorama segments", "") {
                            self.stack(false);
                        }
                        if command(ui, "Group", "Ctrl+G") {
                            self.stack(false);
                            ui.close_menu();
                        }
                        if command(ui, "Ungroup", "Ctrl+Shift+G") {
                            self.stack(true);
                            ui.close_menu();
                        }
                        if ui.button("Promote to Top of Stack").clicked() {
                            if let Some(p) = self.paths.get(self.selected).cloned() {
                                self.promote_manual(&p);
                            }
                            ui.close_menu();
                        }
                        let bridge = self.desk.keys.bridge();
                        if bridge {
                            if command(ui, "Open stack", "Ctrl+ArrowRight") {
                                self.stack_display(true, false);
                            }
                            if command(ui, "Close stack", "Ctrl+ArrowLeft") {
                                self.stack_display(false, false);
                            }
                        }
                        if command(
                            ui,
                            "Expand all",
                            if bridge { "Ctrl+Alt+ArrowRight" } else { "" },
                        ) {
                            self.stack_display(true, true);
                        }
                        if command(
                            ui,
                            "Collapse all",
                            if bridge { "Ctrl+Alt+ArrowLeft" } else { "" },
                        ) {
                            self.stack_display(false, true);
                        }
                        if ui
                            .checkbox(&mut self.desk.pairs, "Pair RAW + JPEG")
                            .changed()
                        {
                            self.org.dirty = true;
                            if let Err(e) = db().and_then(|c| {
                                let mut prefs: Prefs = get(&c, "prefs")?;
                                prefs.pairs = self.desk.pairs;
                                put(&c, "prefs", &prefs)
                            }) {
                                self.desk.message = e;
                            }
                        }
                    });

                    ui.menu_button("Label", |ui| {
                        ui.checkbox(
                            &mut self.desk.captions.advance,
                            "Advance after keyboard rating or reject",
                        );
                        ui.separator();
                        if command(ui, "Increase Rating", "Ctrl+.") {
                            self.label_action(14);
                        }
                        if command(ui, "Decrease Rating", "Ctrl+,") {
                            self.label_action(13);
                        }
                        ui.separator();
                        for (i, n) in [
                            "No Rating",
                            "1 Star",
                            "2 Stars",
                            "3 Stars",
                            "4 Stars",
                            "5 Stars",
                            "Red",
                            "Yellow",
                            "Green",
                            "Blue",
                            "Purple",
                            "Reject",
                        ]
                        .iter()
                        .enumerate()
                        {
                            if i == 6 {
                                ui.separator();
                            }
                            let key = match i {
                                10 => "V".into(),
                                11 => "Alt+Delete".into(),
                                _ => format!("{i}"),
                            };
                            if command(ui, n, &key) {
                                self.label_action(i);
                            }
                        }
                    });
                    ui.menu_button("Tools", |ui| {
                        if command(ui, "Merge HDR or Panorama…", "") {
                            let paths = self
                                .paths
                                .iter()
                                .filter(|p| self.desk.multi.contains(*p))
                                .cloned()
                                .collect();
                            self.merge.open(paths, ctx);
                        }
                        if command(ui, "Map and GPS…", "") {
                            self.show_places(ctx);
                        }
                        ui.menu_button("Folder cache", |ui| self.cache_menu(ui));
                        ui.menu_button("Develop Settings", |ui| self.recipe_menu(ui));
                        if command(ui, "Batch Rename…", "Ctrl+Shift+R") {
                            self.start_rename();
                        }
                        if command(ui, "Develop", "Ctrl+R") {
                            self.raw_editor(ctx);
                        }
                    });
                    let window = ui.menu_button("Window", |ui| {
                        self.studio_menu(ui);
                        ui.checkbox(&mut self.extra.second, "Second Content panel");
                        ui.checkbox(&mut self.extra.detached, "Separate Preview window");
                        ui.separator();
                        ui.menu_button("Browse views", |ui| self.standard_workspaces(ui));
                        ui.separator();
                        self.window_menu(ui);
                    });
                    guidance::anchor(ctx, "Windows", window.response.rect);
                    ui.menu_button("Help", |ui| {
                        guidance::help(ui);
                        if command(ui, "Keyboard Shortcuts", "F1") {
                            self.key_list();
                        }
                    });
                    modules(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let was_empty = self.org.filter.text.trim().is_empty();
                        let mut clear_search = false;
                        let search = egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(4, 1)).show(ui, |ui| ui.horizontal(|ui| {
                            if !self.org.filter.text.is_empty() { clear_search = ui.small_button("x").on_hover_text("Clear search").clicked(); }
                            ui.add(
                            egui::TextEdit::singleline(&mut self.org.filter.text)
                                .hint_text("Search")
                                .desired_width(ui.available_width().clamp(70., 145.)),
                        )})).inner.inner.on_hover_text("Search filenames, keywords and optional camera metadata");
                        if std::mem::take(&mut self.desk.focus_search) {
                            search.request_focus();
                        }
                        if search.changed() {
                            if was_empty && !self.org.filter.text.trim().is_empty() {
                                self.org.search_origin = self.paths.get(self.selected).cloned();
                            }
                            self.org.dirty = true;
                            ctx.request_repaint();
                        }
                        if clear_search {
                            self.org.filter.text.clear();
                            self.org.dirty = true;
                        }
                        let scope = self.path_source.as_ref().map(|s| match s { crate::working_set::PathSource::Collection(name) => collection_scope_name(name).to_owned(), _ => s.label().to_owned() }).unwrap_or_else(|| {
                            let folder = name(&self.nav.folder);
                            if self.nav.recursive || !self.org.filter.roots.is_empty() { format!("{folder} + subfolders") } else { folder }
                        });
                        let short: String = scope.chars().take(12).collect();
                        let mut choice = None;
                        let mut collection_choice = None;
                        let scope_button = ui.menu_button(format!("{}{}    ", short, if scope.chars().count() > 12 { "..." } else { "" }), |ui| {
                            if ui.button("Current folder").clicked() { choice = Some(0); ui.close_menu(); }
                            if ui.button("Folder and subfolders").clicked() { choice = Some(1); ui.close_menu(); }
                            if self.path_source.is_some() { ui.label(format!("Current: {scope}")); }
                            if ui.button("Working Set").clicked() { choice = Some(2); ui.close_menu(); }
                            let collections = Self::collection_library_cached(ctx);
                            if let Some(collections) = collections {
                                if !collections.items.is_empty() {
                                ui.separator();
                                ui.label("Collections");
                                egui::ScrollArea::vertical().id_salt("search-collections").max_height(240.).show(ui, |ui| {
                                    for (name, paths) in &collections.items {
                                        let count = collections.snapshots.get(name).map_or(paths.len(), Vec::len);
                                        if ui.button(format!("{} ({count})", name)).clicked() {
                                            collection_choice = Some((name.clone(), paths.clone()));
                                            ui.close_menu();
                                        }
                                    }
                                });
                                }
                            }
                        }).response.on_hover_text(scope);
                        if scope_button.clicked() {
                            let needs_load = Self::collection_library_cached(ctx).is_none();
                            let generation = ctx.data_mut(|d| {
                                let id = egui::Id::new("search-scope-generation");
                                let next = d.get_temp::<u64>(id).unwrap_or_default().wrapping_add(1);
                                d.insert_temp(id, next);
                                next
                            });
                            if needs_load {
                                let context = ctx.clone();
                                std::thread::spawn(move || {
                                    if let Ok(library) = crate::collections::load() {
                                        context.data_mut(|d| {
                                            if d.get_temp::<u64>(egui::Id::new("search-scope-generation")) == Some(generation) {
                                                let id = egui::Id::new("collection-scope-library");
                                                if d.get_temp::<std::sync::Arc<crate::collections::Library>>(id).is_none() {
                                                    d.insert_temp(id, std::sync::Arc::new(library));
                                                }
                                            }
                                        });
                                        context.request_repaint();
                                    }
                                });
                            }
                        }
                        let c = egui::pos2(scope_button.rect.right() - 8., scope_button.rect.center().y);
                        ui.painter().add(egui::Shape::convex_polygon(vec![c + egui::vec2(-3., -2.), c + egui::vec2(3., -2.), c + egui::vec2(0., 2.)], ui.visuals().text_color(), egui::Stroke::NONE));
                        if let Some(choice) = choice {
                            let filter = self.org.filter.view_criteria();
                            if choice == 2 && !matches!(self.path_source, Some(crate::working_set::PathSource::WorkingSet)) {
                                self.switch_path_source(crate::working_set::PathSource::WorkingSet, self.working_set.paths().to_vec());
                            } else if choice != 2 {
                                self.restore_folder_source();
                                let selected = self.paths.get(self.selected).cloned();
                                let recursive = choice == 1;
                                if self.nav.recursive != recursive {
                                    self.nav.recursive = recursive;
                                    self.navigate(self.nav.folder.clone());
                                    self.nav.target = selected;
                                }
                            }
                            self.org.filter.recall_criteria(&filter);
                            self.org.dirty = true;
                        }
                        if let Some((name, paths)) = collection_choice {
                            let label = collection_source_label(&name);
                            if !matches!(&self.path_source, Some(crate::working_set::PathSource::Collection(active)) if active == &label) {
                                let filter = self.org.filter.view_criteria();
                                self.open_path_source(label, paths);
                                self.org.filter.recall_criteria(&filter);
                                self.org.dirty = true;
                            }
                        }
                    });
                });
            });
    }
    pub fn toolbar(&mut self, ctx: &egui::Context) {
        if !self.nav.focus {
            self.desk.compare = Default::default();
        }
        if self.fullscreen {
            return;
        }
        if self.desk.tabs.len() != 1 || !self.desk.message.is_empty() {
            egui::TopBottomPanel::top("desk").show(ctx, |ui| {
                if self.desk.tabs.len() != 1 {
                    ui.horizontal_wrapped(|ui| {
                        ui.set_min_height(28.);
                        self.folder_tabs(ui);
                    });
                }
                if !self.desk.message.is_empty() {
                    ui.horizontal(|ui| {
                        ui.colored_label(accent(), &self.desk.message);
                        if ui.small_button("Dismiss").clicked() {
                            self.desk.message.clear();
                        }
                    });
                }
            });
        }
        self.browse_film(ctx);
    }
    pub(crate) fn single_folder_tab(&mut self, ui: &mut Ui) {
        if self.desk.tabs.len() == 1 {
            self.folder_tabs(ui);
        }
    }
    fn folder_tabs(&mut self, ui: &mut Ui) {
        for i in 0..self.desk.tabs.len() {
            let active = i == self.desk.tab;
            let p = if active {
                &self.nav.folder
            } else {
                &self.desk.tabs[i].folder
            };
            let n = if name(p).is_empty() {
                p.display().to_string()
            } else {
                name(p)
            };
            let res = ui
                .add(
                    egui::Button::new(
                        Text::new(if n.chars().count() > 20 {
                            format!("{}…", n.chars().take(19).collect::<String>())
                        } else {
                            n
                        })
                        .strong(),
                    )
                    .selected(active)
                    .frame(active),
                )
                .on_hover_text(p.display().to_string());
            if active {
                ui.painter().hline(
                    res.rect.x_range(),
                    res.rect.bottom() + 2.,
                    egui::Stroke::new(2_f32, accent()),
                );
            }
            if self.tab_menu(&res, i, active) {
                break;
            }
            if res.clicked() && !active {
                self.tab(i, false);
            }
        }
        if self.desk.tabs.len() > 1
            && ui
                .small_button("×")
                .on_hover_text(format!(
                    "Close tab   {}",
                    self.desk.keys.tab_hint(TabAction::Close)
                ))
                .clicked()
        {
            self.tab(self.desk.tab, true);
        }
        if ui
            .button("+")
            .on_hover_text(format!(
                "New tab   {}",
                self.desk.keys.tab_hint(TabAction::New)
            ))
            .clicked()
        {
            self.tab(self.desk.tabs.len(), false);
        }
        ui.separator();
    }
    pub(crate) fn selection_actions(&mut self, ui: &mut Ui) {
        if self.desk.multi.len() > 1
            && ui
                .button(format!("Stack {} photos", self.desk.multi.len()))
                .on_hover_text("Group selected photos · Ctrl+G")
                .clicked()
        {
            self.stack(false);
        }
        if !self.desk.multi.is_empty() {
            ui.colored_label(accent(), format!("{} selected", self.desk.multi.len()));
        }
    }
    fn browse_film(&mut self, ctx: &egui::Context) {
        if self.nav.focus && self.desk.film && !self.desk.hidden
            && !matches!(self.path_source, Some(working_set::PathSource::WorkingSet)) {
            egui::TopBottomPanel::bottom("film").show(ctx, |ui| self.strip(ui));
        }
    }
    fn strip(&mut self, ui: &mut Ui) {
        let count = (ui.available_width() / 105.) as usize;
        let start = self
            .selected
            .saturating_sub(count / 2)
            .min(self.paths.len().saturating_sub(count));
        let mut req = None;
        ui.horizontal(|ui| {
            for i in start..(start + count).min(self.paths.len()) {
                let (r, b) = ui.allocate_exact_size(vec2(96., 96.), egui::Sense::click());
                let p = &self.paths[i];
                self.studio.pointer_tile(&b, p);
                b.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        i == self.selected || self.desk.multi.contains(p),
                        name(p),
                    )
                });
                if i == self.selected || self.desk.multi.contains(p) {
                    ui.painter().rect_filled(r, 3., accent());
                }
                let stack = crate::browser_ui::StackFace::new(
                    &self.desk,
                    p,
                    self.store.pairs.contains_key(p),
                );
                let pic = egui::Rect::from_min_size(r.min + vec2(3., 3.), vec2(90., 55.));
                let tile = self.nav.tiles.get(p);
                let front = stack.frame(
                    ui.painter(),
                    pic,
                    tile.and_then(|t| t.as_ref().ok()).map(|t| t.size_vec2()),
                );
                if let Some(tile) = tile {
                    if let Ok(t) = tile {
                        ui.painter().image(
                            t.id(),
                            front,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            C::WHITE,
                        );
                    }
                } else if req.is_none() {
                    req = Some(p.clone());
                }
                self.org.grid_flag(p, ui.painter(), pic);
                let marks_at = pic.center_bottom() + vec2(0., 8.);
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(marks_at, vec2(76., 16.)),
                    3.,
                    panel(),
                );
                self.org.grid_marks(p, ui.painter(), marks_at, pic.width());
                let mut caption = name(p);
                if caption.chars().count() > 15 {
                    caption = format!(
                        "{}…{}",
                        caption.chars().take(8).collect::<String>(),
                        caption
                            .chars()
                            .skip(caption.chars().count() - 5)
                            .collect::<String>()
                    );
                }
                ui.painter().with_clip_rect(r).text(
                    r.center_bottom() - vec2(0., 2.),
                    egui::Align2::CENTER_BOTTOM,
                    caption,
                    egui::FontId::proportional(11.),
                    if i == self.selected {
                        C::BLACK
                    } else {
                        C::WHITE
                    },
                );
                if self.is_edited(p) {
                    edited_badge(ui.painter(), r);
                }
                if stack.badge(ui.painter(), pic, &b) {
                    self.desk.toggle_group(p);
                    self.org.dirty = true;
                    ui.ctx().request_repaint();
                } else if b.secondary_clicked() {
                    self.image_context(i, b.interact_pointer_pos().unwrap_or(r.center()));
                } else if b.on_hover_text(p.display().to_string()).clicked() {
                    self.choose(i, ui.input(|s| s.modifiers));
                }
            }
        });
        if !self.pending
            && self.busy.is_none()
            && let Some(p) = req
        {
            self.nav.tiles.request(
                ui.ctx(),
                p,
                if self.store.enabled {
                    self.store.disk.clone()
                } else {
                    None
                },
            );
        }
    }
}

const KEYS: &[(&str, &str)] = &[
    ("Ctrl+click / Shift+click", "Toggle / extend selection"),
    ("Arrows / Shift+arrows", "Navigate / extend selection"),
    ("Home / End", "First / last photo"),
    (
        "Ctrl+A / Ctrl+Shift+A",
        "Select all / return to active photo",
    ),
    ("0 … 5", "Rate selection (0 clears)"),
    (
        "Ctrl+' / Ctrl+, / Ctrl+.",
        "Toggle one star / lower / raise",
    ),
    ("6 … 9", "Red, yellow, green, blue"),
    ("P / X / U", "Pick / reject / clear flag"),
    ("Ctrl+Z", "Undo last individual catalog edit"),
    ("Ctrl+Alt+1 … 5", "Filter by minimum stars"),
    ("Ctrl+Alt+Shift+1 … 5", "Filter by exact stars"),
    ("Ctrl+Alt+6 … 9", "Filter by label"),
    ("Ctrl+Alt+A", "Clear filters"),
    ("Ctrl+G / Ctrl+Shift+G", "Stack / unstack"),
    ("Alt+click photo", "Select stack members"),
    ("D / Ctrl+R", "Develop selected photos"),
    ("Ctrl+S", "Export selected photos"),
    ("Shift+F10 / right-click", "Image actions"),
    ("Ctrl+O / Ctrl+F", "Open folder / search this folder"),
    ("Ctrl+Shift+R", "Batch rename"),
    ("Ctrl+Tab", "Next tab"),
    ("Ctrl+Up / F5", "Parent folder / refresh"),
    ("Ctrl+\\ / Ctrl+Shift+\\", "Next / previous saved workspace"),
    ("Ctrl+B / Space / Esc", "Review / full screen / exit"),
    ("Tab", "Toggle panels"),
    ("Ctrl+L / Ctrl+Shift+L", "Slideshow / options"),
    ("Space / Esc", "Pause or resume slideshow / exit"),
    (
        "Ctrl + or −",
        "Resize grid thumbnails (Shift for larger steps)",
    ),
    ("+ / − / Z", "Zoom in / out / toggle 100%"),
    ("Ctrl+K", "Preferences"),
    ("Ctrl+Alt+Shift+I", "File Info · IPTC and XMP"),
    ("Ctrl+Alt+Shift+K / F1", "Shortcut reference"),
    (
        "0 … 9 / V / F11",
        "Quick ratings and labels / purple / full screen",
    ),
];
const SECTIONS: &[(usize, &str)] = &[
    (8, "General"),
    (0, "Appearance"),
    (7, "Import"),
    (5, "Thumbnails"),
    (2, "Metadata"),
    (4, "Develop"),
    (6, "Export"),
    (9, "Playback"),
    (1, "Performance"),
    (3, "Shortcuts"),
];

fn preferences_window(ctx: &egui::Context) -> egui::Window<'static> {
    let screen = ctx.screen_rect();
    let max = (screen.size() - vec2(44., 92.)).max(vec2(300., 200.));
    let initial = max.min(vec2(810., 560.));
    egui::Window::new("Preferences")
        .collapsible(false)
        .resizable(true)
        .default_pos(screen.center() - (initial + vec2(16., 48.)) * 0.5)
        .min_size(initial.min(vec2(500., 295.)))
        .max_size(max)
        .default_size(initial)
}

fn compact_preferences(ui: &Ui) -> bool {
    let height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    ui.available_height() < height * SECTIONS.len() as f32 + 40. || ui.available_width() < 685.
}

fn preference_navigation(ui: &mut Ui, section: &mut usize, search: &mut String, compact: bool) {
    let current = SECTIONS
        .iter()
        .find(|(id, _)| *id == *section)
        .map_or("General", |s| s.1);
    let mut choose = |ui: &mut Ui| {
        for &(id, label) in SECTIONS {
            if ui.selectable_value(section, id, label).clicked() {
                search.clear();
                if compact {
                    ui.close_menu();
                }
            }
        }
    };
    if compact {
        egui::ComboBox::from_id_salt("preferences-section")
            .width(164.)
            .selected_text(current)
            .show_ui(ui, choose);
    } else {
        ui.vertical(|ui| {
            ui.set_width(145.);
            choose(ui);
        });
    }
}

fn preferences_header(ui: &mut Ui, section: &mut usize, search: &mut String, compact: bool) {
    ui.horizontal(|ui| {
        if compact {
            preference_navigation(ui, section, search, true);
        }
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text(if compact {
                    "Search preferences"
                } else {
                    "Search preferences or shortcuts"
                })
                .desired_width(ui.available_width() - 12.),
        );
    });
}

fn preferences_scroll(ui: &Ui, section: usize, searching: bool) -> egui::ScrollArea {
    egui::ScrollArea::vertical()
        .id_salt(("preferences-content", section, searching))
        .auto_shrink([false, false])
        .max_height((ui.available_height() - ui.spacing().interact_size.y - 36.).max(80.))
}

#[test]
fn preferences_keep_text_choices_and_actions_visible_on_small_laptops() {
    for (width, height, scale) in [(760., 420., 1.), (900., 480., 1.5), (960., 600., 1.25)] {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
        let mut section = 0;
        let mut search = String::new();
        let mut appearance = theme::Appearance {
            text_size: theme::TextSize::Large,
            larger_targets: true,
            ..Default::default()
        };
        let mut buttons = vec![];
        for pass in 0..5 {
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let output = ctx.run(raw, |ctx| {
                theme::apply(ctx, appearance);
                preferences_window(ctx).show(ctx, |ui| {
                    let compact = compact_preferences(ui);
                    let height = ui.available_height();
                    ui.horizontal_top(|ui| {
                        if !compact {
                            preference_navigation(ui, &mut section, &mut search, false);
                            ui.separator();
                        }
                        ui.vertical(|ui| {
                            ui.set_height(height);
                            ui.set_width(ui.available_width());
                            preferences_header(ui, &mut section, &mut search, compact);
                            preferences_scroll(ui, section, false).show(ui, |ui| {
                                ui.heading("Appearance");
                                appearance.ui(ui);
                                ui.add_space(700.);
                            });
                            ui.separator();
                            buttons.clear();
                            ui.horizontal_wrapped(|ui| {
                                for action in ["Reset section", "Apply", "OK", "Cancel"] {
                                    buttons.push(ui.button(action).rect);
                                }
                            });
                        });
                    });
                });
            });
            if pass == 4 {
                for label in ["Compact", "Comfortable", "Large"] {
                    assert!(output.shapes.iter().any(|shape| matches!(
                        &shape.shape, egui::Shape::Text(t)
                            if t.galley.text() == label && !t.galley.elided
                            && shape.clip_rect.contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    )), "Missing or clipped {label} on {screen:?}");
                }
            }
        }
        assert_eq!(buttons.len(), 4);
        for rect in buttons {
            assert!(screen.contains_rect(rect), "{rect:?} outside {screen:?}");
        }
    }
}

impl Browser {
    pub(crate) fn appearance_settings(&mut self) {
        self.desk.section = 0;
        self.settings = true;
    }
    pub(crate) fn performance_settings(&mut self) {
        self.desk.section = 1;
        self.settings = true;
    }
    pub fn general_settings(&mut self) {
        self.desk.section = 8;
        self.desk.search.clear();
        self.settings = true;
    }
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        self.sequence_dialog(ctx);
        self.rename_dialog(ctx);
        if !self.settings {
            self.desk.draft = None;
            return;
        }
        let current = Prefs {
            label_names: self.org.names.clone(),
            import: self.ingest.defaults.clone(),
            monitor: self.desk.monitor.clone(),
            keys: self.desk.keys.clone(),
            startup: self.desk.startup,
            slides: self.desk.slides.clone(),
            output_defaults: self.desk.output_defaults.clone(),
            appearance: self.desk.appearance,
            camera: self.desk.camera.clone(),
            layout: self.layout(),
            external: self.desk.external.clone(),
            pairs: self.desk.pairs,
            ram: self.budget,
            ahead: self.ahead.depth,
            disk: self.desk.maintenance.enabled,
            disk_gib: self.desk.disk_gib.max(1),
            prefer_vulkan: self.desk.prefer_vulkan,
            adobe_xmp_naming: self.desk.adobe_xmp_naming,
            xmp_develop: self.desk.xmp_develop,
            offer_adobe_edits: self.desk.offer_adobe_edits,
            xmp: self.org.read_xmp,
        };
        let p = self.desk.draft.get_or_insert(current);
        let mut close = !p.keys.recording() && ctx.input(|i| i.key_pressed(Key::Escape));
        let mut apply = false;
        let mut retry = false;
        let was_cpu = self.cpu;
        let window = preferences_window(ctx).open(&mut self.settings);
        let draw = |ui: &mut Ui| {
            let height = ui.available_height();
            let compact = compact_preferences(ui);
            let row = |ui: &mut Ui| {
                if !compact {
                    preference_navigation(ui, &mut self.desk.section, &mut self.desk.search, false);
                    ui.separator();
                }
                let right = |ui: &mut Ui| {
                    ui.set_height(height);
                    ui.set_width(ui.available_width());
                    preferences_header(ui, &mut self.desk.section, &mut self.desk.search, compact);
                    let q = self.desk.search.trim().to_lowercase();
                    let show = |i, s: &str| {
                        if q.is_empty() {
                            self.desk.section == i
                        } else {
                            s.to_lowercase().contains(&q)
                        }
                    };
                    let scroll = preferences_scroll(ui, self.desk.section, !q.is_empty());
                    let content = |ui: &mut Ui| {
                        if !self.org.setting_error.is_empty() {
                            ui.colored_label(C::LIGHT_RED, &self.org.setting_error);
                        }
                        if show(
                            8,
                            "general stacks pair raw jpeg jpg preview external editor application guidance tour help tips upgrade",
                        ) {
                            ui.heading("Photo stacks");
                            ui.checkbox(&mut p.pairs, "Stack matching RAW + JPEG files");
                            ui.label("Match one RAW and one JPEG with the same name in the same folder. Preview the JPEG until the RAW is edited. Open the RAW in Develop or your external editor. Expand to work on either file.");
                            ui.separator();
                            crate::external::settings(ui, &mut p.external);
                            ui.separator();
                            guidance::settings(ui);
                        }
                        if show(
                            7,
                            "import camera card autoplay windows dcim duplicate destination backup copy folders prefix",
                        ) {
                            p.import.ui(ui);
                        }
                        if show(
                            0,
                            "touch pen gestures pinch swipe appearance theme light dark system brightness grid details thumbnails review filmstrip panels workspace font size compact large comfortable text display monitor icc startup",
                        ) {
                            ui.heading("Appearance");
                            p.appearance.ui(ui);
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Display ICC");
                                if ui.button("Choose profile…").clicked()
                                    && let Some(path) = rfd::FileDialog::new()
                                        .add_filter("RGB monitor", &["icc", "icm"])
                                        .pick_file()
                                {
                                    p.monitor = Some(path);
                                }
                                if ui
                                    .button(if cfg!(any(windows, target_os = "linux")) {
                                        "Automatic"
                                    } else {
                                        "sRGB"
                                    })
                                    .clicked()
                                {
                                    p.monitor = None;
                                }
                                ui.small(p.monitor.as_deref().map(name).unwrap_or_else(|| {
                                    if cfg!(windows) {
                                        "Automatic · sRGB fallback".into()
                                    } else if cfg!(target_os = "linux") {
                                        "Automatic · X11 or sRGB fallback".into()
                                    } else {
                                        "sRGB".into()
                                    }
                                }));
                            });
                        }
                        if show(9, "playback slideshow loop interval repeat fade caption") {
                            ui.heading("Slideshow");
                            ui.add(
                                egui::Slider::new(&mut p.slides.seconds, 1..=60)
                                    .text("Seconds per photo"),
                            );
                            ui.checkbox(&mut p.slides.repeat, "Loop slideshow");
                            ui.checkbox(&mut p.slides.fill, "Fill screen (crop edges)");
                            ui.checkbox(&mut p.slides.fade, "Fade in each photo");
                            ui.label("Caption template   {name} {folder} {index} {count} {stars}");
                            ui.text_edit_singleline(&mut p.slides.caption);
                            ui.small("Ctrl+L plays from the active photo in visible order. Space pauses or resumes. Esc exits.");
                        }
                        if show(
                            0,
                            "startup appearance layout review grid filmstrip panels thumbnails details",
                        ) {
                            ui.heading("Browse layout");
                            ui.horizontal_wrapped(|ui| {
                                ui.label("On startup");
                                for (i, label) in ["Samples", "Restore tabs", "Empty browser"]
                                    .iter()
                                    .enumerate()
                                {
                                    if i > 0 || crate::portable::samples().is_some() {
                                        ui.selectable_value(&mut p.startup, i as u8, *label);
                                    }
                                }
                            });
                            ui.checkbox(&mut p.layout.focus, "Open in Review");
                            ui.checkbox(&mut p.layout.details, "Use Details for folder contents");
                            ui.checkbox(&mut p.layout.film, "Show filmstrip in Review");
                            ui.checkbox(&mut p.layout.hidden, "Hide side panels");

                            ui.add(
                                egui::Slider::new(&mut p.layout.edge, 90.0..=300.)
                                    .text("Thumbnail size"),
                            );
                        }
                        if show(
                            1,
                            "performance memory ram cache disk read ahead previews gpu graphics directx vulkan",
                        ) {
                            ui.heading("Performance");
                            ui.small(&self.adapter);
                            #[cfg(windows)]
                            {
                                let manual = std::env::var_os("WGPU_BACKEND").is_some()
                                    || std::env::var_os("WGPU_POWER_PREF").is_some();
                                ui.add_enabled(!manual, egui::Checkbox::new(
                                    &mut p.prefer_vulkan, "Prefer Vulkan after restart",
                                )).on_hover_text("DirectX 12 is preferred by default. Memory use and speed vary by driver. FastBridge keeps hardware acceleration and prefers a dedicated GPU when available.");
                                if manual {
                                    ui.small(
                                        "A graphics environment variable overrides this choice.",
                                    );
                                }
                            }
                            ui.add_enabled_ui(self.engine.is_some(), |ui| {
                                ui.checkbox(
                                    &mut self.cpu,
                                    "CPU preview fallback (immediate, this session)",
                                );
                            });
                            ui.label(format!("Last preview   {:.1} ms", self.latency));
                            #[cfg(windows)]
                            if let Some(m) = bench::working_set() {
                                ui.label(format!(
                                    "Working set   {m:.0} MB   ·   400 MB soft target"
                                ));
                            }
                            let [ram, disk, source] = self
                                .store
                                .counts
                                .each_ref()
                                .map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
                            ui.small(format!(
                                "{ram} RAM   ·   {disk} disk   ·   {source} decoded"
                            ));
                            ui.small(format!(
                                "{:.1} MiB in preview cache   ·   {} thumbnails",
                                self.store.bytes() as f32 / 1048576.,
                                self.nav.tiles.len()
                            ));
                            ui.add(
                                egui::Slider::new(&mut p.ram, 0..=256)
                                    .text("Preview RAM limit (MiB)"),
                            );
                            ui.add(egui::Slider::new(&mut p.ahead, 0..=6).text("Read ahead"));
                            ui.label("Browse previews");
                            p.layout.captions.preview_ui(ui);
                            ui.checkbox(&mut p.layout.captions.warm_raw,"Reuse recently decoded photos").on_hover_text("Keep recent Develop sources for up to 60 seconds. Release under browsing memory pressure.");
                            ui.checkbox(
                                &mut p.layout.captions.serial_export,
                                "Export one photo at a time",
                            )
                            .on_hover_text(
                                "Leave off for automatic parallel export. Applies to new batches.",
                            );
                            ui.checkbox(&mut p.disk, "Save and reuse previews on disk");
                            if let Some(cache) = &self.store.disk {
                                if std::env::var_os("GRAINSTRIDE_CACHE_BYTES").is_none() {
                                    ui.add(
                                        egui::Slider::new(&mut p.disk_gib, 1..=32)
                                            .text("Disk cache limit (GiB)"),
                                    );
                                } else {
                                    ui.small("Disk limit set by GRAINSTRIDE_CACHE_BYTES");
                                }
                                ui.small(cache.root().display().to_string());
                            }
                            if let Some(cache) = self.store.disk.clone() {
                                let id = egui::Id::new("cache-report");
                                ui.horizontal_wrapped(|ui| {
                                    let busy =
                                        ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                                    let check = ui
                                        .add_enabled(!busy, egui::Button::new("Check usage"))
                                        .clicked();
                                    let clear = ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new("Clear large previews"),
                                        )
                                        .on_hover_text("Keep thumbnails and originals")
                                        .clicked();
                                    if check || clear {
                                        if clear {
                                            self.ahead.cancel();
                                            self.store.clear(false);
                                            crate::develop::clear_sources();
                                        }
                                        ctx.data_mut(|d| d.insert_temp(id, true));
                                        let ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let report = cache.inventory(clear);
                                            ctx.data_mut(|d| {
                                                d.insert_temp(id, false);
                                                d.insert_temp(id, report);
                                            });
                                            ctx.request_repaint();
                                        });
                                    }
                                    if busy {
                                        ui.spinner();
                                    }
                                });
                                if let Some(report) = ctx.data(|d| d.get_temp::<String>(id)) {
                                    ui.small(report);
                                }
                            }
                            if ui.button("Clear preview caches now").clicked() {
                                crate::develop::clear_sources();
                                self.ahead.cancel();
                                self.store.clear(true);
                                self.nav.tiles.clear();
                                retry = self.busy.is_some() && self.photo.is_none();
                            }
                            ctx.request_repaint_after(std::time::Duration::from_secs(1));
                        }
                        if show(
                            5,
                            "thumbnails captions filename label badge keyword file type rating folder spacing auto advance reject culling",
                        ) {
                            ui.heading("Thumbnails");
                            p.layout.captions.ui(ui, &p.keys);
                            ui.add_space(12.);
                            ui.small(
                                "Applies to the thumbnail grid. Details always shows filenames.",
                            );
                        }
                        if show(2, "metadata xmp sidecar embedded") {
                            ui.heading("Metadata");
                            ui.checkbox(&mut p.xmp, "Read XMP metadata");
                            ui.checkbox(&mut p.adobe_xmp_naming, "Use Adobe sidecar naming for RAW files");
                            ui.checkbox(&mut p.xmp_develop, "Include compatible Develop settings when writing XMP");
                            ui.checkbox(&mut p.offer_adobe_edits, "Offer saved XMP Develop settings when opening Develop");
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Details");
                                for (i, t) in [(0, "All"), (1, "Photo"), (2, "Ratings only")] {
                                    ui.selectable_value(&mut p.layout.captions.metadata_view, i, t);
                                }
                            });
                            ui.checkbox(
                                &mut p.layout.captions.hide_empty,
                                "Hide empty photo details",
                            );
                            ui.collapsing("Photo fields", |ui| {
                                let fields = &mut p.layout.captions.metadata_fields;
                                ui.checkbox(&mut fields.filename, "Filename");
                                ui.checkbox(&mut fields.file_type, "File type");
                                ui.checkbox(&mut fields.dimensions, "Image dimensions");
                                ui.checkbox(&mut fields.exposure, "Camera and exposure details");
                                ui.checkbox(&mut fields.adjusted, "Adjustment status");
                            });
                            ui.collapsing("Color labels",|ui|{
                                ui.small("Label text for new assignments. Existing labels stay unchanged.");
                                for (i,(color,name)) in crate::organize::default_names().iter().zip(&mut p.label_names).enumerate(){
                                    ui.horizontal(|ui|{
                                        ui.add_sized([68.,22.],egui::Label::new(color));
                                        ui.add(egui::TextEdit::singleline(name).char_limit(48).id_salt(("label",i)));
                                    });
                                }
                                ui.small("XMP stores the name next to each color. Renaming a color leaves existing photo labels unchanged.");
                                if ui.button("Restore color names").clicked(){p.label_names=crate::organize::default_names();}
                            });
                        }
                        if show(
                            4,
                            "camera raw develop editor gpu acceleration clipping shadow highlight adaptive preview resolution quality slider focus peaking sensitivity pen pressure brush jpeg heic avif tiff loupe alt option whites blacks shadows highlights clipping optics geometry grid detail sharpening noise reduction lens correction",
                        ) {
                            ui.heading("Develop");
                            ui.small(
                                "Defaults for newly opened photos, including JPEG, HEIF and TIFF.",
                            );
                            ui.add_space(8.);
                            ui.checkbox(&mut p.camera.gpu, "Use GPU acceleration when available");
                            ui.small("CPU fallback in Performance overrides this setting for this session.");
                            ui.checkbox(
                                &mut p.camera.adaptive,
                                "Adapt preview quality while dragging sliders",
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Show clipping warnings on open");
                                ui.checkbox(&mut p.camera.shadows, "Shadows");
                                ui.checkbox(&mut p.camera.highlights, "Highlights");
                            });
                            ui.checkbox(&mut p.camera.alt_preview, "Alt / Option slider previews");
                            ui.checkbox(
                                &mut p.camera.keep_overlay_on_adjustment,
                                "Keep mask overlay visible while adjusting",
                            );
                            ui.checkbox(&mut p.camera.compact, "Compact editing sliders");
                            ui.checkbox(
                                &mut p.camera.filenames,
                                "Show filenames in the editor filmstrip",
                            );
                            ui.add(
                                egui::Slider::new(&mut p.camera.loupe_size, 160..=512)
                                    .text("Loupe size (px)"),
                            );
                            ui.checkbox(
                                &mut p.camera.split_loupe,
                                "Compare before and after in 100% loupe",
                            );
                            ui.add(
                                egui::Slider::new(&mut p.camera.focus_strength, 0..=100)
                                    .text("Focus peaking sensitivity"),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Mask overlay");
                                for (i, label) in ["Red", "Blue", "Off", "Edges"].iter().enumerate()
                                {
                                    ui.selectable_value(&mut p.camera.mask_overlay, i, *label);
                                }
                            });
                            ui.checkbox(&mut p.camera.pen_pressure, "Use pen pressure for brushes")
                                .on_hover_text("Vary brush and eraser size during a stroke on devices that report pressure.");
                            ui.checkbox(&mut p.camera.show_grid, "Show alignment grid on open");
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Expand on open");
                                ui.checkbox(&mut p.camera.show_detail, "Detail");
                                ui.checkbox(&mut p.camera.show_optics, "Optics");
                            });
                            ui.add_space(8.);
                            ui.label("Settled preview · long edge");
                            ui.horizontal_wrapped(|ui| {
                                for (edge, label) in
                                    [(1024, "1,024 px"), (1600, "1,600 px"), (2048, "2,048 px")]
                                {
                                    ui.selectable_value(&mut p.camera.edge, edge, label);
                                }
                            });
                            ui.small("Smaller previews use less memory. Native zoom and TIFF export keep full detail.");
                        }
                        if show(
                            6,
                            "export presets jpeg webp png tiff quality resize folder suffix copy",
                        ) {
                            ui.heading("Export");
                            ui.small("Defaults for new exports from the browser and Develop.");
                            p.output_defaults.ui(ui);
                        }
                        if self.desk.section == 3 || !q.is_empty() {
                            p.keys.ui(ui, &q);
                            for (action, title) in [
                                (TabAction::New, "New tab"),
                                (TabAction::Close, "Close tab"),
                                (TabAction::Reopen, "Reopen closed tab"),
                                (TabAction::Thumbnails, "Thumbnails only"),
                                (TabAction::NewWindow, "New window"),
                                (TabAction::CloseWindow, "Close window"),
                            ] {
                                if q.is_empty()
                                    || q == "shortcuts"
                                    || title.to_lowercase().contains(&q)
                                {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.colored_label(accent(), p.keys.tab_hint(action));
                                        ui.label(title);
                                    });
                                }
                            }
                            for &(k, v) in KEYS {
                                if q.is_empty()
                                    || q == "shortcuts"
                                    || format!("{k} {v}").to_lowercase().contains(&q)
                                {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.colored_label(
                                            accent(),
                                            crate::hotkeys::hint(ui.ctx(), false, k),
                                        );
                                        ui.label(v);
                                    });
                                }
                            }
                        }
                    };
                    scroll.show(ui, content);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.desk.section != 3 && q.is_empty(),
                                egui::Button::new("Reset section"),
                            )
                            .clicked()
                        {
                            let defaults = Prefs::default();
                            match self.desk.section {
                                0 => {
                                    p.appearance = defaults.appearance;
                                    p.monitor = defaults.monitor;
                                    p.startup = defaults.startup;
                                    let captions = p.layout.captions.clone();
                                    p.layout = defaults.layout;
                                    p.layout.captions = captions;
                                }
                                1 => {
                                    p.layout.captions.preview_quality = 0;
                                    p.layout.captions.serial_export = false;
                                    p.layout.captions.warm_raw = true;
                                    p.ram = defaults.ram;
                                    p.disk = true;
                                    p.disk_gib = defaults.disk_gib;
                                    p.prefer_vulkan = defaults.prefer_vulkan;
                                    p.ahead = defaults.ahead
                                }
                                8 => {
                                    p.pairs = defaults.pairs;
                                    p.external = None;
                                }
                                4 => p.camera = defaults.camera,
                                5 => {
                                    let c = &mut p.layout.captions;
                                    *c = Captions {
                                        preview_quality: c.preview_quality,
                                        serial_export: c.serial_export,
                                        warm_raw: c.warm_raw,
                                        metadata_view: c.metadata_view,
                                        metadata_fields: c.metadata_fields.clone(),
                                        hide_empty: c.hide_empty,
                                        ..Default::default()
                                    };
                                }
                                6 => p.output_defaults = defaults.output_defaults,
                                7 => p.import = defaults.import,
                                9 => p.slides = defaults.slides,
                                _ => {
                                    p.label_names = defaults.label_names;
                                    p.xmp = true;
                                    p.adobe_xmp_naming = true;
                                    p.xmp_develop = false;
                                    p.offer_adobe_edits = true;
                                    p.layout.captions.metadata_view = 0;
                                    p.layout.captions.metadata_fields = Default::default();
                                    p.layout.captions.hide_empty = true;
                                }
                            }
                        }
                        apply = ui.button("Apply").clicked();
                        if ui.button("OK").clicked() {
                            apply = true;
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                };
                ui.vertical(right);
            };
            ui.horizontal_top(row);
        };
        window.show(ctx, draw);
        if apply && !crate::organize::valid_names(&p.label_names) {
            self.desk.message = "Choose unique, non-empty color names in Metadata".into();
            self.desk.section = 2;
            return;
        }
        if apply {
            let prefs = p.clone();
            match db().and_then(|c| put(&c, "prefs", &prefs)) {
                Ok(()) => {
                    self.apply_prefs(prefs);
                    if !self.org.setting_error.is_empty() {
                        close = false;
                    }
                }
                Err(e) => {
                    self.desk.message = e;
                    close = false;
                }
            }
        }
        if close {
            self.settings = false;
        }
        if !self.settings {
            self.desk.draft = None;
        }
        if retry {
            self.select(self.selected);
        } else if was_cpu != self.cpu {
            self.refresh(ctx);
        }
    }
}

impl Browser {
    pub fn check_shortcuts(&mut self) {
        let ctx = egui::Context::default();
        let mut send = |key, extra| {
            let modifiers = Modifiers::CTRL | Modifiers::COMMAND | extra;
            let _ = ctx.run(
                egui::RawInput {
                    modifiers,
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |ctx| self.shortcuts(ctx),
            );
        };
        send(Key::T, Modifiers::NONE);
        send(Key::B, Modifiers::NONE);
        send(Key::Plus, Modifiers::NONE);
        send(Key::K, Modifiers::SHIFT | Modifiers::ALT);
        assert_eq!(self.desk.tabs.len(), 2);
        assert!(
            self.nav.focus && self.settings && self.desk.section == 3 && self.review.needs_full()
        );
        self.settings = false;
        self.desk.section = 0;
        self.review.reset();
        self.nav.focus = false;
        let at = self.selected;
        self.choose((at + 1) % self.paths.len(), Modifiers::SHIFT);
        assert!(self.desk.multi.len() >= 2);
        self.choose(at, Modifiers::NONE);
        assert!(self.desk.multi.is_empty());
        println!("Shortcut and range selection checks passed");
    }
}
fn command(ui: &mut Ui, title: &str, key: &str) -> bool {
    if ui
        .add(egui::Button::new(title).shortcut_text(
            if matches!(
                title,
                "Reopen Closed Tab" | "New Tab" | "Close Tab" | "New Window" | "Exit"
            ) {
                key.to_owned()
            } else {
                crate::hotkeys::hint(ui.ctx(), false, key)
            },
        ))
        .clicked()
    {
        ui.close_menu();
        true
    } else {
        false
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum Workspace {
    #[default]
    Essentials,
    Filmstrip,
    Preview,
    Metadata,
    Keywords,
    Collections,
    Inspection,
    LightTable,
}
impl Workspace {
    pub(crate) const ORDER: [Self; 8] = [
        Self::Essentials,
        Self::Filmstrip,
        Self::Preview,
        Self::Metadata,
        Self::Keywords,
        Self::Collections,
        Self::Inspection,
        Self::LightTable,
    ];
    fn title(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::Filmstrip => "Filmstrip",
            Self::Preview => "Preview",
            Self::Metadata => "Metadata",
            Self::Keywords => "Keywords",
            Self::Collections => "Collections",
            Self::Inspection => "Inspection",
            Self::LightTable => "Light Table",
        }
    }
    fn layout(self) -> Layout {
        use dock::Panel::*;
        let mut l = Layout {
            preset: self,
            ..Default::default()
        };
        match self {
            Self::Essentials => {}
            Self::Filmstrip => {
                l.focus = true;
                l.film = true;
            }
            Self::Preview => {
                l.focus = true;
                l.dock.show(Histogram);
            }
            Self::Metadata => {
                l.details = true;
                l.dock.hide(Preview);
                l.dock.hide(Loupe);
                l.dock.show(Metadata);
            }
            Self::Keywords => {
                l.details = true;
                l.dock.show(Favorites);
                l.dock.hide(Preview);
                l.dock.hide(Loupe);
                l.dock.show(Keywords);
            }
            Self::Collections => {
                l.dock.show(Collections);
                l.dock.show(Keywords);
            }
            Self::Inspection => {
                l.dock.show(Loupe);
                l.dock.show(Histogram);
            }
            Self::LightTable => l.hidden = true,
        }
        l
    }
}

impl Browser {
    pub fn remember_tabs(&self) {
        if self.nav.folder.as_os_str().is_empty() {
            return;
        }
        if std::env::var_os("GRAINSTRIDE_CHILD").is_some() {
            return;
        }
        let mut tabs = self.desk.tabs.clone();
        tabs[self.desk.tab] = Tab {
            scroll: self.desk.grid_scroll(),
            folder: self.nav.folder.clone(),
            target: self.paths.get(self.selected).cloned(),
            recursive: self.nav.recursive,
            filter: self.org.filter.clone(),
            layout: self.layout(),
        };
        if let Ok(c) = db() {
            let _ = put(&c, "recent087", &self.desk.recent);
            let _ = put(&c, "tabs08", &(self.desk.tab, tabs));
        }
    }
    pub fn try_restore_tabs(&mut self) -> bool {
        if self.desk.startup != 1 {
            return self.desk.startup == 2;
        }
        let Ok((i, tabs)) = db().and_then(|c| get::<(usize, Vec<Tab>)>(&c, "tabs08")) else {
            return false;
        };
        let Some(t) = tabs.get(i).cloned() else {
            return false;
        };
        self.desk.tabs = tabs;
        self.desk.tab = i;
        self.nav.recursive = t.recursive;
        if t.filter.roots.is_empty() {
            self.navigate(t.folder);
        } else {
            self.run_roots(t.filter.roots.clone(), t.filter.rule.clone());
        }
        self.nav.target = t.target;
        self.org.filter = t.filter;
        self.load_layout(t.layout);
        self.desk.restore = Some(t.scroll);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scroll_restores_after_delayed_facets_and_user_navigation_wins() {
        let mut d = Desk {
            restore: Some(321.5),
            ..Default::default()
        };
        assert_eq!(d.restore_grid(false, false, false), None);
        assert_eq!(d.restore_grid(true, false, false), Some(321.5));
        d.scroll = 95.;
        assert_eq!(d.grid_scroll(), 321.5);
        assert_eq!(d.restore_grid(true, true, false), Some(321.5));
        assert_eq!(d.restore_grid(true, true, false), None);
        d.restore = Some(88.);
        assert_eq!(d.restore_grid(true, false, true), None);
        assert_eq!(d.restore_grid(true, true, false), None);
    }
    #[test]
    fn bridge_stack_and_panel_actions_leave_layout_intact() {
        let mut d = Desk {
            pairs: true,
            ..Default::default()
        };
        let mut paths: Vec<_> = ["a.ARW", "a.jpg", "b.ARW", "b.jpg"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        d.regroup(&mut paths);
        assert_eq!(paths.len(), 2);
        for _ in 0..2 {
            assert!(d.display_stack(Some(Path::new("a.ARW")), true, false));
            assert_eq!(d.expanded.len(), 2);
        }
        assert!(d.display_stack(None, true, true));
        assert_eq!(d.expanded.len(), 4);
        assert!(d.display_stack(Some(Path::new("b.jpg")), false, false));
        assert_eq!(d.expanded.len(), 2);
        assert!(d.display_stack(None, false, true));
        assert!(d.expanded.is_empty());
        let rect = egui::Rect::from_min_max(egui::pos2(10., 10.), egui::pos2(110., 110.));
        d.panel_rects[2] = Some(rect);
        d.maximize_at(Some(rect.center()));
        assert_eq!(d.maximized, Some(Maximized::Group(2)));
        d.maximize_at(None);
        assert_eq!(d.maximized, None);
        assert_eq!(d.panel_rects[2], Some(rect));
        d.maximize_at(Some(egui::pos2(300., 300.)));
        assert_eq!(d.maximized, Some(Maximized::Content));
    }
    #[test]
    fn one_format_needs_no_duplicate_folder_list() {
        let mut d = Desk {
            pairs: true,
            ..Default::default()
        };
        for files in [["a.jpg", "b.JPEG"], ["a.NEF", "b.ARW"], ["a.jpg", "b.png"]] {
            assert!(!d.may_group(&files.map(PathBuf::from)));
        }
        let files = ["a.NEF", "a.jpg"].map(PathBuf::from);
        assert!(d.may_group(&files));
        d.pairs = false;
        assert!(!d.may_group(&files));
        d.manual.push(files.to_vec());
        assert!(d.may_group(&files));
    }
    #[test]
    fn pairs_respect_folder_stem_and_manual_ownership_in_any_order() {
        let files = [
            "one/Été à Brașov.01.JpEg",
            "one/Été à BRAȘOV.01.NEF", // Different non-ASCII letter, no match.
            "one/Été à BRAșOV.01.NEF",
            "one/Été à Brașov.01.xmp",
            "one/.trip.final.3.Cr3",
            "one/.trip.final.3.JPG",
            "two/.trip.final.3.JPG",
            "two/other.NEF",
            "three/other.jpg",
        ]
        .map(PathBuf::from);
        let expected = HashMap::from([
            (files[2].clone(), files[0].clone()),
            (files[4].clone(), files[5].clone()),
        ]);
        assert_eq!(paired_files(files.iter(), &HashSet::new()), expected);
        assert_eq!(paired_files(files.iter().rev(), &HashSet::new()), expected);
        let manual = HashSet::from([&files[2], &files[5]]);
        assert_eq!(
            paired_files(files.iter(), &manual),
            HashMap::from([(files[2].clone(), files[0].clone())])
        );
    }
    #[test]
    fn ambiguous_stems_stay_unpaired_even_when_a_jpeg_is_excluded() {
        let files = [
            "a.jpg", "a.ARW", "A.dng", "b.JPEG", "B.JPG", "b.orf", "c.nef", "c.ARW", "d.jpg",
            "d.jpeg",
        ]
        .map(PathBuf::from);
        for manual in [HashSet::new(), HashSet::from([&files[3]])] {
            assert!(paired_files(files.iter(), &manual).is_empty());
            assert!(paired_files(files.iter().rev(), &manual).is_empty());
        }
    }
    #[cfg(unix)]
    #[test]
    fn pairing_preserves_distinct_non_utf8_stems() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let files = [b"a\xff.NEF", b"A\xff.jpg", b"a\xfe.jpg"]
            .map(|bytes| PathBuf::from(OsStr::from_bytes(bytes)));
        assert_eq!(
            paired_files(files.iter(), &HashSet::new()),
            HashMap::from([(files[0].clone(), files[1].clone())])
        );
    }
    #[test]
    fn pair_scope_and_stack_cover() {
        let mut d = Desk {
            pairs: true,
            ..Default::default()
        };
        let mut paths: Vec<_> = [
            "a.ARW", "a.jpg", "b.jpg", "x/b.NEF", "c.NEF", "c.dng", "c.jpg",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        paths.sort();
        let all = paths.clone();
        let previews = d.regroup(&mut paths);
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[Path::new("a.ARW")], Path::new("a.jpg"));
        assert_eq!(paths.len(), 6);
        assert!(paths.contains(&"a.ARW".into()));
        d.toggle_group(Path::new("a.ARW"));
        paths = all.clone();
        assert!(d.regroup(&mut paths).is_empty());
        assert_eq!(paths, all);
        d.expanded.clear();
        d.manual.push(vec!["b.jpg".into(), "a.ARW".into()]);
        d.regroup(&mut paths);
        assert!(paths.contains(&"b.jpg".into()));
        assert!(!paths.contains(&"a.ARW".into()));
        // A collapsed sequence also hides each RAW's matching JPEG.
        assert!(!paths.contains(&"a.jpg".into()));
        assert_eq!(d.groups[Path::new("a.jpg")].len(), 3);
        d.pairs = false;
        paths = all;
        assert!(d.regroup(&mut paths).is_empty());
        assert!(paths.contains(&"a.jpg".into()));
    }
    #[test]
    fn preference_round_trip_and_defaults() {
        let c = Connection::open_in_memory().unwrap();
        c.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT)", [])
            .unwrap();
        let defaults: Prefs = get(&c, "prefs").unwrap();
        assert!(defaults.xmp);
        assert!(defaults.adobe_xmp_naming && defaults.offer_adobe_edits && !defaults.xmp_develop);
        let old: Prefs = serde_json::from_str("{}").unwrap();
        assert!(old.adobe_xmp_naming && old.offer_adobe_edits && !old.xmp_develop);
        assert!(defaults.pairs && defaults.external.is_none());
        assert!(serde_json::from_str::<Prefs>("{}").unwrap().pairs);
        let mut disabled = defaults.clone();
        disabled.pairs = false;
        disabled.adobe_xmp_naming = false;
        disabled.xmp_develop = true;
        disabled.offer_adobe_edits = false;
        put(&c, "prefs", &disabled).unwrap();
        let restored: Prefs = get(&c, "prefs").unwrap();
        assert!(!restored.adobe_xmp_naming && restored.xmp_develop && !restored.offer_adobe_edits);
        assert!(!get::<Prefs>(&c, "prefs").unwrap().pairs);
        assert_eq!(defaults.ram, 64);
        assert!(!defaults.prefer_vulkan);
        let mut p = Prefs {
            ram: 32,
            external: Some("My editor.exe".into()),
            pairs: true,
            ..Default::default()
        };
        p.appearance = theme::Appearance {
            mode: theme::Mode::Light,
            brightness: -37,
            larger_targets: true,
            text_size: theme::TextSize::Large,
        };
        p.layout.film = true;
        p.layout.details = true;
        p.camera.gpu = false;
        p.prefer_vulkan = true;
        p.camera.clipping = true;
        p.camera.adaptive = false;
        p.camera.edge = 1024;
        p.camera.show_grid = true;
        p.camera.show_optics = true;
        p.camera.show_detail = true;
        p.layout.captions.extra = Caption::Keywords;
        put(&c, "prefs", &p).unwrap();
        let restored: Prefs = get(&c, "prefs").unwrap();
        assert!(restored.layout.film && restored.layout.details && restored.pairs);
        assert_eq!(restored.external, p.external);
        assert_eq!(restored.appearance, p.appearance);
        assert_eq!(restored.ram, 32);
        assert!(restored.prefer_vulkan);
        assert!(restored.camera.clipping && !restored.camera.gpu && !restored.camera.adaptive);
        assert_eq!(restored.camera.edge, 1024);
        assert!(
            restored.camera.show_grid && restored.camera.show_optics && restored.camera.show_detail
        );
        assert!(restored.layout.captions.extra == Caption::Keywords);
        let old: Prefs = serde_json::from_str(r#"{"ram":48}"#).unwrap();
        assert!(old.camera.gpu && old.camera.adaptive && !old.camera.clipping);
        assert_eq!(old.camera.edge, 1600);
        put(&c, "prefs", &defaults).unwrap();
        assert_eq!(get::<Prefs>(&c, "prefs").unwrap().ram, 64);
    }
}
