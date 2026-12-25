//! Reusable UI configurations. Documents and delivery projects live elsewhere.
use super::*;
use serde::{Deserialize, Serialize};
const KEY: &str = "module-views-v1";
const SLOTS: [Page; 5] = [
    Page::Browse,
    Page::Develop,
    Page::Deliver,
    Page::Workflow,
    Page::Develop,
];
const BROWSE: &[&str] = &[
    "Essentials",
    "Filmstrip",
    "Preview",
    "Metadata",
    "Keywords",
    "Collections",
    "Inspection",
    "Light Table",
    "Compare",
    "Review",
];
impl Page {
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Browse => BROWSE,
            Self::Develop => camera::views::NAMES,
            Self::Deliver => deliver::views::NAMES,
            Self::Workflow => output::views::NAMES,
        }
    }
    pub(super) fn title(self) -> &'static str {
        ["Browse", "Develop", "Deliver", "Workflow"][self as usize]
    }
    fn valid(self, v: &View) -> bool {
        if !v.recall.valid()
            || (!v.recall.empty() && (self != Page::Browse || v.base >= 8))
            || !valid_name(&v.name)
            || v.base >= self.names().len()
            || v.options.len() > 65536
        {
            return false;
        }
        if v.options.is_empty() {
            return true;
        }
        match self {
            Self::Browse => {
                serde_json::from_str::<desk::Layout>(&v.options).is_ok_and(|l| l.valid())
            }
            Self::Develop => camera::views::valid(v.base, &v.options),
            Self::Deliver => deliver::views::valid(v.base, &v.options),
            Self::Workflow => output::views::validate(v.base, &v.options),
        }
    }
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty()
        && s.trim() == s
        && s.chars().count() <= 48
        && !s.chars().any(char::is_control)
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    name: String,
    base: usize,
    options: String,
    #[serde(default, skip_serializing_if = "Recall::empty")]
    recall: Recall,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Recall {
    filter: Option<Box<organize::Filter>>,
    zoom: Option<f32>,
}
impl Recall {
    fn empty(&self) -> bool {
        self.filter.is_none() && self.zoom.is_none()
    }
    fn valid(&self) -> bool {
        self.zoom.is_none_or(|z| (0.0..=32.).contains(&z))
            && self
                .filter
                .as_ref()
                .is_none_or(|f| f.roots.is_empty() && f.gallery.is_none())
    }
    fn configure(
        &mut self,
        ui: &mut egui::Ui,
        filter: &organize::Filter,
        zoom: Option<f32>,
        focus: bool,
    ) {
        ui.separator();
        ui.small("Remember on this computer only");
        let mut remember = self.filter.is_some();
        let label = if remember {
            "Saved filter"
        } else {
            "Remember current filter"
        };
        let hint = "Keep search, ratings, labels and other criteria. The current folders and client picks stay in place.";
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut remember, label)
                .on_hover_text(hint)
                .changed()
            {
                self.filter = remember.then(|| Box::new(filter.view_criteria()));
            }
            if remember && ui.small_button("Use current filter").clicked() {
                self.filter = Some(Box::new(filter.view_criteria()));
            }
        });
        if !focus {
            self.zoom = None;
            return;
        }
        let mut restore = self.zoom.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut restore, "Remember preview zoom").changed() {
                self.zoom = restore.then_some(zoom.unwrap_or(0.).clamp(0., 32.));
            }
            if let Some(z) = self.zoom {
                ui.label(if z == 0. {
                    "Fit".into()
                } else {
                    format!("{:.0}%", z * 100.)
                });
                if ui.small_button("Use current zoom").clicked() {
                    self.zoom = Some(zoom.unwrap_or(0.).clamp(0., 32.));
                }
            }
        });
    }
}
fn portable_view<S: serde::Serializer>(view: &View, serializer: S) -> Result<S::Ok, S::Error> {
    View {
        name: view.name.clone(),
        base: view.base,
        options: view.options.clone(),
        recall: Default::default(),
    }
    .serialize(serializer)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable {
    module: String,
    method: String,
    #[serde(serialize_with = "portable_view")]
    view: View,
}
impl Portable {
    fn unpack(self, page: Page) -> Result<View, String> {
        if !self.view.recall.empty()
            || self.module != page.title()
            || !page.valid(&self.view)
            || self.method != page.names()[self.view.base]
        {
            return Err(format!("Choose a compatible {} view", page.title()));
        }
        // Rebuild portable Browse data from known settings so unknown fields
        // cannot hitch a ride on a subsequent export.
        let mut view = self.view;
        if page == Page::Browse && !view.options.is_empty() {
            view.options = serde_json::from_str::<desk::Layout>(&view.options)
                .and_then(|layout| serde_json::to_string(&layout))
                .map_err(|e| e.to_string())?;
        }
        Ok(view)
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Library {
    custom: Vec<View>,
    default: usize,
    unpinned: Vec<usize>,
    #[serde(default)]
    pinned_extra: Vec<usize>,
    hidden: bool,
}
impl Library {
    fn off_bar(&self, p: Page, i: usize) -> bool {
        self.unpinned.contains(&i)
            || (!self.pinned_extra.contains(&i)
                && i < p.names().len()
                && match p {
                    Page::Browse => !matches!(i, 0 | 1 | 3 | 8 | 9),
                    Page::Develop => !matches!(i,0|2),
                    _ => false,
                })
    }
    fn count(&self, p: Page) -> usize {
        p.names().len() + self.custom.len()
    }
    fn name(&self, p: Page, i: usize) -> &str {
        if let Some(s) = p.names().get(i) {
            s
        } else {
            self.custom
                .get(i - p.names().len())
                .map_or(p.names()[0], |v| v.name.as_str())
        }
    }
    fn view(&self, p: Page, i: usize) -> View {
        if i >= p.names().len()
            && let Some(v) = self.custom.get(i - p.names().len())
        {
            return v.clone();
        }
        View {
            name: self.name(p, i).into(),
            base: i.min(p.names().len() - 1),
            options: String::new(),
            recall: Default::default(),
        }
    }
    fn unique(&self, p: Page, name: &str, except: Option<usize>) -> bool {
        valid_name(name)
            && !(0..self.count(p))
                .any(|i| Some(i) != except && self.name(p, i).eq_ignore_ascii_case(name))
    }
    fn suggest(&self, p: Page, name: &str) -> String {
        let stem: String = name.chars().take(40).collect();
        for i in 1.. {
            let s = format!("{stem} {i}");
            if self.unique(p, &s, None) {
                return s;
            }
        }
        unreachable!()
    }
    fn remove(&mut self, p: Page, i: usize) {
        self.custom.remove(i - p.names().len());
        self.unpinned.retain(|x| *x != i);
        for x in self
            .unpinned
            .iter_mut()
            .chain(std::iter::once(&mut self.default))
        {
            *x = after_delete(*x, i)
        }
    }
}
fn after_delete(i: usize, deleted: usize) -> usize {
    if i == deleted {
        0
    } else if i > deleted {
        i - 1
    } else {
        i
    }
}
#[derive(Default, Serialize, Deserialize)]
struct Shelf {
    books: [Library; 4],
    migrated: bool,
    #[serde(default)]
    delivery_builtins: usize,
}
impl Shelf {
    fn upgrade_delivery_views(&mut self) {
        let p = Page::Deliver;
        // The first shelf format had seven built-ins before user views.
        let prior = if self.delivery_builtins == 0 {
            7
        } else {
            self.delivery_builtins
        };
        let current = p.names().len();
        if prior >= current {
            return;
        }
        let b = &mut self.books[p as usize];
        for i in b.unpinned.iter_mut().chain(std::iter::once(&mut b.default)) {
            if *i >= prior {
                *i = i.saturating_add(current - prior);
            }
        }
        for j in 0..b.custom.len() {
            if p.names()[prior..]
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&b.custom[j].name))
            {
                b.custom[j].name = b.suggest(p, &b.custom[j].name);
            }
        }
        self.delivery_builtins = current;
    }
}
#[derive(Default)]
pub(super) struct Manager {
    shelf: Option<Box<Shelf>>,
    active: [usize; 5],
    applied: [bool; 5],
    edit: Option<Box<Edit>>,
    notice: String,
}
struct Edit {
    slot: usize,
    original: Option<usize>,
    view: View,
    delete: bool,
    focus: bool,
    opening: Option<(String, Recall)>,
}
#[derive(Clone, Copy)]
enum Action {
    Use(usize),
    Edit(usize, bool),
    Delete(usize),
    Default(usize),
    Pin(usize),
    Hide,
    Import,
    Export(usize),
    Reset(usize),
    Update(usize),
}
fn choices(ui: &mut egui::Ui, p: Page, b: &Library, i: usize, action: &mut Option<Action>) {
    let custom = i >= p.names().len();
    ui.strong(b.name(p, i));
    ui.separator();
    let mut item = |label: &str, a| {
        if ui.button(label).clicked() {
            *action = Some(a);
            ui.close_menu()
        }
    };
    item("Save view as…", Action::Edit(i, true));
    if custom {
        item("Edit or rename…", Action::Edit(i, false));
        item("Update from current layout…", Action::Update(i));
    }
    item(
        if b.off_bar(p, i) {
            "Pin to view bar"
        } else {
            "Unpin from view bar"
        },
        Action::Pin(i),
    );
    item(
        if b.default == i {
            "Default view ✓"
        } else {
            "Set as default"
        },
        Action::Default(i),
    );
    item("Use original layout", Action::Reset(i));
    item("Export view…", Action::Export(i));
    if custom {
        item("Delete view…", Action::Delete(i));
    }
}
impl Browser {
    pub(crate) fn cycle_view(&mut self, back: bool) {
        self.ensure_views();
        let m = &mut self.studio.views;
        let n = m.shelf.as_ref().unwrap().books[0].count(Page::Browse);
        let next = (m.active[0] + if back { n - 1 } else { 1 }) % n;
        self.view_action(Page::Browse, 0, Action::Use(next));
        self.nav.ctx.request_repaint();
    }
    pub(crate) fn highlight_browse(&mut self, i: usize) {
        self.studio.views.active[0] = i;
        self.studio.views.applied[0] = true;
    }
    pub(crate) fn show_import_review(&mut self) {
        self.ensure_views();
        self.studio.page = Page::Workflow;
        // imported_workflow already applied the batch layout. A previously
        // selected History or recipe view must not hide or replace the review.
        let slot = Page::Workflow as usize;
        self.studio.views.active[slot] = output::views::BATCH;
        self.studio.views.applied[slot] = true;
    }
    pub(super) fn ensure_views(&mut self) {
        if self.studio.views.shelf.is_some() {
            return;
        }
        let mut s = desk::db()
            .and_then(|db| desk::get::<Shelf>(&db, KEY))
            .unwrap_or_default();
        s.upgrade_delivery_views();
        if !s.migrated {
            let b = &mut s.books[0];
            for (name, l) in &self.desk.layouts {
                let mut name: String = name
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(48)
                    .collect();
                if !b.unique(Page::Browse, &name, None) {
                    name = b.suggest(Page::Browse, "Layout")
                }
                b.custom.push(View {
                    name,
                    base: 0,
                    options: serde_json::to_string(l).unwrap_or_default(),
                    recall: Default::default(),
                });
            }
            s.migrated = true;
        }
        for (i, p) in SLOTS.into_iter().enumerate() {
            let b = &s.books[p as usize];
            self.studio.views.active[i] = if b.default < b.count(p) { b.default } else { 0 };
        }
        self.studio.views.shelf = Some(Box::new(s));
    }
    pub(super) fn view_menu(&mut self, ui: &mut egui::Ui, p: Page) {
        self.ensure_views();
        let m = &mut self.studio.views;
        let b = &mut m.shelf.as_mut().unwrap().books[p as usize];
        let mut visible = !b.hidden;
        if ui.checkbox(&mut visible, "Show view bar").changed() {
            b.hidden = !visible;
            m.persist()
        }
    }
    pub(super) fn view_bar(&mut self, ctx: &egui::Context, p: Page, child: bool) {
        self.ensure_views();
        let slot = if child { 4 } else { p as usize };
        let m = &mut self.studio.views;
        let b = &m.shelf.as_ref().unwrap().books[p as usize];
        let i = m.active[slot];
        let mut action = None;
        if !b.hidden {
            egui::TopBottomPanel::top(egui::Id::new(("module-views", slot)))
                .frame(
                    egui::Frame::NONE
                        .fill(raised())
                        .inner_margin(egui::Margin::symmetric(10, 3)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        ui.menu_button("Views…", |ui| {
                            ui.menu_button("Manage current view", |ui| {
                                choices(ui, p, b, i, &mut action);
                            });
                            if ui.button("Save view as…").clicked() {
                                action = Some(Action::Edit(i, true));
                                ui.close_menu();
                            }
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height((ctx.screen_rect().height() - 246.).clamp(96., 365.))
                                .show(ui, |ui| {
                                    for j in 0..b.count(p) {
                                        if ui.selectable_label(i == j, b.name(p, j)).clicked() {
                                            action = Some(Action::Use(j));
                                            ui.close_menu();
                                        }
                                    }
                                });
                            ui.separator();
                            if ui.button("Import view…").clicked() {
                                action = Some(Action::Import);
                                ui.close_menu();
                            }
                            if ui.button("Hide view bar").clicked() {
                                action = Some(Action::Hide);
                                ui.close_menu();
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::horizontal()
                            .id_salt(("pinned", slot))
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for j in 0..b.count(p) {
                                        if j != i && b.off_bar(p, j) {
                                            continue;
                                        }
                                        let r = ui.selectable_label(i == j, b.name(p, j));
                                        if j == i && !m.applied[slot] {
                                            r.scroll_to_me(None);
                                        }
                                        if r.clicked() {
                                            action = Some(Action::Use(j));
                                        }
                                        r.context_menu(|ui| choices(ui, p, b, j, &mut action));
                                    }
                                });
                            });
                    });
                });
        }
        if let Some(a) = action {
            self.view_action(p, slot, a)
        }
        self.edit_view(ctx, p, slot);
        let m = &mut self.studio.views;
        if !m.notice.is_empty() {
            egui::TopBottomPanel::top(egui::Id::new(("view-notice", slot))).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&m.notice);
                    if ui.small_button("Dismiss").clicked() {
                        m.notice.clear()
                    }
                });
            });
        }
        self.apply_pending_view(ctx, p, slot);
    }

    fn apply_pending_view(&mut self, ctx: &egui::Context, p: Page, slot: usize) {
        let m = &mut self.studio.views;
        if m.applied[slot] {
            return;
        }
        let active = m.active[slot];
        let v = m.shelf.as_ref().unwrap().books[p as usize].view(p, active);
        m.applied[slot] = true;
        if !p.valid(&v) {
            m.notice = "This view is incompatible. Choose another view.".into();
            return;
        }
        match p {
            Page::Browse => {
                self.studio.pending_zoom = None;
                if v.base == 8 || v.base == 9 {
                    let settings = desk::Layout::for_view(v.base, &v.options)
                        .review_options
                        .unwrap_or_default();
                    if v.base == 8 {
                        self.named_compare(ctx, settings);
                    } else {
                        self.named_review(ctx, settings);
                    }
                } else if let Ok(layout) = serde_json::from_str::<desk::Layout>(&v.options) {
                    if let Some(f) = v.recall.filter.as_deref() {
                        self.org.filter.recall_criteria(f);
                    }
                    self.load_layout(layout);
                    if self.nav.focus {
                        self.studio.pending_zoom = v.recall.zoom;
                    }
                } else if v.base != 0 || self.studio.explicit_browse {
                    self.standard_workspace(desk::Workspace::ORDER[v.base])
                }
                self.studio.explicit_browse = false;
            }
            Page::Develop => camera::views::apply(ctx, v.base, &v.options, &v.name),
            Page::Deliver => deliver::views::apply(&mut self.delivery, v.base, &v.options),
            Page::Workflow => {
                output::views::apply(&mut self.desk.export_dialog, v.base, &v.options)
            }
        }
        ctx.request_repaint();
    }
    // Exercised only by --smoke with an isolated, pre-seeded profile.
    pub(crate) fn view_recall_smoke(&mut self, ctx: &egui::Context) -> bool {
        assert!(std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some());
        if self.review_frames == 0 {
            self.ensure_views();
            assert!(self.paths.len() >= 5);
            let first = self
                .paths
                .iter()
                .position(|p| !name(p).starts_with("proof-target"))
                .unwrap();
            self.select(first);
            self.develop = false;
            let index = self.studio.views.active[0];
            assert_eq!(index, BROWSE.len());
            self.view_action(Page::Browse, 0, Action::Use(index));
            self.apply_pending_view(ctx, Page::Browse, 0);
            self.review_frames = 1;
            return false;
        }
        assert_eq!(self.paths.len(), 1);
        assert!(name(&self.paths[0]).starts_with("proof-target"));
        assert!(self.nav.focus && self.desk.film);
        assert_eq!(self.review.zoom, Some(2.));
        assert!(self.studio.pending_zoom.is_none());
        assert!(self.inspect.error.is_none());
        if self.inspect.img.is_none() {
            return false;
        }
        println!("VIEW_RECALL_OK filtered=1 zoom=200 native=true");
        true
    }

    fn view_action(&mut self, p: Page, slot: usize, a: Action) {
        let m = &mut self.studio.views;
        let b = &mut m.shelf.as_mut().unwrap().books[p as usize];
        match a {
            Action::Use(i) => {
                m.active[slot] = i;
                m.applied[slot] = false;
                self.studio.explicit_browse = p == Page::Browse;
                return;
            }
            Action::Edit(i, _) | Action::Delete(i) | Action::Update(i) => {
                let mut view = b.view(p, i);
                let copy = matches!(a, Action::Edit(_, true));
                if copy {
                    view.name = b.suggest(p, &view.name)
                }
                let capture = i == m.active[slot] && (copy || matches!(a, Action::Update(_)));
                if matches!(a, Action::Update(_)) && !capture {
                    m.notice = "Switch to this view before updating it.".into();
                    return;
                }
                let specialized = p == Page::Browse && view.base >= 8;
                if capture
                    && p == Page::Browse
                    && view.base == 8
                    && let Some(settings) = self.desk.compare.view_options()
                {
                    let mut layout = desk::Layout::for_view(view.base, &view.options);
                    layout.review_options = Some(settings);
                    view.options = serde_json::to_string(&layout).unwrap_or_default();
                }
                m.edit = Some(Box::new(Edit {
                    slot,
                    original: (!copy).then_some(i),
                    view,
                    delete: matches!(a, Action::Delete(_)),
                    focus: true,
                    opening: None,
                }));
                if capture && !specialized {
                    let options = match p {
                        Page::Browse => serde_json::to_string(&self.layout()).unwrap_or_default(),
                        Page::Develop => self
                            .editor
                            .as_ref()
                            .map(camera::views::capture)
                            .unwrap_or_default(),
                        Page::Deliver => deliver::views::capture(&self.delivery),
                        Page::Workflow => output::views::capture(&self.desk.export_dialog),
                    };
                    self.studio.views.edit.as_mut().unwrap().view.options = options;
                }
                return;
            }
            Action::Default(i) => b.default = i,
            Action::Pin(i) => {
                let pin = b.off_bar(p, i);
                b.unpinned.retain(|x| *x != i);
                b.pinned_extra.retain(|x| *x != i);
                if pin && i < p.names().len() {
                    b.pinned_extra.push(i)
                } else if !pin {
                    b.unpinned.push(i)
                }
            }
            Action::Hide => b.hidden = true,
            Action::Reset(i) => {
                m.active[slot] = b.view(p, i).base;
                m.applied[slot] = false;
                self.studio.explicit_browse = p == Page::Browse;
                return;
            }
            Action::Import => {
                let Some(file) = rfd::FileDialog::new()
                    .add_filter("FastBridge view", &["json"])
                    .pick_file()
                else {
                    return;
                };
                let result = (|| -> Result<View, String> {
                    if std::fs::metadata(&file).map_err(|e| e.to_string())?.len() > 262144 {
                        return Err("View file is too large".into());
                    }
                    let v = serde_json::from_slice::<Portable>(
                        &std::fs::read(file).map_err(|e| e.to_string())?,
                    )
                    .map_err(|_| "Invalid FastBridge view")?;
                    v.unpack(p)
                })();
                match result {
                    Ok(mut view) => {
                        if !b.unique(p, &view.name, None) {
                            view.name = b.suggest(p, &view.name)
                        }
                        m.edit = Some(Box::new(Edit {
                            slot,
                            view,
                            original: None,
                            delete: false,
                            focus: true,
                            opening: None,
                        }));
                    }
                    Err(e) => m.notice = e,
                }
                return;
            }
            Action::Export(i) => {
                let view = b.view(p, i);
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("FastBridge view", &["json"])
                    .set_file_name("FastBridge-view.json")
                    .save_file()
                {
                    let export = Portable {
                        module: p.title().into(),
                        method: p.names()[view.base].into(),
                        view,
                    };
                    let result = serde_json::to_vec_pretty(&export)
                        .map_err(|e| e.to_string())
                        .and_then(|data| std::fs::write(file, data).map_err(|e| e.to_string()));
                    m.notice = result.err().unwrap_or_else(|| "View exported".into());
                }
                return;
            }
        }
        m.persist();
    }
    fn edit_view(&mut self, ctx: &egui::Context, p: Page, slot: usize) {
        let m = &mut self.studio.views;
        if m.edit.as_ref().is_none_or(|e| e.slot != slot) {
            return;
        }
        let mut edit = m.edit.take().unwrap();
        let b = &mut m.shelf.as_mut().unwrap().books[p as usize];
        let (save, cancel) = edit.dialog(ctx, p, b, &self.org.filter, self.review.zoom);
        if save {
            edit.view.name = edit.view.name.trim().into();
            if edit.delete {
                let i = edit.original.unwrap();
                b.remove(p, i);
                for pos in [slot, if slot == 4 { 1 } else { 4 }] {
                    if pos != slot && p != Page::Develop {
                        continue;
                    }
                    if m.active[pos] == i {
                        m.applied[pos] = false
                    }
                    m.active[pos] = after_delete(m.active[pos], i);
                }
            } else {
                if !p.valid(&edit.view) {
                    m.notice = "Check the settings for this view.".into();
                    m.edit = Some(edit);
                    return;
                }
                let index = edit.original.unwrap_or_else(|| b.count(p));
                if edit.original.is_some() {
                    b.custom[index - p.names().len()] = edit.view;
                } else {
                    b.custom.push(edit.view);
                }
                m.active[slot] = index;
                m.applied[slot] = false;
            }
            m.persist();
            ctx.request_repaint();
        } else if !cancel {
            m.edit = Some(edit)
        }
    }
}
impl Manager {
    pub(super) fn layout_names(&self) -> [String; 5] {
        std::array::from_fn(|i| {
            let p = SLOTS[i];
            self.shelf
                .as_ref()
                .map(|s| s.books[p as usize].name(p, self.active[i]).to_owned())
                .unwrap_or_default()
        })
    }
    pub(super) fn restore_names(&mut self, names: &[String; 5]) {
        let Some(s) = self.shelf.as_ref() else { return };
        for (i, p) in SLOTS.into_iter().enumerate() {
            let b = &s.books[p as usize];
            if let Some(active) = (0..b.count(p)).find(|&j| b.name(p, j) == names[i]) {
                self.active[i] = active;
                self.applied[i] = false;
            }
        }
    }
    fn persist(&mut self) {
        if let Err(e) = desk::db().and_then(|db| desk::put(&db, KEY, &self.shelf)) {
            self.notice = format!("View settings could not be saved: {e}")
        }
    }
}
impl Session {
    pub(super) fn site_view(&mut self, proof: bool) {
        self.page = Page::Deliver;
        self.views.active[Page::Deliver as usize] = if proof { 3 } else { 2 };
        self.views.entering(Page::Deliver);
    }
    pub(crate) fn project_flow(&mut self) {
        self.page = Page::Workflow;
        self.views.active[Page::Workflow as usize] = output::views::FLOW;
        self.views.entering(Page::Workflow);
    }
}
impl Manager {
    pub(super) fn entering(&mut self, p: Page) {
        self.applied[p as usize] = false
    }
    pub(super) fn detach(&mut self) {
        self.active[4] = self.active[1];
        self.applied[4] = false
    }
    pub(super) fn dock(&mut self) {
        self.active[1] = self.active[4];
        self.applied[1] = false
    }
    pub(super) fn editing(&self, child: bool) -> bool {
        self.edit.as_ref().is_some_and(|e| (e.slot == 4) == child)
    }
}
#[test]
fn view_names_and_deletion_keep_defaults() {
    let mut b = Library::default();
    let p = Page::Browse;
    for name in ["My Studio", "Travel"] {
        b.custom.push(View {
            name: name.into(),
            base: 0,
            options: String::new(),
            recall: Default::default(),
        })
    }
    assert!(!b.unique(p, "travel", None));
    assert!(!b.unique(p, "Essentials", None));
    assert!(b.unique(p, "Travel", Some(b.count(p) - 1)));
    b.default = b.count(p) - 1;
    b.unpinned.push(b.default);
    b.remove(p, p.names().len());
    assert_eq!(b.name(p, b.default), "Travel");
    assert_eq!(b.unpinned, vec![b.default]);
    b.remove(p, p.names().len());
    assert_eq!(b.default, 0);
    assert!(b.unpinned.is_empty());
}
#[test]
fn browse_import_checks_geometry_columns_and_private_fields() {
    let import = |options: &str| {
        Portable {
            module: "Browse".into(),
            method: "Essentials".into(),
            view: View {
                name: "Travel".into(),
                base: 0,
                options: options.into(),
                recall: Default::default(),
            },
        }
        .unpack(Page::Browse)
    };
    for data in [
        r#"{"edge":-5}"#,
        r#"{"captions":{"columns":[10]}}"#,
        r#"{"captions":{"columns":[0,0]}}"#,
        r#"{"captions":{"order":{"field":13,"reverse":false}}}"#,
        r#"{"dock":{"widths":[1e100,250]}}"#,
        r#"{"dock":{"splits":[0,0.5]}}"#,
        r#"{"dock":{"groups":[["Preview"],[],["Preview"],[]]}}"#,
        r#"{"dock":{"floating":[["Preview",[0,0,-1,300]]]}}"#,
    ] {
        assert!(import(data).is_err(), "{data}");
    }
    for field in 9..=12 {
        let options = serde_json::json!({"captions":{"order":{"field":field,"reverse":true}}});
        let view = import(&options.to_string()).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&view.options).unwrap();
        assert_eq!(saved["captions"]["order"], options["captions"]["order"]);
    }
    let view =
        import(r#"{"dock":{"floating":[["Preview",[-1920,0,500,450]]]},"private":"secret"}"#)
            .unwrap();
    assert!(!view.options.contains("secret"));
    assert!(view.options.contains("-1920"));
    assert!(import(&view.options).is_ok());
}

