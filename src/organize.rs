use super::*;
use catalog::{Event, Mark, Rows, Task, key};
use egui::{Key, Ui};
use std::collections::{HashSet, VecDeque};
fn fresh_rating_key(event: &egui::Event, action: usize) -> bool {
    let egui::Event::Key {
        key,
        pressed: true,
        repeat: false,
        ..
    } = event
    else {
        return false;
    };
    match action {
        0..=5 => {
            *key == [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
            ][action]
        }
        11 => matches!(key, Key::X | Key::Delete),
        _ => false,
    }
}
#[test]
fn held_rating_cannot_cascade() {
    let event = |key, repeat| egui::Event::Key {
        key,
        pressed: true,
        repeat,
        physical_key: None,
        modifiers: Default::default(),
    };
    assert!(fresh_rating_key(&event(Key::Num4, false), 4));
    assert!(!fresh_rating_key(&event(Key::Num4, true), 4));
    assert!(!fresh_rating_key(&event(Key::Num4, false), 3));
    assert!(fresh_rating_key(&event(Key::X, false), 11));
}
const LABELS: [(&str, C); 5] = [
    ("Red", C::from_rgb(240, 105, 99)),
    ("Yellow", C::from_rgb(240, 190, 70)),
    ("Green", C::from_rgb(104, 201, 142)),
    ("Blue", C::from_rgb(108, 169, 244)),
    ("Purple", C::from_rgb(190, 141, 238)),
];
pub fn label_text(label: &str, color: C) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(13.);
    job.append("●  ", 0., egui::TextFormat::simple(font.clone(), color));
    job.append(label, 0., egui::TextFormat::simple(font, fg()));
    job
}
pub(crate) fn default_names() -> [String; 5] {
    LABELS.map(|(name, _)| name.to_string())
}
pub(crate) fn valid_names(names: &[String; 5]) -> bool {
    names.iter().enumerate().all(|(i, name)| {
        !name.trim().is_empty()
            && name.trim() == name
            && !name.eq_ignore_ascii_case("(none)")
            && !names[..i].iter().any(|s| s.eq_ignore_ascii_case(name))
    })
}
fn color(label: &str, names: &[String; 5]) -> C {
    if let Some(i) = names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(label))
    {
        return LABELS[i].1;
    }
    LABELS
        .iter()
        .find(|(s, _)| label.eq_ignore_ascii_case(s))
        .map_or(fg(), |v| v.1)
}
const LITERAL_NONE_LABEL: &str = "\0(none)";
fn filter_label_value(label: &str) -> String {
    if label == "(none)" {
        LITERAL_NONE_LABEL.into()
    } else {
        label.into()
    }
}
fn filter_label_display(label: &str) -> &str {
    if label == LITERAL_NONE_LABEL {
        "(none)"
    } else if label == "(none)" {
        "No label"
    } else {
        label
    }
}
fn other_labels(local: &Rows, external: &Rows, names: &[String; 5]) -> Vec<String> {
    let mut labels = std::collections::BTreeMap::new();
    for label in local
        .values()
        .chain(
            external
                .iter()
                .filter(|(key, _)| !local.contains_key(*key))
                .map(|(_, mark)| mark),
        )
        .map(|mark| mark.label.as_str())
        .filter(|label| {
            !label.is_empty() && !names.iter().any(|name| name.eq_ignore_ascii_case(label))
        })
    {
        labels.entry(label.to_ascii_lowercase()).or_insert(label);
    }
    labels.into_values().map(str::to_owned).collect()
}
#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Filter {
    #[serde(default)]
    pub rule: Option<workspace::rules::Rule>,
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub facets: Vec<(usize, String)>,
    #[serde(skip)]
    pub gallery: Option<gallery::Picks>,
    pub text: String,
    #[serde(default)]
    pub(crate) search_metadata: bool,
    rating: u8,
    exact: bool,
    label: String,
    rejected: u8,
    pub(crate) keyword: String,
    pub(crate) collection: String,
    kind: u8,
    #[serde(default)]
    edited: u8,
}
impl Filter {
    pub(crate) fn uses_edits(&self) -> bool {
        self.edited != 0
    }
    fn inactive(&self) -> bool {
        self.rule.is_none()
            && self.roots.is_empty()
            && self.facets.is_empty()
            && self.gallery.is_none()
            && self.text.trim().is_empty()
            && self.rating == 0
            && !self.exact
            && self.label.is_empty()
            && self.rejected == 0
            && self.keyword.is_empty()
            && self.kind == 0
            && self.edited == 0
    }
    /// A named view changes criteria within the current source. Never clone
    /// the folder list or a client shortlist, even temporarily.
    pub(crate) fn view_criteria(&self) -> Self {
        Self {
            rule: self.rule.clone(),
            facets: self.facets.clone(),
            text: self.text.clone(),
            search_metadata: self.search_metadata,
            rating: self.rating,
            exact: self.exact,
            label: self.label.clone(),
            rejected: self.rejected,
            keyword: self.keyword.clone(),
            collection: self.collection.clone(),
            kind: self.kind,
            edited: self.edited,
            ..Default::default()
        }
    }

    pub(crate) fn recall_criteria(&mut self, saved: &Self) {
        let mut next = saved.view_criteria();
        next.roots = std::mem::take(&mut self.roots);
        next.gallery = self.gallery.take();
        *self = next;
    }

    fn uses_marks(&self) -> bool {
        self.rating != 0
            || self.rejected != 0
            || self.rule.is_some()
            || !self.text.is_empty()
            || !self.keyword.is_empty()
            || !self.label.is_empty()
    }

    pub(crate) fn clear_criteria(&mut self) {
        let roots = std::mem::take(&mut self.roots);
        *self = Self {
            roots,
            ..Default::default()
        };
    }

