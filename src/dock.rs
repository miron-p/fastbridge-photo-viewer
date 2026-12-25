//! Browser panel groups. All dimensions use logical points, independently of egui's
//! per-window resize memory, so loading a workspace restores its split positions.
use super::*;
use egui::{Rect, Sense, Ui, UiBuilder, pos2, vec2};
use serde::{Deserialize, Serialize};

const SLOTS: [&str; 4] = ["Upper left", "Lower left", "Upper right", "Lower right"];
const DIV: f32 = 6.;

fn dock_limit(width: f32, side: usize, focus: bool) -> f32 {
    let standard = (width * if focus { 0.52 } else { 0.38 }).clamp(170., 610.);
    if focus {
        return standard;
    }
    // Reserve room for two content columns without altering saved desktop widths.
    let t = ((width - 760.) / 360.).clamp(0., 1.);
    let compact = if side == 0 { 194. } else { 208. };
    standard.min(compact + (standard - compact) * t)
}

// Keep both photo grids usable without changing the saved dock widths.
// On a laptop retain folder navigation first. The inspector returns on resize
// or as soon as the second grid is detached or closed.
fn paired_dock_limit(width: f32, side: usize, focus: bool) -> Option<f32> {
    let spare = width - 640.;
    if spare >= 440. && !focus {
        Some(spare / 2.)
    } else if spare >= 200. && side == usize::from(focus) {
        Some(spare)
    } else {
        None
    }
}