#[test]
fn incompatible_views_do_not_apply() {
    let p = Page::Browse;
    for (module, method, base) in [
        ("Deliver", "Essentials", 0),
        ("Browse", "Missing", 0),
        ("Browse", "Essentials", usize::MAX),
    ] {
        let file = Portable {
            module: module.into(),
            method: method.into(),
            view: View {
                name: "test".into(),
                base,
                options: String::new(),
                recall: Default::default(),
            },
        };
        assert!(file.unpack(p).is_err());
    }
}

#[test]
fn window_layout_resolves_names_and_retains_independent_editors() {
    let mut m = Manager {
        shelf: Some(Box::default()),
        ..Default::default()
    };
    m.active = [1, 3, 2, 1, 6];
    let mut names = m.layout_names();
    assert_eq!(
        names,
        [
            "Filmstrip",
            "Colour",
            "Web Gallery",
            "Recipe Builder",
            "Masking"
        ]
    );
    names[0] = "Missing saved view".into();
    m.active = [0; 5];
    m.applied = [true; 5];
    m.restore_names(&names);
    assert_eq!(m.active, [0, 3, 2, 1, 6]);
    assert!(m.applied[0] && !m.applied[1]);
}
#[test]
fn named_views_survive_restart_for_all_modules() {
    let mut s = Shelf::default();
    for p in &SLOTS[..4] {
        let b = &mut s.books[*p as usize];
        b.custom.push(View {
            name: "My layout".into(),
            base: 1,
            options: String::new(),
            recall: Default::default(),
        });
        b.default = b.count(*p) - 1;
        b.unpinned.push(0);
    }
    let saved = serde_json::to_string(&s).unwrap();
    let s: Shelf = serde_json::from_str(&saved).unwrap();
    for p in &SLOTS[..4] {
        let b = &s.books[*p as usize];
        assert_eq!(b.name(*p, b.default), "My layout");
        assert!(p.valid(&b.view(*p, b.default)));
        assert_eq!(b.unpinned, [0]);
    }
}