    pub(crate) fn matches(&self, p: &Path, m: &Mark) -> bool {
        if self
            .gallery
            .as_ref()
            .is_some_and(|picks| !picks.contains_key(p))
        {
            return false;
        }
        if self.rule.as_ref().is_some_and(|r| !r.matches(p, m)) {
            return false;
        }
        if self.rating > 0
            && (m.stars < self.rating - 1
                || (self.exact || self.rating == 1) && m.stars != self.rating - 1)
        {
            return false;
        }
        if self.rejected == 1 && m.reject || self.rejected == 2 && !m.reject {
            return false;
        }
        if !self.label.is_empty()
            && !(if self.label == "(none)" {
                m.label.is_empty()
            } else {
                m.label
                    .eq_ignore_ascii_case(filter_label_display(&self.label))
            })
        {
            return false;
        }
        if self.kind == 1 && !decode::raw(p) || self.kind == 2 && decode::raw(p) {
            return false;
        }
        if !self.keyword.is_empty()
            && !m
                .keywords
                .iter()
                .any(|k| k.to_lowercase().contains(&self.keyword))
        {
            return false;
        }
        self.text.is_empty()
            || name(p).to_lowercase().contains(&self.text)
            || m.keywords
                .iter()
                .any(|k| k.to_lowercase().contains(&self.text))
    }