#[test]
fn two_grids_reserve_space_before_inspector_and_folders() {
    for width in [760., 960., 1080., 1280., 1920.] {
        for focus in [false, true] {
            let sides: f32 = (0..2)
                .filter_map(|s| paired_dock_limit(width, s, focus))
                .sum();
            assert!(width - sides >= 640.);
        }
    }
    assert_eq!(paired_dock_limit(960., 0, false), Some(320.));
    assert_eq!(paired_dock_limit(960., 1, false), None);
    assert_eq!(paired_dock_limit(960., 1, true), Some(320.));
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum Panel {
    Favorites,
    Folders,
    Filter,
    Preview,
    Metadata,
    Keywords,
    Histogram,
    Collections,
    Loupe,
}

impl Panel {
    const ALL: [Self; 9] = [
        Self::Favorites,
        Self::Folders,
        Self::Filter,
        Self::Preview,
        Self::Metadata,
        Self::Keywords,
        Self::Histogram,
        Self::Collections,
        Self::Loupe,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Favorites => "Favorites",
            Self::Folders => "Folders",
            Self::Filter => "Filter",
            Self::Preview => "Preview",
            Self::Metadata => "Metadata",
            Self::Keywords => "Keywords",
            Self::Histogram => "Histogram",
            Self::Collections => "Collections",
            Self::Loupe => "Loupe",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    floating: Vec<(Panel, Option<[f32; 4]>)>,
    groups: [Vec<Panel>; 4],
    selected: [Panel; 4],
    hidden: Vec<Panel>,
    widths: [f32; 2],
    splits: [f32; 2],
}
impl Default for Dock {
    fn default() -> Self {
        use Panel::*;
        Self {
            floating: vec![],
            groups: [
                vec![Favorites, Folders],
                vec![Filter, Collections],
                vec![Preview, Loupe],
                vec![Metadata, Keywords, Histogram],
            ],
            selected: [Folders, Filter, Preview, Metadata],
            hidden: vec![],
            widths: [232., 315.],
            splits: [0.54, 0.54],
        }
    }
}

impl Dock {
    pub(crate) fn valid_layout(&self) -> bool {
        // Keep negative monitor origins valid. Reject impossible viewport requests
        // before they can reach the platform window manager.
        const LIMIT: f32 = 65536.;
        let unique = |items: &[Panel]| {
            items.len() <= Panel::ALL.len()
                && items
                    .iter()
                    .enumerate()
                    .all(|(i, p)| !items[..i].contains(p))
        };
        self.widths.iter().all(|w| (170.0..=LIMIT).contains(w))
            && self.splits.iter().all(|s| (0.15..=0.85).contains(s))
            && self.groups.iter().map(Vec::len).sum::<usize>() <= Panel::ALL.len()
            && unique(&self.groups.concat())
            && unique(&self.hidden)
            && self.floating.len() <= Panel::ALL.len()
            && self.floating.iter().enumerate().all(|(i, (p, rect))| {
                !self.floating[..i].iter().any(|(q, _)| p == q)
                    && rect.is_none_or(|[x, y, w, h]| {
                        x.abs() <= LIMIT
                            && y.abs() <= LIMIT
                            && (1.0..=LIMIT).contains(&w)
                            && (1.0..=LIMIT).contains(&h)
                    })
            })
    }
    fn visible_in(&self, i: usize, focus: bool) -> bool {
        self.active(i).is_some_and(|active| {
            !(focus
                && active == Panel::Preview
                && self.groups[i]
                    .iter()
                    .all(|p| matches!(p, Panel::Preview | Panel::Loupe) || self.hidden.contains(p)))
        })
    }
    pub(crate) fn sketch_sides(
        &self,
        focus: bool,
        width: f32,
    ) -> [(f32, f32, [Option<&'static str>; 2]); 2] {
        std::array::from_fn(|side| {
            let max = dock_limit(width, side, focus);
            let names = std::array::from_fn(|row| {
                let slot = side * 2 + row;
                if side == 0 && focus || !self.visible_in(slot, focus) {
                    None
                } else {
                    self.active(slot).map(Panel::name)
                }
            });
            (self.widths[side].clamp(170., max), self.splits[side], names)
        })
    }
    fn active(&self, slot: usize) -> Option<Panel> {
        let panes = &self.groups[slot];
        let current = self.selected[slot];
        if panes.contains(&current) && !self.hidden.contains(&current) {
            Some(current)
        } else {
            panes.iter().copied().find(|p| !self.hidden.contains(p))
        }
    }
    // Older saved workspaces contain seven panels. Preserve all prior
    // positions, selection and visibility, adding new tabs at their defaults.
    fn upgrade(&mut self) {
        for (slot, p) in [(1, Panel::Collections), (2, Panel::Loupe)] {
            if !self.groups.iter().any(|g| g.contains(&p)) {
                self.groups[slot].push(p);
                if self.active(slot) == Some(p) {
                    self.hide(p);
                }
            }
        }
    }
    pub(crate) fn show(&mut self, p: Panel) {
        let slot = self
            .groups
            .iter()
            .position(|v| v.contains(&p))
            .unwrap_or_else(|| {
                self.groups[0].push(p);
                0
            });
        self.hidden.retain(|v| *v != p);
        self.selected[slot] = p;
    }
    pub(crate) fn hide(&mut self, p: Panel) {
        if !self.hidden.contains(&p) {
            self.hidden.push(p);
        }
    }
    pub(crate) fn place(&mut self, p: Panel, to: usize, before: Option<Panel>) {
        if before == Some(p) {
            return;
        }
        for v in &mut self.groups {
            v.retain(|v| *v != p);
        }
        let dst = &mut self.groups[to];
        let i = dst
            .iter()
            .position(|v| Some(*v) == before)
            .unwrap_or(dst.len());
        dst.insert(i, p);
        self.show(p);
    }
    fn panel_commands(&mut self, ui: &mut Ui, p: Panel) {
        ui.strong(p.name());
        ui.separator();
        for (i, s) in SLOTS.iter().enumerate() {
            if ui
                .selectable_label(self.groups[i].contains(&p), *s)
                .clicked()
            {
                self.place(p, i, None);
                ui.close_menu();
            }
        }
        ui.separator();
        if ui.button("Close panel").clicked() {
            self.hide(p);
            ui.close_menu();
        }
    }
    fn header(&mut self, ui: &mut Ui, slot: usize, tree: &mut tree::Tree) {
        let group = self.groups[slot].clone();
        let active = self.active(slot);
        ui.spacing_mut().item_spacing = vec2(5., 4.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = if ui.available_width() < 200. { 4. } else { 6. };
            if active.is_none() {
                ui.weak("Drop panel here");
            }
            for p in group {
                if self.hidden.contains(&p) {
                    continue;
                }
                let selected = active == Some(p);
                let label = Text::new(p.name()).color(if selected { accent() } else { fg() });
                let edge = if selected {
                    accent()
                } else {
                    muted().gamma_multiply(0.35)
                };
                let tab = ui.add(
                    egui::Button::new(label)
                        .selected(selected)
                        .fill(if selected { bg() } else { panel() })
                        .stroke((1., edge))
                        .corner_radius(4.)
                        .min_size(vec2(0., 26.))
                        .sense(Sense::click_and_drag()),
                );
                if selected {
                    ui.painter().hline((tab.rect.left() + 4.)..=(tab.rect.right() - 4.), tab.rect.bottom() - 2., (2., accent()));
                }
                if tab.hovered() && !selected {
                    ui.painter().rect_stroke(
                        tab.rect,
                        4.,
                        (1., accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                if tab.clicked() {
                    self.show(p);
                }
                tab.dnd_set_drag_payload(p);
                if p == Panel::Favorites {
                    tree.favorites.drop_target(ui, &tab, None);
                }
                if tab.dnd_hover_payload::<Panel>().is_some() {
                    ui.painter()
                        .vline(tab.rect.left(), tab.rect.y_range(), (2., accent()));
                }
                if let Some(item) = tab.dnd_release_payload::<Panel>() {
                    self.place(*item, slot, Some(p));
                }
                tab.context_menu(|ui| self.panel_commands(ui, p));
                tab.on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Drag to move · Right-click for panel options");
            }
        });
    }
}
impl Browser {
    fn favorite_panel(&mut self, ui: &mut Ui) {
        if let Some(path) =
            self.tree
                .favorites
                .panel(ui, &self.nav.folder, &self.desk.recent_paths())
        {
            self.open(path);
        }
    }
    pub fn window_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Detach or dock panel", |ui| {
            for p in Panel::ALL {
                let mut float = self.dock.floating.iter().any(|(q, _)| *q == p);
                if ui.checkbox(&mut float, p.name()).changed() {
                    if float {
                        self.dock.hide(p);
                        self.dock.floating.push((p, None));
                    } else {
                        self.dock.floating.retain(|(q, _)| *q != p);
                        self.dock.show(p);
                    }
                }
            }
        });
        self.dock.upgrade();
        if ui
            .button(if self.desk.hidden {
                "Show Panels     Tab"
            } else {
                "Hide Panels     Tab"
            })
            .clicked()
        {
            self.desk.hidden = !self.desk.hidden;
            ui.close_menu();
        }
        ui.separator();
        for p in Panel::ALL {
            let mut shown = !self.dock.hidden.contains(&p);
            if ui.checkbox(&mut shown, p.name()).changed() {
                if shown {
                    self.dock.floating.retain(|(q, _)| *q != p);
                    self.desk.hidden = false;
                    self.dock.show(p);
                    if self.nav.focus
                        && (self.dock.groups[..2].iter().any(|g| g.contains(&p))
                            || self.desk.compare.active())
                    {
                        self.nav.focus = false;
                        self.nav.reveal = true;
                        self.desk.compare = Default::default();
                    }
                } else {
                    self.dock.hide(p);
                }
                ui.close_menu();
            }
        }
        ui.separator();
        if ui.button("Reset Panel Layout").clicked() {
            self.dock = Dock::default();
            self.desk.hidden = false;
            ui.close_menu();
        }
    }

    pub fn dock_panels(&mut self, ctx: &egui::Context) {
        if self.fullscreen || self.desk.hidden || self.desk.compare.active() {
            return;
        }
        self.dock.upgrade();
        let dragging = egui::DragAndDrop::has_payload_of_type::<Panel>(ctx);
        let width = ctx.available_rect().width();
        for side in 0..2 {
            if side == 0 && self.nav.focus {
                continue;
            }
            let slot = side * 2;
            let visible = |i| self.dock.visible_in(i, self.nav.focus);
            let top = visible(slot);
            let bottom = visible(slot + 1);
            if !top && !bottom && !dragging {
                continue;
            }
            let mut max = dock_limit(width, side, self.nav.focus);
            if self.extra.second && !self.extra.browse_detached {
                let Some(limit) = paired_dock_limit(width, side, self.nav.focus) else {
                    continue;
                };
                max = max.min(limit);
            }
            let size = self.dock.widths[side].clamp(170., max);
            let side_panel = if side == 0 {
                egui::SidePanel::left("dock-left")
            } else {
                egui::SidePanel::right("dock-right")
            };
            side_panel
                .resizable(false)
                .exact_width(size)
                .frame(egui::Frame::NONE.fill(panel()))
                .show(ctx, |ui| {
                    let mut area = ui.max_rect();
                    let mut handle = area;
                    if side == 0 {
                        area.max.x -= DIV;
                        handle.min.x = area.max.x;
                    } else {
                        area.min.x += DIV;
                        handle.max.x = area.min.x;
                    }
                    let grip = ui
                        .interact(handle, ui.id().with("width"), Sense::drag())
                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    ui.painter().rect_filled(
                        handle,
                        0.,
                        if grip.hovered() || grip.dragged() {
                            accent()
                        } else {
                            bg()
                        },
                    );
                    if grip.dragged() {
                        let dx = grip.drag_delta().x * if side == 0 { 1. } else { -1. };
                        self.dock.widths[side] = (size + dx).clamp(170., max);
                    }
                    if (top && bottom) || dragging {
                        let h = (area.height() - DIV).max(1.);
                        let y = area.top() + self.dock.splits[side].clamp(0.15, 0.85) * h;
                        let divider =
                            Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), DIV));
                        let grip = ui
                            .interact(divider, ui.id().with("split"), Sense::drag())
                            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
                        ui.painter().rect_filled(
                            divider,
                            0.,
                            if grip.hovered() || grip.dragged() {
                                accent()
                            } else {
                                bg()
                            },
                        );
                        if grip.dragged() {
                            self.dock.splits[side] = (self.dock.splits[side]
                                + grip.drag_delta().y / h)
                                .clamp(0.15, 0.85);
                        }
                        let mut a = area;
                        a.max.y = y;
                        self.dock_group(ui, slot, a);
                        area.min.y = y + DIV;
                        self.dock_group(ui, slot + 1, area);
                    } else {
                        self.dock_group(ui, if top { slot } else { slot + 1 }, area);
                    }
                });
        }
    }
    pub(crate) fn dock_group(&mut self, parent: &mut Ui, slot: usize, rect: Rect) {
        self.desk.panel_rects[slot] = Some(rect);
        let mut ui = parent.new_child(UiBuilder::new().id_salt(slot).max_rect(rect));
        ui.set_clip_rect(rect.intersect(parent.clip_rect()));
        let target = ui.interact(rect, ui.id().with("drop"), Sense::hover());
        ui.spacing_mut().item_spacing.y = 4.;
        egui::Frame::NONE
            .fill(raised())
            .inner_margin(egui::Margin::symmetric(5, 4))
            .show(&mut ui, |ui| {
                ui.set_width(ui.available_width());
                self.dock.header(ui, slot, &mut self.tree);
            });
        let body = ui.available_rect_before_wrap().shrink2(vec2(6., 3.));
        if body.is_positive()
            && let Some(p) = self.dock.active(slot)
        {
            let mut body_ui = ui.new_child(UiBuilder::new().id_salt(p.name()).max_rect(body));
            body_ui.set_clip_rect(ui.clip_rect().intersect(body));
            body_ui.spacing_mut().item_spacing = vec2(5., 5.);
            match p {
                Panel::Folders => {
                    if self.dock.groups[slot].contains(&Panel::Favorites)
                        && !self.dock.hidden.contains(&Panel::Favorites)
                        && let Some(path) =
                            self.tree.favorites.strip(&mut body_ui, &self.nav.folder)
                    {
                        self.open(path);
                    }
                    if body_ui
                        .checkbox(
                            &mut self.nav.recursive,
                            if body.width() < 185. {
                                "Subfolders"
                            } else {
                                "Include subfolders"
                            },
                        )
                        .on_hover_text("Include photos from subfolders")
                        .changed()
                    {
                        self.navigate(self.nav.folder.clone());
                    }
                    if let Some(path) =
                        self.tree
                            .ui(&mut body_ui, &self.nav.folder, &self.nav.children)
                    {
                        self.open(path);
                    }
                }
                Panel::Loupe => self.preview_loupe(&mut body_ui),
                Panel::Collections => self.collections_panel(&mut body_ui),
                Panel::Keywords => self.tag_panel(&mut body_ui, false),
                Panel::Preview => {
                    if self.preview(&mut body_ui, body.height()).double_clicked() {
                        self.nav.focus = !self.nav.focus;
                        self.nav.reveal = true;
                    }
                }
                _ => {
                    egui::ScrollArea::vertical()
                        .id_salt(p.name())
                        .auto_shrink([false, false])
                        .show(&mut body_ui, |ui| match p {
                            Panel::Favorites => self.favorite_panel(ui),
                            Panel::Filter => self.filters(ui),
                            Panel::Histogram => self.histogram(ui),
                            Panel::Metadata => {
                                self.metadata_panel(ui);
                            }

                            _ => unreachable!(),
                        });
                }
            }
        }
        if target.dnd_hover_payload::<Panel>().is_some() {
            ui.painter()
                .rect_stroke(rect, 0., (2., accent()), egui::StrokeKind::Inside);
        }
        if let Some(item) = target.dnd_release_payload::<Panel>() {
            self.dock.place(*item, slot, None);
        }
    }
}