#[test]
fn older_delivery_views_keep_their_default_and_pin_choices() {
    let mut shelf = Shelf::default();
    let b = &mut shelf.books[2];
    b.custom.push(View {
        name: "Book".into(),
        base: 1,
        options: String::new(),
        recall: Default::default(),
    });
    b.custom.push(View {
        name: "Book 1".into(),
        base: 4,
        options: String::new(),
        recall: Default::default(),
    });
    b.default = 7;
    b.unpinned = vec![6, 8];
    shelf.upgrade_delivery_views();
    shelf.upgrade_delivery_views();
    let b = &shelf.books[2];
    let n = Page::Deliver.names().len();
    assert_eq!(b.default, n);
    assert_eq!(b.unpinned, [6, n + 1]);
    assert_eq!(b.name(Page::Deliver, n), "Book 2");
    assert_eq!(b.view(Page::Deliver, n).base, 1);
}

impl Edit {
    fn dialog(
        &mut self,
        ctx: &egui::Context,
        p: Page,
        b: &Library,
        filter: &organize::Filter,
        zoom: Option<f32>,
    ) -> (bool, bool) {
        let edit = self;
        let slot = edit.slot;
        let mut save = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new(("custom-view", slot))).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 60.).clamp(240., 430.));
            if edit.delete {
                ui.heading(format!("Delete “{}”?", edit.view.name));
                ui.label("Photographs and edits will be kept.");
            } else {
                ui.heading(format!("{} view", p.title()));
                ui.label(format!("Based on {}", p.names()[edit.view.base]));
                let mut name = egui::TextEdit::singleline(&mut edit.view.name)
                    .char_limit(48)
                    .desired_width(f32::INFINITY)
                    .show(ui);
                if std::mem::take(&mut edit.focus) {
                    name.response.request_focus();
                    let end = egui::text::CCursor::new(edit.view.name.chars().count());
                    name.state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            end,
                        )));
                    name.state.store(ctx, name.response.id);
                }
                let opening = edit
                    .opening
                    .get_or_insert_with(|| (edit.view.options.clone(), edit.view.recall.clone()));
                let mut before = false;
                ui.horizontal_wrapped(|ui| {
                    ui.small("Layout preview");
                    before = ui.button("Hold for original").is_pointer_button_down_on();
                    if ui
                        .button("Restore")
                        .on_hover_text("Reset layout settings and keep the typed name")
                        .clicked()
                    {
                        edit.view.options.clone_from(&opening.0);
                        edit.view.recall.clone_from(&opening.1);
                    }
                });
                let height = (ctx.screen_rect().height() * 0.16).clamp(86., 135.);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), height),
                    egui::Sense::hover(),
                );
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("options", slot))
                    .max_height((ctx.screen_rect().height() - 246. - height).max(56.))
                    .show(ui, |ui| {
                        let v = &mut edit.view;
                        match p {
                            Page::Browse => {
                                let focus = Browser::view_options(ui, v.base, &mut v.options);
                                if v.base < 8 {
                                    v.recall.configure(ui, filter, zoom, focus);
                                }
                            }
                            Page::Develop => camera::views::configure(ui, v.base, &mut v.options),
                            Page::Deliver => deliver::views::configure(ui, v.base, &mut v.options),
                            Page::Workflow => output::views::configure(ui, v.base, &mut v.options),
                        }
                    });
                let options = if before {
                    opening.0.as_str()
                } else {
                    edit.view.options.as_str()
                };
                let base = edit.view.base;
                ui.painter()
                    .rect_filled(rect, 4., ui.visuals().extreme_bg_color);
                match p {
                    Page::Browse => desk::Layout::for_view(base, options).sketch(ui, base, rect),
                    Page::Develop => camera::views::sketch(ui, base, options, rect),
                    Page::Deliver => deliver::views::sketch(ui, base, options, rect),
                    Page::Workflow => output::views::sketch(ui, base, options, rect),
                }
            }
            let ok = edit.delete || b.unique(p, edit.view.name.trim(), edit.original);
            if !ok {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "Choose a unique name up to 48 characters.",
                );
            }
            ui.separator();
            ui.horizontal(|ui| {
                save = ui
                    .add_enabled(
                        ok,
                        egui::Button::new(if edit.delete {
                            "Delete view"
                        } else {
                            "Save and use"
                        }),
                    )
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        // The modal has processed its input. Do not pass shortcuts (including
        // Escape, D, and Delete) through to the document behind it.
        ctx.input_mut(|input| {
            input.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                )
            })
        });

        (save, cancel || response.should_close())
    }
}