    pub(crate) fn matches_search(
        &self,
        basic: &Self,
        p: &Path,
        m: &Mark,
        facts: &order::Facts,
        edited: bool,
    ) -> bool {
        (self.edited == 0 || (self.edited == 1) == edited)
            && basic.matches(p, m)
            && (self.text.is_empty()
                || self.matches(p, m)
                || self.search_metadata && facts.search(p, &self.text))
    }
}
type Change = (PathBuf, Option<Mark>);
pub struct Organizer {
    pub(crate) names: [String; 5],
    pub read_xmp: bool,
    pub setting_error: String,
    db: catalog::Catalog,
    db_path: Option<PathBuf>,
    local: Rows,
    external: Rows,
    pub sidecars: Vec<PathBuf>,
    pub stamps: index::Stamps,
    import: Option<xmp::Job>,
    report: String,
    pub all: Option<Vec<PathBuf>>,
    pub filter: Filter,
    pub dirty: bool,
    generation: u64,
    pub(crate) tag_revision: u64,
    arranged_revision: u64,
    pub ready: bool,
    pub pending: usize,
    pub error: String,
    keyword: String,
    collection: String,
    undo: VecDeque<Vec<Change>>,
    previous: Option<PathBuf>,
    pub(crate) search_origin: Option<PathBuf>,
}
impl Organizer {
    #[cfg(test)]
    pub(crate) fn isolated(ctx: egui::Context) -> Self {
        Self::at(ctx, None)
    }
    pub fn new(ctx: egui::Context) -> Self {
        Self::at(ctx, catalog::location())
    }
    fn at(ctx: egui::Context, db_path: Option<PathBuf>) -> Self {
        Self {
            names: default_names(),
            db: catalog::Catalog::start(ctx, db_path.clone()),
            read_xmp: db_path
                .as_ref()
                .is_none_or(|p| !p.with_file_name("xmp.disabled").is_file()),
            db_path,
            setting_error: String::new(),
            local: Rows::new(),
            external: Rows::new(),
            sidecars: vec![],
            stamps: Default::default(),
            import: None,
            report: String::new(),
            all: None,
            filter: Default::default(),
            dirty: false,
            generation: 0,
            tag_revision: 0,
            arranged_revision: 0,
            ready: false,
            pending: 0,
            error: String::new(),
            keyword: String::new(),
            collection: String::new(),
            undo: VecDeque::new(),
            previous: None,
            search_origin: None,
        }
    }
    pub fn reset(&mut self) {
        self.generation += 1;
        self.tag_revision += 1;
        self.local.clear();
        self.external.clear();
        self.sidecars.clear();
        self.stamps.clear();
        self.import = None;
        self.report.clear();
        self.ready = false;
        self.all = None;
        self.filter = Default::default();
        self.undo.clear();
        self.previous = None;
        self.search_origin = None;
        self.dirty = false;
        self.selection_changed();
    }
    pub fn selection_changed(&mut self) {
        self.keyword.clear();
        self.collection.clear();
    }
    pub fn start(
        &mut self,
        paths: &[PathBuf],
        ctx: egui::Context,
        index: Option<PathBuf>,
        force: bool,
    ) {
        self.load(paths);
        if !self.read_xmp {
            self.stamps.clear();
            return;
        }
        if !paths.is_empty() {
            self.import = Some(xmp::start(
                ctx,
                paths,
                &self.sidecars,
                index,
                std::mem::take(&mut self.stamps),
                force,
            ));
        }
    }
    pub(crate) fn start_path_source(&mut self, paths: &[PathBuf], ctx: egui::Context) {
        self.generation += 1;
        self.import = None;
        self.local.clear();
        self.external.clear();
        self.sidecars.clear();
        self.stamps.clear();
        self.tag_revision += 1;
        self.load(paths);
        if self.read_xmp && !paths.is_empty() {
            self.import = Some(xmp::start_sources(ctx, paths, None));
        }
    }
    pub fn toggle_xmp(&mut self, ctx: &egui::Context, visible: &[PathBuf], scanning: bool) {
        self.setting_error = match self.db_path.as_ref() {
            Some(db) => catalog::set_xmp(db, self.read_xmp)
                .err()
                .map(|e| format!("Could not save setting · {e}"))
                .unwrap_or_default(),
            None => "No settings directory".into(),
        };
        self.import = None;
        self.external.clear();
        self.tag_revision += 1;
        for local in self.local.values_mut() {
            local.inherit(&Mark::default());
        }
        self.report.clear();
        self.dirty = true;
        if self.read_xmp && !scanning {
            let paths = self.all.as_deref().unwrap_or(visible);
            if !paths.is_empty() {
                self.import = Some(xmp::start(
                    ctx.clone(),
                    paths,
                    &self.sidecars,
                    None,
                    Default::default(),
                    true,
                ));
            }
        }
        ctx.request_repaint();
    }
    pub(crate) fn reload_visible(&mut self, visible: &[PathBuf]) {
        let all = self.all.take();
        self.load(all.as_deref().unwrap_or(visible));
        self.all = all;
    }
    pub fn load(&mut self, paths: &[PathBuf]) {
        let dirs = paths
            .iter()
            .filter_map(|p| p.parent())
            .collect::<HashSet<_>>()
            .into_iter()
            .map(Path::to_owned)
            .collect();
        self.ready = false;
        if self.db.tx.send(Task::Load(self.generation, dirs)).is_err() {
            self.error = "Catalog offline".into();
        }
    }
    pub(crate) fn mark(&self, path: &Path) -> Option<&Mark> {
        self.local
            .get(key(path))
            .or_else(|| self.external.get(key(path)))
    }
    pub(crate) fn restoring_catalog(&self) -> bool {
        !self.ready && self.error.is_empty()
            || self.import.is_some() && self.filter != Filter::default()
    }
    pub(crate) fn folder_generation(&self) -> u64 {
        self.generation
    }
    pub(crate) fn editable(&self) -> bool {
        self.ready
    }
    pub(crate) fn save(&mut self, p: &Path, mark: Option<Mark>, remember: bool) {
        if !self.editable() {
            return;
        }
        let mut mark = mark;
        if let Some(m) = &mut mark {
            if remember {
                m.edited(self.mark(p).unwrap_or(&Mark::default()));
            }
            m.inherit(self.external.get(key(p)).unwrap_or(&Mark::default()));
        }
        if self
            .db
            .tx
            .send(Task::Save(p.to_owned(), mark.clone()))
            .is_err()
        {
            self.error = "Catalog offline · edit not saved".into();
            self.ready = false;
            return;
        }
        self.pending += 1;
        self.tag_revision += 1;
        let old = if let Some(m) = mark {
            self.local.insert(key(p).to_vec(), m)
        } else {
            self.local.remove(key(p))
        };
        if remember {
            self.undo.push_back(vec![(p.to_owned(), old)]);
            if self.undo.len() > 100 {
                self.undo.pop_front();
            }
        }
        // update_catalog observes tag_revision. A rating in a name-sorted
        // folder must not tear down the selection, prefetch queue or pairs.
    }
    // The second pane can target a folder outside the primary catalog view.
    // Use its real prior row for undo and only persist the explicitly edited mask.
    pub(crate) fn save_from_pane(&mut self, p: &Path, previous: Option<Mark>, next: Mark) {
        let pending = self.pending;
        self.save(p, Some(next), false);
        if self.pending > pending {
            self.undo.push_back(vec![(p.to_owned(), previous)]);
            if self.undo.len() > 100 {
                self.undo.pop_front();
            }
        }
    }
    pub fn undo(&mut self) {
        if self.editable()
            && let Some(changes) = self.undo.pop_back()
        {
            for (p, m) in changes {
                self.save(&p, m, false);
            }
        }
    }
    pub(crate) fn paint_keywords(&mut self, paths: &[PathBuf], words: &str, remove: bool) {
        if !self.editable() {
            return;
        }
        let mut brush = Vec::new();
        catalog::add(&mut brush, words);
        let mut changes = vec![];
        for p in paths {
            let mut next = self.mark(p).cloned().unwrap_or_default();
            let original = next.keywords.clone();
            if remove {
                next.keywords
                    .retain(|v| !brush.iter().any(|w| v.to_lowercase() == w.to_lowercase()));
            } else {
                catalog::add(&mut next.keywords, words);
            }
            if original == next.keywords {
                continue;
            }
            next.mask |= 8;
            let old = self.local.get(key(p)).cloned();
            self.save(p, Some(next), false);
            if !self.editable() {
                break;
            }
            changes.push((p.clone(), old));
        }
        if !changes.is_empty() {
            self.undo.push_back(changes);
            if self.undo.len() > 100 {
                self.undo.pop_front();
            }
        }
    }
    pub fn count(&self, n: usize) -> String {
        if let Some(all) = &self.all {
            format!(
                "{n} / {} photo{}",
                all.len(),
                if all.len() == 1 { "" } else { "s" }
            )
        } else {
            format!("{n} photo{}", if n == 1 { "" } else { "s" })
        }
    }
    pub fn status(&self, ui: &mut Ui) {
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        } else if self.pending > 0 {
            ui.small("Saving…");
        } else if !self.ready {
            ui.small("Loading catalog…");
        } else if self.import.is_some() {
            ui.small("Reading XMP…");
        }
    }
    pub fn badge(&self, p: &Path, painter: &egui::Painter, r: egui::Rect) {
        let Some(m) = self.mark(p) else {
            return;
        };
        if m == &Mark::default() {
            return;
        }
        let bg = bg();
        let origin = r.left_top() + egui::vec2(4., 4.);
        let mut text = if m.reject {
            "X  ".to_owned()
        } else {
            String::new()
        };
        text.push_str(&"★".repeat(m.stars as usize));
        if !m.keywords.is_empty() {
            text.push_str("  #");
        }
        let g = painter.layout_no_wrap(
            text,
            egui::FontId::proportional(12.),
            if m.reject {
                egui::Color32::from_rgb(229, 77, 68)
            } else {
                accent()
            },
        );
        let pad = if m.label.is_empty() { 5. } else { 20. };
        painter.rect_filled(
            egui::Rect::from_min_size(origin, egui::vec2(pad + g.size().x + 5., 20.)),
            3.,
            bg,
        );
        if !m.label.is_empty() {
            painter.circle_filled(
                origin + egui::vec2(10., 10.),
                5.,
                color(&m.label, &self.names),
            );
        }
        painter.galley(origin + egui::vec2(pad, 2.), g, accent());
    }
}
impl Browser {
    pub fn update_catalog(&mut self, ctx: &egui::Context) {
        let o = &mut self.org;
        while let Ok(event) = o.db.rx.try_recv() {
            match event {
                Event::Loaded(id, res) if id == o.generation => match res {
                    Ok(mut rows) => {
                        for (k, m) in &mut rows {
                            m.inherit(o.external.get(k).unwrap_or(&Mark::default()));
                        }
                        o.tag_revision += 1;
                        o.local = rows;
                        o.ready = true;
                    }
                    Err(e) => o.error = format!("Catalog unavailable · {e}"),
                },
                Event::Loaded(..) => {}
                Event::Saved(res) => {
                    o.pending = o.pending.saturating_sub(1);
                    if let Err(e) = res {
                        o.error = format!("Edit not saved · {e}");
                        o.undo.clear();
                        if self.nav.scan.is_none() {
                            let paths = o.all.take();
                            o.load(paths.as_deref().unwrap_or(&self.paths));
                            o.all = paths;
                        }
                    }
                }
            }
        }
        if let Some(rx) = &o.import {
            match rx.rx.try_recv() {
                Ok(report) => {
                    o.report = format!("XMP · {} read · {} skipped", report.read, report.skipped);
                    for (k, m) in report.rows {
                        if let Some(local) = o.local.get_mut(&k) {
                            local.inherit(&m);
                        }
                        o.external.insert(k, m);
                    }
                    if report.done {
                        o.tag_revision += 1;
                        if self.bench.is_some() {
                            println!(
                                "XMP,{},{},{},{}",
                                report.read, report.skipped, report.hits, report.ms
                            );
                        }
                        o.import = None;
                    } else {
                        ctx.request_repaint();
                    }
                    if o.filter != Filter::default() {
                        o.dirty = true;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    o.import = None;
                    o.report = "XMP read failed".into();
                }
                _ => {}
            }
        }
        let order = self.desk.captions.order;
        if o.arranged_revision != o.tag_revision {
            o.arranged_revision = o.tag_revision;
            o.dirty |= order.uses_marks() || o.filter.uses_marks();
        }
        if !o.dirty || self.nav.scan.is_some() {
            return;
        }
        o.dirty = false;
        let grouped =
            order.active() || self.desk.may_group(o.all.as_deref().unwrap_or(&self.paths));
        if !grouped && o.filter.inactive() && o.all.is_none() {
            return;
        }
        let had_selection = !self.paths.is_empty();
        let mut selected = self
            .paths
            .get(self.selected)
            .cloned()
            .or_else(|| o.previous.take());
        let original = selected.clone();
        if o.filter.text.trim().is_empty() {
            selected = o.search_origin.take().or(selected);
        }
        if !grouped && o.filter.inactive() {
            self.paths = o.all.take().unwrap();
        } else if o.filter.inactive() {
            // Keep the original sorted list only when a stack or custom
            // order needs it. Skip a metadata lookup per photo.
            if let Some(all) = &o.all {
                self.paths.clone_from(all);
            } else {
                o.all = Some(self.paths.clone());
            }
        } else {
            let mut f = o.filter.clone();
            f.text = f.text.trim().to_lowercase();
            f.keyword = f.keyword.trim().to_lowercase();
            let mut basic = f.clone();
            basic.text.clear();
            if o.all.is_none() {
                o.all = Some(std::mem::take(&mut self.paths));
            }
            let empty = Mark::default();
            self.paths = o
                .all
                .as_ref()
                .unwrap()
                .iter()
                .filter(|p| {
                    let mark = o.mark(p).unwrap_or(&empty);
                    f.matches_search(
                        &basic,
                        p,
                        mark,
                        &self.nav.facts,
                        f.uses_edits() && self.store.edits.contains(p),
                    ) && self.nav.facts.accept(p, &f.facets)
                })
                .cloned()
                .collect();
        }
        if let Some(path) = self.desk.scrub.take() {
            selected = Some(path);
        }
        let pairs = if self.path_source.is_some() {
            Default::default()
        } else {
            self.desk.regroup(&mut self.paths)
        };
        let source_changed = selected
            .as_ref()
            .is_some_and(|p| self.store.pairs.get(p) != pairs.get(p));
        if self.store.pairs != pairs {
            // The thumbnail LRU distinguishes paired and individual sources.
            // Expanding a stack does not invalidate either pane's other tiles.
            self.review.clear_tiles();
            self.nav.tiles.pairs = pairs.clone();
            self.store.pairs = pairs;
        }
        if self.path_source.is_none() {
            order.sort(&mut self.paths, o, &self.nav.facts);
        }
        if let Some(p) = &selected
            && let Some(group) = self.desk.groups.get(p)
            && !self.desk.expanded.contains(p)
        {
            selected = Some(group[0].clone());
        }
        if !self.desk.multi.is_empty() {
            let visible: std::collections::HashSet<_> = self.paths.iter().collect();
            self.desk.multi.retain(|p| visible.contains(p));
        }
        self.desk.anchor = None;
        self.ahead.cancel();
        self.nav.reveal = true;
        let index = selected.as_ref().map_or(0, |p| {
            if order.active() || self.path_source.is_some() {
                self.paths
                    .iter()
                    .position(|q| q == p)
                    .unwrap_or(self.selected)
            } else {
                self.paths.binary_search(p).unwrap_or_else(|i| i)
            }
            .min(self.paths.len().saturating_sub(1))
        });
        if selected.is_some()
            && self.paths.get(index) == selected.as_ref()
            && had_selection
            && !source_changed
            && selected == original
        {
            self.selected = index;
        } else {
            self.org.selection_changed();
            self.select(index);
        }
        if self.paths.is_empty() {
            self.org.previous = selected;
            self.info = "No matches · clear filters".into();
        }
        ctx.request_repaint();
    }

    pub fn measure_filters(&mut self, ctx: &egui::Context) -> bool {
        if self.org.import.is_some() || !self.org.ready && self.org.error.is_empty() {
            return false;
        }
        let n = self.paths.len();
        for (label, f) in [
            (
                "stars",
                Filter {
                    rating: 4,
                    ..Default::default()
                },
            ),
            (
                "raw",
                Filter {
                    kind: 1,
                    ..Default::default()
                },
            ),
            (
                "search",
                Filter {
                    text: ".nef".to_owned(),
                    ..Default::default()
                },
            ),
            ("reset", Filter::default()),
        ] {
            let start = Instant::now();
            self.org.filter = f;
            self.org.dirty = true;
            self.update_catalog(ctx);
            bench::sample(label, start.elapsed().as_secs_f64() * 1000.);
            println!("MATCH,{label},{}", self.paths.len());
        }
        assert_eq!(self.paths.len(), n);
        true
    }
    pub fn clear_filter(&mut self, ui: &mut Ui) {
        if self.org.filter != Filter::default() && ui.button("Clear filters").clicked() {
            self.org.filter.clear_criteria();
            self.org.dirty = true;
            ui.ctx().request_repaint();
        }
    }
    pub fn organize_keys(&mut self, ctx: &egui::Context) {
        let o = &mut self.org;
        if !o.editable()
            || self.desk.popup.is_open()
            || self.editor.is_some()
            || ctx.wants_keyboard_input()
        {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z)) {
            o.undo();
            return;
        }
        let mods = ctx.input(|i| i.modifiers);
        let digit = ctx.input(|i| {
            [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::V,
                Key::X,
                Key::Quote,
                Key::Comma,
                Key::Period,
            ]
            .iter()
            .position(|k| i.key_pressed(*k))
        });
        if mods.command && mods.alt {
            match digit {
                Some(n @ 1..=5) => {
                    o.filter.rating = n as u8 + 1;
                    o.filter.exact = mods.shift;
                }
                Some(n @ 6..=9) => o.filter.label = o.names[n - 6].clone(),
                _ if ctx.input(|i| i.key_pressed(Key::A)) => o.filter.clear_criteria(),
                _ => return,
            }
            o.dirty = true;
            ctx.request_repaint();
            return;
        }
        let action = if mods.alt && !mods.command && ctx.input(|i| i.key_pressed(Key::Delete)) {
            11
        } else if let Some(n) = digit
            && !mods.alt
            && ((!mods.shift && n <= 9) || (n <= 11 && mods.is_none()) || (n >= 12 && mods.command))
        {
            n
        } else {
            return;
        };
        let advance = self.desk.captions.advance
            && self.desk.multi.is_empty()
            && matches!(action, 0..=5 | 11);
        if advance && !ctx.input(|i| i.events.iter().any(|e| fresh_rating_key(e, action))) {
            return;
        }
        self.label_action(action);
        if advance && self.org.editable() && self.selected + 1 < self.paths.len() {
            self.select(self.selected + 1);
        }
        ctx.request_repaint();
    }
    pub fn label_action(&mut self, action: usize) {
        let o = &mut self.org;
        let Some(active) = self.paths.get(self.selected) else {
            return;
        };
        let mut edit = |p: &Path| {
            let mut m = o.mark(p).cloned().unwrap_or_default();
            match action {
                0..=5 => {
                    m.stars = action as u8;
                    m.mask |= 1;
                }
                6..=10 => toggle_label(&mut m, &o.names[action - 6]),
                11 => m.reject = !m.reject,
                _ => {
                    m.stars = match action {
                        12 => u8::from(m.stars == 0),
                        13 => m.stars.saturating_sub(1),
                        _ => (m.stars + 1).min(5),
                    };
                    m.mask |= 1;
                }
            }
            o.save(p, Some(m), true);
        };

        if self.desk.multi.is_empty() {
            edit(active)
        } else {
            for p in &self.desk.multi {
                edit(p)
            }
        }
    }
    pub fn filters(&mut self, ui: &mut Ui) {
        ui.small(format!(
            "Scope: {}",
            self.path_source.as_ref().map(|s| s.label()).unwrap_or(
                if self.nav.recursive || !self.org.filter.roots.is_empty() {
                    "Folders and subfolders"
                } else {
                    "Current folder"
                }
            )
        ));
        if self.org.filter.search_metadata
            && !self.org.filter.text.trim().is_empty()
            && self.nav.facts.loading()
        {
            ui.small("Reading camera metadata · results updating…");
        }
        let o = &mut self.org;
        let prev = o.filter.clone();
        if let Some(picks) = &o.filter.gallery {
            ui.strong(format!("Client picks • {}", picks.len()));
            if let Some(note) = self.paths.get(self.selected).and_then(|p| picks.get(p)) {
                ui.label(note);
            }
        }
        let count = o.count(self.paths.len());
        ui.horizontal(|ui| {
            ui.small(count);
            if ui.small_button("Clear all").clicked() {
                o.filter.clear_criteria();
            }
        });
        ui.horizontal_wrapped(|ui| {
            if !o.filter.text.trim().is_empty() {
                if ui
                    .small_button(format!("Search: {} x", o.filter.text))
                    .clicked()
                {
                    o.filter.text.clear();
                }
            }
            if o.filter.rating != 0 {
                if ui
                    .small_button(format!(
                        "Stars {}{} x",
                        o.filter.rating - 1,
                        if o.filter.exact || o.filter.rating == 1 {
                            ""
                        } else {
                            "+"
                        }
                    ))
                    .clicked()
                {
                    o.filter.rating = 0;
                    o.filter.exact = false;
                }
            }
            if !o.filter.label.is_empty()
                && ui
                    .small_button(format!("{} x", filter_label_display(&o.filter.label)))
                    .clicked()
            {
                o.filter.label.clear();
            }
            if o.filter.kind != 0
                && ui
                    .small_button(if o.filter.kind == 1 {
                        "RAW x"
                    } else {
                        "Non-RAW x"
                    })
                    .clicked()
            {
                o.filter.kind = 0;
            }
            if o.filter.rejected != 0
                && ui
                    .small_button(if o.filter.rejected == 1 {
                        "Hide rejected x"
                    } else {
                        "Rejected x"
                    })
                    .clicked()
            {
                o.filter.rejected = 0;
            }
            if !o.filter.keyword.is_empty()
                && ui.small_button(format!("{} x", o.filter.keyword)).clicked()
            {
                o.filter.keyword.clear();
            }
            if o.filter.rule.is_some() && ui.small_button("Smart rule x").clicked() {
                o.filter.rule = None;
            }
            if o.filter.edited != 0
                && ui
                    .small_button(if o.filter.edited == 1 {
                        "Edited x"
                    } else {
                        "Unedited x"
                    })
                    .clicked()
            {
                o.filter.edited = 0;
            }
            let mut remove = None;
            for (i, (field, value)) in o.filter.facets.iter().enumerate() {
                if ui
                    .small_button(format!(
                        "{}: {value} x",
                        order::COLS.get(*field).unwrap_or(&"Metadata")
                    ))
                    .clicked()
                {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                o.filter.facets.remove(i);
            }
        });
        ui.checkbox(&mut o.filter.search_metadata, "Search camera metadata")
            .on_hover_text("Reads camera, lens, capture date, ISO and aperture in the background for this source.");
        ui.add_enabled_ui(o.ready, |ui| {
            ui.spacing_mut().item_spacing.y = 5.;
            let f = &mut o.filter;

            ui.small("Star rating");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for i in 0..=6 {
                    let label = if i == 0 {
                        "All".into()
                    } else {
                        (i - 1).to_string()
                    };
                    if ui
                        .selectable_label(f.rating == i, label)
                        .on_hover_text(if i == 1 { "Unrated" } else { "Star rating" })
                        .clicked()
                    {
                        f.rating = i;
                        if ui.input(|s| s.modifiers.shift) {
                            f.exact = false;
                        }
                    }
                }
            });
            ui.checkbox(&mut f.exact, "Exact stars")
                .on_hover_text("Off means this many stars or more. 0 always means unrated.");
            choose(
                ui,
                "reject",
                &mut f.rejected,
                &["All flags", "Hide rejected", "Rejected only"],
            );
            choose(
                ui,
                "kind",
                &mut f.kind,
                &["All file types", "RAW only", "Non-RAW only"],
            );
            choose(
                ui,
                "edited",
                &mut f.edited,
                &["All edit states", "Edited", "Unedited"],
            );
            egui::ComboBox::from_id_salt("labels")
                .width(ui.available_width())
                .selected_text(if f.label.is_empty() {
                    "All labels"
                } else {
                    filter_label_display(&f.label)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.label, String::new(), "All labels");
                    ui.selectable_value(&mut f.label, "(none)".into(), "No label");
                    for (name, (_, c)) in o.names.iter().zip(LABELS) {
                        ui.selectable_value(&mut f.label, name.clone(), label_text(name, c));
                    }
                    for label in other_labels(&o.local, &o.external, &o.names) {
                        ui.selectable_value(&mut f.label, filter_label_value(&label), label);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut f.keyword)
                    .hint_text("Keyword contains")
                    .desired_width(f32::INFINITY),
            );
            if !o.read_xmp {
                ui.small("XMP off · Settings (P)");
            } else if !o.report.is_empty() {
                ui.small(&o.report);
            }
        });
        let mut previous_criteria = prev.clone();
        let mut current_criteria = o.filter.clone();
        if current_criteria.text.trim().is_empty() && previous_criteria.text.trim().is_empty() {
            previous_criteria.search_metadata = false;
            current_criteria.search_metadata = false;
        }
        if previous_criteria != current_criteria {
            o.dirty = true;
            ui.ctx().request_repaint();
        }
        ui.separator();
        self.facets_ui(ui);
    }

    pub fn organize_editor(&mut self, ui: &mut Ui) {
        let Some(p) = self.paths.get(self.selected) else {
            return;
        };
        let o = &mut self.org;
        let old = o.mark(p).cloned().unwrap_or_default();
        let mut m = old.clone();
        ui.separator();
        ui.add_enabled_ui(o.editable(), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 5.);
            ui.horizontal_wrapped(|ui| {
                for i in 1..=5 {
                    let on = i <= m.stars;
                    if ui
                        .add(
                            egui::Button::new(Text::new("★").size(19.).color(if on {
                                accent()
                            } else {
                                panel().lerp_to_gamma(muted(), 0.68)
                            }))
                            .frame(false),
                        )
                        .on_hover_text(format!("{i} stars · click again to clear"))
                        .clicked()
                    {
                        m.stars = if m.stars == i { 0 } else { i };
                    }
                }
                if ui
                    .selectable_label(
                        m.reject,
                        Text::new("Reject").color(if m.reject {
                            ui.visuals().error_fg_color
                        } else {
                            fg()
                        }),
                    )
                    .on_hover_text("X · Toggle reject, keep the file")
                    .clicked()
                {
                    m.reject = !m.reject;
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (i, (_, c)) in LABELS.iter().enumerate() {
                    let s = &o.names[i];
                    let mut b = egui::Button::new("")
                        .fill(*c)
                        .min_size(egui::vec2(21., 17.));
                    if m.label.eq_ignore_ascii_case(s) {
                        b = b.stroke(egui::Stroke::new(2.0_f32, fg()));
                    }
                    if ui
                        .add(b)
                        .on_hover_text(format!("{} · {}", s, ["6", "7", "8", "9", "V"][i]))
                        .clicked()
                    {
                        toggle_label(&mut m, s);
                    }
                }
                if m.label.is_empty() {
                    ui.small("No label");
                } else if ui.small_button(format!("{} ×", m.label)).clicked() {
                    m.label.clear();
                }
            });
            tags(ui, "Keywords", &mut o.keyword, &mut m.keywords);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!o.undo.is_empty(), egui::Button::new("Undo").small())
                    .on_hover_text("Ctrl+Z · undo last organizing edit")
                    .clicked()
                {
                    o.undo();
                }
                if o.local.contains_key(key(p)) {
                    if ui
                        .small_button("Reset local")
                        .on_hover_text("Remove local edits and restore source metadata")
                        .clicked()
                    {
                        o.save(p, None, true);
                    }
                } else if o.external.contains_key(key(p)) {
                    ui.small("XMP");
                }
            });
        });
        if old != m {
            for other in self.desk.multi.iter().filter(|x| *x != p) {
                let mut item = o.mark(other).cloned().unwrap_or_default();
                if old.stars != m.stars {
                    item.stars = m.stars;
                }
                if old.label != m.label {
                    item.label.clone_from(&m.label);
                }
                if old.reject != m.reject {
                    item.reject = m.reject;
                }
                for (list, before, after) in [
                    (&mut item.keywords, &old.keywords, &m.keywords),
                    (&mut item.collections, &old.collections, &m.collections),
                ] {
                    list.retain(|v| !before.contains(v) || after.contains(v));
                    for tag in after {
                        if !before.contains(tag) && !list.contains(tag) {
                            list.push(tag.clone());
                        }
                    }
                }
                o.save(other, Some(item), true);
            }
            o.save(p, Some(m), true);
        }
    }
    pub fn summary_mark(&self, ui: &mut Ui) {
        if let Some(p) = self.paths.get(self.selected)
            && let Some(m) = self.org.mark(p)
        {
            ui.colored_label(accent(), "★".repeat(m.stars as usize));
            if !m.label.is_empty() {
                ui.label(label_text(&m.label, color(&m.label, &self.org.names)));
            }
            if m.reject {
                ui.colored_label(ui.visuals().error_fg_color, "REJECT");
            }
        }
    }
}
fn tags(ui: &mut Ui, title: &str, draft: &mut String, list: &mut Vec<String>) {
    ui.horizontal(|ui| {
        let edit = ui
            .add(
                egui::TextEdit::singleline(draft)
                    .hint_text(title)
                    .desired_width((ui.available_width() - 45.).max(60.))
                    .char_limit(500),
            )
            .on_hover_text("Separate entries with commas, then press Enter or Add");
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if ui.small_button("Add").clicked() || enter {
            catalog::add(list, draft);
            draft.clear();
            if enter {
                edit.request_focus();
            }
        }
    });
    if !list.is_empty() {
        ui.horizontal_wrapped(|ui| {
            list.retain(|v| {
                !ui.small_button(format!("{v} ×"))
                    .on_hover_text("Remove")
                    .clicked()
            });
        });
    }
}
fn choose(ui: &mut Ui, id: &str, index: &mut u8, choices: &[&str]) {
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .selected_text(choices[*index as usize])
        .show_ui(ui, |ui| {
            for (i, s) in choices.iter().enumerate() {
                ui.selectable_value(index, i as u8, *s);
            }
        });
}
fn toggle_label(m: &mut Mark, s: &str) {
    m.label = if m.label.eq_ignore_ascii_case(s) {
        String::new()
    } else {
        s.into()
    };
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_choices_use_effective_marks_and_deduplicate() {
        let mut external = Rows::new();
        let mut local = Rows::new();
        let mark = |label: &str| Mark {
            label: label.into(),
            ..Default::default()
        };
        external.insert(b"one".to_vec(), mark("Old foreign"));
        local.insert(b"one".to_vec(), mark("Approved"));
        external.insert(b"two".to_vec(), mark("approved"));
        external.insert(b"three".to_vec(), mark("Red"));
        let labels = other_labels(&local, &external, &default_names());
        assert_eq!(labels.len(), 1);
        assert!(labels[0].eq_ignore_ascii_case("Approved"));
    }
    #[test]
    fn literal_none_label_is_distinct_from_unlabelled_and_survives_saved_view() {
        let literal = Mark {
            label: "(none)".into(),
            ..Default::default()
        };
        let empty = Mark::default();
        let mut filter = Filter {
            label: filter_label_value("(none)"),
            ..Default::default()
        };
        let path = Path::new("photo.jpg");
        assert!(filter.matches(path, &literal));
        assert!(!filter.matches(path, &empty));
        let saved = serde_json::to_string(&filter).unwrap();
        let restored: Filter = serde_json::from_str(&saved).unwrap();
        assert!(restored.matches(path, &literal));
        filter.label = "(none)".into();
        assert!(filter.matches(path, &empty));
        assert!(!filter.matches(path, &literal));
    }
    #[test]
    fn painted_keywords_undo_as_one_gesture() {
        let root = std::env::temp_dir().join(format!("fb-keywords-{}", std::process::id()));
        let mut o = Organizer::at(egui::Context::default(), Some(root.join("catalog.db")));
        o.ready = true;
        let paths = [root.join("first.jpg"), root.join("last.jpg")];
        o.external.insert(
            key(&paths[0]).to_vec(),
            Mark {
                stars: 4,
                keywords: vec!["Sea".into()],
                ..Default::default()
            },
        );
        o.paint_keywords(&paths, "Clouds,sea", false);
        assert_eq!(o.mark(&paths[0]).unwrap().keywords, ["Sea", "Clouds"]);
        assert_eq!(o.mark(&paths[0]).unwrap().stars, 4);
        o.paint_keywords(&paths, "SEA", true);
        assert_eq!(o.mark(&paths[1]).unwrap().keywords, ["Clouds"]);
        o.undo();
        o.undo();
        assert_eq!(o.mark(&paths[0]).unwrap().keywords, ["Sea"]);
        assert!(o.mark(&paths[1]).is_none());
    }
    #[test]
    fn toggle_preserves_local_overrides_after_restart() {
        let root = std::env::temp_dir().join(format!(
            "gs-toggle-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db = root.join("local.db");
        let p = root.join("photo.dng");
        let side = p.with_extension("xmp");
        let ctx = egui::Context::default();
        let paths = std::slice::from_ref(&p);
        let launch = || Organizer::at(ctx.clone(), Some(db.clone()));
        {
            let mut o = launch();
            assert!(o.read_xmp);
            o.ready = true;
            o.external.insert(
                key(&p).to_vec(),
                Mark {
                    stars: 3,
                    label: "Red".into(),
                    ..Default::default()
                },
            );
            let mut changed = o.mark(&p).unwrap().clone();
            changed.stars = 5;
            o.save(&p, Some(changed), true);
            o.read_xmp = false;
            o.toggle_xmp(&ctx, paths, false);
            assert_eq!(o.mark(&p).unwrap().stars, 5);
            assert!(o.mark(&p).unwrap().label.is_empty());
        }
        std::fs::write(
            &side,
            r#"<m xmlns:a="http://ns.adobe.com/xap/1.0/" a:Rating="2" a:Label="Blue"/>"#,
        )
        .unwrap();
        {
            let mut o = launch();
            assert!(!o.read_xmp);
            o.sidecars.push(side.clone());
            o.start(paths, ctx.clone(), None, false);
            assert!(o.import.is_none());
            let Event::Loaded(_, Ok(rows)) =
                o.db.rx
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap()
            else {
                panic!()
            };
            o.local = rows;
            o.ready = true;
            assert_eq!(o.mark(&p).unwrap().stars, 5);
            assert!(o.mark(&p).unwrap().label.is_empty());
            o.read_xmp = true;
            o.toggle_xmp(&ctx, paths, false);
            let report = o
                .import
                .as_ref()
                .unwrap()
                .rx
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap();
            o.external = report.rows;
            let m = o.local.get_mut(key(&p)).unwrap();
            m.inherit(&o.external[key(&p)]);
            assert_eq!(m.stars, 5);
            assert_eq!(m.label, "Blue");
            o.save(&p, None, true);
            assert_eq!(o.mark(&p).unwrap().stars, 2);
            o.undo();
            assert_eq!(o.mark(&p).unwrap().stars, 5);
        }
        assert!(launch().read_xmp);
        for file in [side, db] {
            std::fs::remove_file(file).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn combination_and_unrated() {
        let p = Path::new("Track.NEF");
        let mut m = Mark {
            stars: 4,
            label: "Green".into(),
            keywords: vec!["Été".into()],
            collections: vec!["Portfolio".into()],
            ..Default::default()
        };
        let mut f = Filter {
            rating: 4,
            keyword: "été".into(),
            label: "green".into(),
            text: "track".into(),
            kind: 1,
            collection: "portfolio".into(),
            rejected: 1,
            ..Default::default()
        };
        assert!(f.matches(p, &m));
        f.exact = true;
        assert!(!f.matches(p, &m));
        f.rating = 5;
        assert!(f.matches(p, &m));
        m.reject = true;
        assert!(!f.matches(p, &m));
        f.rejected = 2;
        assert!(f.matches(p, &m));
        f.exact = false;
        f.rating = 1;
        assert!(!f.matches(p, &m));
        m.stars = 0;
        assert!(f.matches(p, &m));
        f.kind = 2;
        assert!(!f.matches(p, &m));
    }
    #[test]
    fn edited_filter_combines_with_text() {
        let path = Path::new("portrait.nef");
        let f = Filter {
            edited: 1,
            text: "portrait".into(),
            ..Default::default()
        };
        let mut basic = f.clone();
        basic.text.clear();
        let facts = order::Facts::default();
        assert!(f.matches_search(&basic, path, &Mark::default(), &facts, true));
        assert!(!f.matches_search(&basic, path, &Mark::default(), &facts, false));
        let unedited = Filter {
            edited: 2,
            ..f.clone()
        };
        assert!(unedited.matches_search(&basic, path, &Mark::default(), &facts, false));
        assert!(!unedited.matches_search(&basic, path, &Mark::default(), &facts, true));
    }
    #[test]
    fn local_fields_win_when_xmp_arrives_late() {
        let mut m = Mark {
            stars: 2,
            ..Default::default()
        };
        m.edited(&Mark::default());
        let mut x = Mark {
            stars: 5,
            label: "Red".into(),
            reject: true,
            keywords: vec!["Sea".into()],
            ..Default::default()
        };
        m.inherit(&x);
        assert_eq!(m.stars, 2);
        assert!(m.reject);
        assert_eq!(m.label, "Red");
        assert_eq!(m.keywords, ["Sea"]);
        let old = m.clone();
        m.keywords.clear();
        m.edited(&old);
        x.label = "Blue".into();
        m.inherit(&x);
        assert!(m.keywords.is_empty());
        assert_eq!(m.label, "Blue");
    }
}

#[test]
fn metadata_refresh_depends_on_sort_and_filter_not_stacks() {
    assert!(!Filter::default().uses_marks());
    assert!(
        !Filter {
            kind: 1,
            ..Default::default()
        }
        .uses_marks()
    );
    assert!(
        Filter {
            rating: 2,
            ..Default::default()
        }
        .uses_marks()
    );
    assert!(
        Filter {
            text: "trip".into(),
            ..Default::default()
        }
        .uses_marks()
    );
    for field in 0..=8 {
        let o: crate::order::Order =
            serde_json::from_value(serde_json::json!({"field":field,"reverse":true})).unwrap();
        assert_eq!(o.uses_marks(), matches!(field, 3 | 4));
    }
}