impl Browser {
    fn metadata_panel(&mut self, ui: &mut Ui) {
        let captions = &self.desk.captions;
        let fields = &captions.metadata_fields;
        if captions.metadata_view != 2 {
            if !fields.filename
                && !fields.file_type
                && !fields.dimensions
                && !fields.exposure
                && !fields.adjusted
            {
                ui.weak("Enable photo fields in Preferences → Metadata.");
            }
            if let Some(path) = self.paths.get(self.selected) {
                if fields.filename {
                    ui.add(egui::Label::new(Text::new(name(path)).strong()).truncate())
                        .on_hover_text(path.display().to_string());
                }
                if let Some(photo) = &self.photo {
                    let shooting = crate::quick_exif::shooting(ui.ctx(), "browse", path);
                    ui.horizontal_wrapped(|ui| {
                        if fields.file_type {
                            ui.small(decode::extension(path).to_ascii_uppercase());
                        }
                        if fields.dimensions {
                            ui.small(photo.dims.split('·').next().unwrap_or(&photo.dims).trim());
                            if let Some(bytes) = shooting.as_ref().and_then(|s| s.bytes) {
                                ui.small(format!("{:.2} MB", bytes as f64 / 1_000_000.));
                            }
                        }
                        if fields.adjusted && self.is_edited(path) {
                            ui.colored_label(accent(), "Adjusted");
                        }
                    });
                    if fields.exposure {
                        let values: Vec<&str> = shooting.as_ref().map(|s| s.exposure.iter().map(String::as_str).collect()).unwrap_or_default();
                        if !values.is_empty() {
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                for field in values {
                                    egui::Frame::NONE.fill(bg()).corner_radius(2.)
                                        .inner_margin(egui::Margin::symmetric(6, 4))
                                        .show(ui, |ui| { ui.label(Text::new(field).size(12.)); });
                                }
                            });
                            if shooting.as_ref().is_some_and(|s| s.compact.len() < 4)
                                && !photo.metadata.is_empty() && photo.metadata != "Local development settings" {
                                ui.small(&photo.metadata);
                            }
                        } else if shooting.is_some() && !photo.metadata.is_empty() && photo.metadata != "Local development settings" {
                            ui.small(&photo.metadata);
                        } else if shooting.is_some() && !captions.hide_empty {
                            ui.weak("No exposure details available");
                        }
                    }
                }
            } else {
                ui.weak("No photo selected");
            }
        }
        if captions.metadata_view != 1 {
            self.organize_editor(ui);
        }
    }
    pub fn floating_panels(&mut self, ctx: &egui::Context) {
        if !self.dock.floating.iter().any(|(p, _)| *p == Panel::Preview) {
            self.extra.panel_preview = Default::default();
        }
        if !self.dock.floating.iter().any(|(p, _)| *p == Panel::Loupe) {
            self.extra.panel_loupe = Default::default();
        }
        for (p, geometry) in self.dock.floating.clone() {
            let mut builder = egui::ViewportBuilder::default()
                .with_title(p.name())
                .with_inner_size([360., 480.]);
            if let Some([x, y, w, h]) = geometry {
                builder = builder.with_position([x, y]).with_inner_size([w, h]);
            }
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("floating", p.name())),
                builder,
                |ctx, _| {
                    let v = ctx.input(|i| i.viewport().clone());
                    if v.close_requested() {
                        self.dock.floating.retain(|(q, _)| *q != p);
                        self.dock.show(p);
                        return;
                    }
                    if let (Some(a), Some(b)) = (v.outer_rect, v.inner_rect)
                        && let Some((_, g)) = self.dock.floating.iter_mut().find(|(q, _)| *q == p)
                    {
                        *g = Some([a.min.x, a.min.y, b.width(), b.height()]);
                    }
                    egui::CentralPanel::default().show(ctx, |ui| match p {
                        Panel::Folders => {
                            if let Some(path) =
                                self.tree.ui(ui, &self.nav.folder, &self.nav.children)
                            {
                                self.open(path);
                            }
                        }
                        Panel::Collections => self.collections_panel(ui),
                        Panel::Keywords => self.tag_panel(ui, false),
                        Panel::Preview => {
                            self.preview(ui, ui.available_height());
                        }
                        Panel::Loupe => self.preview_loupe(ui),
                        _ => {
                            egui::ScrollArea::vertical().show(ui, |ui| match p {
                                Panel::Filter => self.filters(ui),
                                Panel::Histogram => self.histogram(ui),
                                Panel::Metadata => {
                                    self.metadata_panel(ui);
                                }
                                Panel::Favorites => self.favorite_panel(ui),
                                _ => {}
                            });
                        }
                    });
                },
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_choices_round_trip_and_old_preferences_default_to_visible() {
        let old: crate::desk::Captions = serde_json::from_str("{}").unwrap();
        assert_eq!(old.metadata_fields, crate::desk::MetadataFields::default());
        let mut captions = old;
        captions.metadata_fields.dimensions = false;
        captions.metadata_fields.exposure = false;
        let restored: crate::desk::Captions =
            serde_json::from_str(&serde_json::to_string(&captions).unwrap()).unwrap();
        assert_eq!(restored.metadata_fields, captions.metadata_fields);
        assert!(restored.metadata_fields.filename);
    }
    #[test]
    fn compact_docks_leave_two_photo_columns_and_preserve_layout() {
        let dock = Dock::default();
        let tiny = dock.sketch_sides(false, 760.);
        assert!(760. - tiny[0].0 - tiny[1].0 >= 358.);
        let desktop = dock.sketch_sides(false, 1440.);
        assert_eq!([desktop[0].0, desktop[1].0], dock.widths);
        assert!(dock_limit(760., 1, true) > tiny[1].0);
    }
    #[test]
    fn old_workspaces_receive_new_tabs_once() {
        use Panel::*;
        let mut dock = Dock::default();
        dock.groups[1].retain(|p| *p != Collections);
        dock.groups[2].retain(|p| *p != Loupe);
        dock.hide(Filter);
        dock.upgrade();
        dock.upgrade();
        assert_eq!(dock.active(1), None);
        assert_eq!(dock.active(2), Some(Preview));
        dock.show(Collections);
        assert_eq!(dock.active(1), Some(Collections));
        assert_eq!(dock.groups[2], [Preview, Loupe]);
        assert_eq!(dock.groups[1], [Filter, Collections]);
    }
    #[test]
    fn move_reorder_and_reopen() {
        use Panel::*;
        let mut dock = Dock::default();
        dock.place(Folders, 3, Some(Keywords));
        assert_eq!(dock.active(0), Some(Favorites));
        assert_eq!(dock.groups[3], [Metadata, Folders, Keywords, Histogram]);
        dock.place(Folders, 3, Some(Metadata));
        assert_eq!(dock.groups[3][0], Folders);
        dock.hide(Folders);
        assert_eq!(dock.active(3), Some(Metadata));
        dock.show(Folders);
        assert_eq!(dock.active(3), Some(Folders));
        dock.place(Filter, 2, None);
        assert_eq!(dock.active(1), Some(Collections));
        assert_eq!(
            dock.groups.iter().map(Vec::len).sum::<usize>(),
            Panel::ALL.len()
        );
        dock.widths[0] = 300.;
        dock.splits[1] = 0.67;
        let saved = serde_json::to_string(&dock).unwrap();
        assert_eq!(serde_json::from_str::<Dock>(&saved).unwrap(), dock);
    }
}