#[test]
fn pin_secondary_view_without_losing_simple_defaults() {
    let mut b = Library::default();
    assert!(!b.off_bar(Page::Browse, 0));
    assert!(b.off_bar(Page::Browse, 2));
    b.pinned_extra.push(2);
    let stored = serde_json::to_string(&b).unwrap();
    let restored: Library = serde_json::from_str(&stored).unwrap();
    assert!(!restored.off_bar(Page::Browse, 2));
    assert!(restored.off_bar(Page::Browse, 4));
}

#[test]
fn view_dialog_fits_compact_screens_and_keeps_actions_in_reach() {
    for (slot, p) in SLOTS.into_iter().enumerate() {
        let book = Library::default();
        for base in 0..p.names().len() {
            let ctx = egui::Context::default();
            let mut view = book.view(p, base);
            view.name = "Test layout".into();
            let mut edit = Edit {
                slot,
                view,
                original: None,
                delete: false,
                focus: true,
                opening: None,
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.));
            let mut run = |events| {
                let mut actions = (false, false);
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        actions = edit.dialog(ctx, p, &book, &Default::default(), None);
                    },
                );
                (out, actions)
            };
            run(vec![]);
            run(vec![]);
            let (out, actions) = run(vec![]);
            assert_eq!(actions, (false, false));
            let center = |label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                screen.contains_rect(r) && s.clip_rect.contains_rect(r),
                                "{} {base} {label} {r:?}",
                                p.title()
                            );
                            Some(r.center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{} {base} missing {label}", p.title()))
            };
            center("Restore");
            center("Save and use");
            let pos = center("Cancel");
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            run(vec![egui::Event::PointerMoved(pos), button(true)]);
            assert_eq!(
                run(vec![button(false)]).1,
                (false, true),
                "{} {base}",
                p.title()
            );
            assert!(p.valid(&edit.view));
            assert!(book.custom.is_empty());
        }
    }
}

#[test]
fn review_options_are_portable_bounded_and_do_not_change_browse_presets() {
    let opts = desk::ReviewOptions {
        linked: true,
        follow_loupe: true,
        survey: true,
        zoom: 2,
        ..Default::default()
    };
    let mut layout = desk::Layout::for_view(9, "");
    layout.review_options = Some(opts);
    let mut view = Library::default().view(Page::Browse, 9);
    view.name = "Survey at 400%".into();
    view.options = serde_json::to_string(&layout).unwrap();
    let restored = Portable {
        module: "Browse".into(),
        method: "Review".into(),
        view,
    }
    .unpack(Page::Browse)
    .unwrap();
    assert_eq!(
        desk::Layout::for_view(9, &restored.options).review_options,
        Some(opts)
    );
    layout.review_options.as_mut().unwrap().zoom = 3;
    assert!(!layout.valid());
    for (i, preset) in [
        "Essentials",
        "Filmstrip",
        "Preview",
        "Metadata",
        "Keywords",
        "Collections",
        "Inspection",
        "LightTable",
    ]
    .iter()
    .enumerate()
    {
        let value = serde_json::to_value(desk::Layout::for_view(i, "")).unwrap();
        assert_eq!(value["preset"], *preset);
        assert!(value.get("review_options").is_none());
    }
}

#[test]
fn recalled_filters_stay_local_and_preserve_the_destination_source() {
    let mut source = organize::Filter::default();
    source.text = "private client".into();
    source.keyword = "family".into();
    source.roots.push("private folder".into());
    source.gallery = Some(Default::default());
    let mut view = Library::default().view(Page::Browse, 1);
    view.name = "Proofs".into();
    view.options = serde_json::to_string(&desk::Layout::for_view(1, "")).unwrap();
    view.recall.filter = Some(Box::new(source.view_criteria()));
    view.recall.zoom = Some(2.);
    assert!(Page::Browse.valid(&view));
    let local = serde_json::to_string(&view).unwrap();
    assert!(local.contains("private client") && !local.contains("private folder"));
    let saved: View = serde_json::from_str(&local).unwrap();
    assert_eq!(saved.recall.zoom, Some(2.));
    let mut target = organize::Filter::default();
    target.roots.push("current source".into());
    target.gallery = Some(Default::default());
    target.recall_criteria(saved.recall.filter.as_deref().unwrap());
    assert_eq!(target.text, source.text);
    assert_eq!(target.keyword, source.keyword);
    assert_eq!(target.roots, [std::path::PathBuf::from("current source")]);
    assert!(target.gallery.is_some());
    let file = Portable {
        module: "Browse".into(),
        method: "Filmstrip".into(),
        view,
    };
    let json = serde_json::to_string(&file).unwrap();
    assert!(!json.contains("private") && !json.contains("family") && !json.contains("recall"));
    let clean = serde_json::from_str::<Portable>(&json)
        .unwrap()
        .unpack(Page::Browse)
        .unwrap();
    assert!(clean.recall.empty());
    assert!(file.unpack(Page::Browse).is_err());
    let mut invalid = saved;
    invalid.recall.zoom = Some(99.);
    assert!(!Page::Browse.valid(&invalid));
}

#[test]
fn view_restore_resets_options_without_replacing_name_or_saving() {
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};
    let ctx = egui::Context::default();
    let book = Library::default();
    let mut view = book.view(Page::Browse, 0);
    view.name = "My custom grid".into();
    let mut edit = Edit {
        slot: 0,
        original: None,
        view,
        delete: false,
        focus: true,
        opening: None,
    };
    let mut step = |events| {
        let mut actions = (false, false);
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 600.))),
                events,
                ..Default::default()
            },
            |ctx| actions = edit.dialog(ctx, Page::Browse, &book, &Default::default(), Some(2.)),
        );
        (
            output,
            actions,
            serde_json::to_value(desk::Layout::for_view(0, &edit.view.options)).unwrap()["focus"]
                .as_bool()
                .unwrap(),
        )
    };
    step(vec![]);
    step(vec![]);
    let mut press = |text: &str| {
        let out = step(vec![]).0;
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {text}"));
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let down = step(vec![Event::PointerMoved(pos), button(true)]);
        let up = step(vec![button(false)]);
        (down.2, up.2, up.1)
    };
    assert_eq!(press("Large preview"), (false, true, (false, false)));
    assert_eq!(press("Hold for original"), (true, true, (false, false)));
    assert_eq!(press("Restore"), (true, false, (false, false)));
    assert_eq!(press("Save and use"), (false, false, (true, false)));
    assert_eq!(edit.view.name, "My custom grid");
}
