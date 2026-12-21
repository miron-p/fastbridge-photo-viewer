//! Shareable view settings are a strict allowlist. No paths or free text.
use super::*;
pub(crate) const NAMES: &[&str] = &[
    "Export",
    "Contact Sheet",
    "Web Gallery",
    "Client Proofing",
    "Print",
    "Slideshow",
    "Publishing",
    "Book",
];
pub(crate) const BOOK: usize = 7;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(default)]
    pub panels: Panels,
    pub pages: bool,
    pub compact: bool,
    pub reuse: bool,
    pub format: u8,
    pub quality: u8,
    pub edge: u32,
    pub rows: usize,
    pub cols: usize,
    pub margin: u32,
    pub landscape: bool,
    pub letter: bool,
    pub numbers: bool,
    pub dark: bool,
    pub layout: u8,
    pub seconds: u32,
    pub repeat: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Panels {
    #[serde(default = "strip_default")]
    pub strip: bool,
    #[serde(default = "strip_height")]
    pub strip_height: u16,
    pub left: bool,
    pub right: bool,
    pub source: u16,
    pub settings: u16,
    pub phone: bool,
    pub guides: bool,
}
fn strip_default() -> bool {
    true
}
fn strip_height() -> u16 {
    94
}
impl Default for Panels {
    fn default() -> Self {
        Self {
            strip: strip_default(),
            strip_height: strip_height(),
            left: true,
            right: true,
            source: 300,
            settings: 266,
            phone: false,
            guides: false,
        }
    }
}
fn factory(base: usize) -> Settings {
    let side = if matches!(base, 4 | BOOK) { 1 } else { 2 };
    Settings {
        panels: Panels::default(),
        pages: matches!(base, 1..=4 | BOOK),
        compact: false,
        reuse: false,
        format: 0,
        quality: 90,
        edge: 2400,
        rows: side,
        cols: side,
        margin: 20,
        landscape: false,
        letter: false,
        numbers: !matches!(base, 4 | BOOK),
        dark: true,
        layout: 0,
        seconds: 5,
        repeat: true,
    }
}
fn decode(base: usize, options: &str) -> Option<Settings> {
    if base >= NAMES.len() {
        return None;
    }
    if options.is_empty() {
        return Some(factory(base));
    }
    let s: Settings = serde_json::from_str(options).ok()?;
    ((260..=460).contains(&s.panels.source)
        && (222..=440).contains(&s.panels.settings)
        && (56..=170).contains(&s.panels.strip_height)
        && s.format <= 3
        && (5..=100).contains(&s.quality)
        && matches!(s.edge, 1600 | 2400 | 3840)
        && (1..=6).contains(&s.rows)
        && (1..=6).contains(&s.cols)
        && (4..=54).contains(&s.margin)
        && s.layout <= 2
        && (1..=60).contains(&s.seconds))
    .then_some(s)
}
pub(crate) fn valid(base: usize, options: &str) -> bool {
    decode(base, options).is_some()
}
pub(crate) fn capture(workspace: &super::Workspace) -> String {
    let mut prefs = workspace.view.prefs;
    if workspace.view.base == 6 && !prefs.reuse {
        prefs.edge = workspace.project.edge;
    }
    // Export has an explicit override switch. Other views always expose live settings.
    prefs.reuse |= workspace.view.base != 0;
    serde_json::to_string(&prefs).unwrap_or_default()
}
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub base: usize,
    pub prefs: Settings,
}
impl Default for View {
    fn default() -> Self {
        Self {
            base: 0,
            prefs: factory(0),
        }
    }
}
impl View {
    pub fn shape(self) -> (usize, usize) {
        match self.base {
            5 | BOOK => (1, 1),
            1 | 4 => (self.prefs.cols, self.prefs.rows),
            _ => (2, 2),
        }
    }
    pub fn output(self, defaults: &crate::output::Defaults) -> Result<crate::output::Defaults> {
        let mut v = serde_json::to_value(defaults).map_err(err)?;
        let s = self.prefs;
        if self.base == 0 && s.reuse {
            v["format"] = serde_json::json!(["Jpeg", "Webp", "Png", "Tiff"][s.format as usize]);
            v["quality"] = s.quality.into();
            v["resize"] = true.into();
            v["edge"] = s.edge.into();
        }
        if self.base == BOOK {
            // An imported contact sheet configuration must never introduce
            // extra cells or filename captions into a book.
            v["sheet"] = serde_json::json!({"rows":1,"cols":1,"margin":s.margin,"landscape":s.landscape,"letter":s.letter,"captions":false,"caption_format":"{number}"});
        } else if matches!(self.base, 1 | 4) {
            v["sheet"] = serde_json::json!({"rows":s.rows,"cols":s.cols,"margin":s.margin,"landscape":s.landscape,"letter":s.letter,"captions":s.numbers,"caption_format":"{number}"});
        }
        serde_json::from_value(v).map_err(err)
    }
    pub fn is_web(self) -> bool {
        matches!(self.base, 2 | 3)
    }
}
pub(crate) fn configure(ui: &mut egui::Ui, base: usize, options: &mut String) {
    let Some(mut s) = decode(base, options) else {
        if ui.button("Reset invalid view settings").clicked() {
            options.clear()
        }
        return;
    };
    ui.checkbox(&mut s.panels.left, "Show project and order");
    ui.checkbox(&mut s.panels.right, "Show output settings");
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut s.panels.strip, "Show filmstrip");
        if s.panels.strip {
            ui.add(
                egui::DragValue::new(&mut s.panels.strip_height)
                    .range(56..=170)
                    .prefix("Height "),
            );
        }
    });
    if base != 5 {
        ui.checkbox(&mut s.pages, "Open in layout preview");
    }
    if matches!(base, 2 | 3) && s.pages {
        ui.checkbox(&mut s.panels.phone, "Phone layout preview");
    }
    ui.checkbox(&mut s.compact, "Compact list · hide private captions");
    ui.checkbox(&mut s.reuse, "Remember output settings with this view");
    if s.reuse {
        controls(ui, base, &mut s);
    }
    ui.small("Selections, destinations, titles, captions and client notes stay private.");
    *options = serde_json::to_string(&s).unwrap_or_default();
}
pub(super) fn controls(ui: &mut egui::Ui, base: usize, s: &mut Settings) {
    ui.horizontal_wrapped(|ui| match base {
        0 | 6 => {
            if base == 0 {
                for (n, title) in ["JPEG", "WebP", "PNG", "TIFF"].iter().enumerate() {
                    ui.selectable_value(&mut s.format, n as u8, *title);
                }
                if s.format == 0 {
                    ui.add(
                        egui::DragValue::new(&mut s.quality)
                            .range(5..=100)
                            .prefix("Quality "),
                    );
                }
            }
            for n in [1600, 2400, 3840] {
                ui.selectable_value(&mut s.edge, n, format!("{n} px"));
            }
        }
        1 | 4 | BOOK => {
            if base != BOOK {
                ui.add(
                    egui::DragValue::new(&mut s.cols)
                        .range(1..=6)
                        .prefix("Columns "),
                );
                ui.add(
                    egui::DragValue::new(&mut s.rows)
                        .range(1..=6)
                        .prefix("Rows "),
                );
            }
            ui.add(
                egui::DragValue::new(&mut s.margin)
                    .range(4..=54)
                    .suffix(" pt margin"),
            );
            ui.selectable_value(&mut s.letter, false, "A4");
            ui.selectable_value(&mut s.letter, true, "Letter");
            ui.checkbox(&mut s.landscape, "Landscape");
            if base != BOOK {
                ui.checkbox(&mut s.numbers, "Number cells");
            }
        }
        2 | 3 => {
            for (n, title) in ["Grid", "Story", "Contact sheet"].iter().enumerate() {
                ui.selectable_value(&mut s.layout, n as u8, *title);
            }
            ui.checkbox(&mut s.dark, "Dark background");
        }
        5 => {
            ui.add(
                egui::DragValue::new(&mut s.seconds)
                    .range(1..=60)
                    .suffix(" seconds"),
            );
            ui.checkbox(&mut s.repeat, "Loop");
            ui.checkbox(&mut s.numbers, "Show numbers");
        }
        _ => {}
    });
}
fn resolved(base: usize, options: &str) -> Option<View> {
    let mut prefs = decode(base, options)?;
    if !prefs.reuse {
        prefs = Settings {
            panels: prefs.panels,
            pages: prefs.pages,
            compact: prefs.compact,
            ..factory(base)
        };
    }
    Some(View { base, prefs })
}
pub(crate) fn apply(workspace: &mut super::Workspace, base: usize, options: &str) {
    if let Some(view) = resolved(base, options) {
        workspace.activate(view);
    }
}

fn sketch_page(view: View, area: egui::Rect) -> (egui::Rect, usize, usize) {
    use egui::{Rect, vec2};
    let s = view.prefs;
    if !s.pages {
        let w = area.width().min(area.height() * 1.5);
        return (
            Rect::from_center_size(area.center(), vec2(w, w / 1.5)),
            1,
            1,
        );
    }
    if view.is_web() {
        let paper = if s.panels.phone {
            Rect::from_center_size(
                area.center(),
                vec2(area.width().min(area.height() * 0.52), area.height()),
            )
        } else {
            area
        };
        let (cols, rows) = match s.layout {
            1 => (1, 1),
            _ if s.panels.phone => (1, 2),
            2 => (4, 3),
            _ => (3, 2),
        };
        return (paper, cols, rows);
    }
    if view.base == 5 {
        return (area, 3, 2);
    }
    let (cols, rows) = view.shape();
    if !matches!(view.base, 1 | 4 | BOOK) {
        return (area, cols, rows);
    }
    let mut paper = if s.letter {
        vec2(612., 792.)
    } else {
        vec2(595., 842.)
    };
    if s.landscape {
        paper = vec2(paper.y, paper.x);
    }
    let scale = (area.width() / paper.x).min(area.height() / paper.y);
    (
        Rect::from_center_size(area.center(), paper * scale),
        cols,
        rows,
    )
}

/// A miniature of this window after applying the view, with representative
/// photo blocks only. Never open a project, start a worker or allocate a tile.
pub(crate) fn sketch(ui: &mut egui::Ui, base: usize, options: &str, rect: egui::Rect) {
    use egui::{Color32, Rect, pos2, vec2};
    let Some(view) = resolved(base, options) else {
        return;
    };
    if rect.width() < 100. || rect.height() < 50. || !ui.is_rect_visible(rect) {
        return;
    }
    let s = view.prefs;
    let p = s.panels;
    let painter = ui.painter_at(rect);
    let v = ui.visuals();
    let accent = v.selection.stroke.color;
    let muted = v.text_color().gamma_multiply(0.35);
    let screen = ui.ctx().screen_rect();
    let width =
        (screen.width() - egui::Frame::central_panel(ui.style()).inner_margin.sum().x).max(1.);
    let height = (screen.height() - 96.).max(1.);
    let (left, right) = panels::sketch_widths(width, p);
    painter.rect_filled(rect, 3., v.extreme_bg_color);
    let mut center = rect.shrink(3.);
    let scale = center.width() / width;
    if p.strip && height >= 260. && width >= 140. {
        let h = (center.height() * (p.strip_height as f32 / height).min(0.22)).max(6.);
        let count = (center.width() / (h * 1.45)).round().clamp(3., 20.) as usize;
        let step = center.width() / count as f32;
        for i in 0..count {
            let tile = Rect::from_min_size(
                pos2(center.left() + i as f32 * step, center.bottom() - h),
                vec2(step - 1., h),
            );
            painter.rect_filled(tile, 1., if i == 0 { accent } else { muted });
        }
        center.max.y -= h + 3.;
    }
    for (project, span) in [(true, left * scale), (false, right * scale)] {
        if span < 5. {
            continue;
        }
        let mut panel = center;
        if project {
            panel.max.x = center.left() + span;
            center.min.x = panel.right() + 2.;
        } else {
            panel.min.x = center.right() - span;
            center.max.x = panel.left() - 2.;
        }
        painter.rect_filled(panel, 2., v.panel_fill);
        let step = if project && !s.compact { 13. } else { 8. };
        let mut y = panel.top() + 4.;
        while y + step <= panel.bottom() {
            let row =
                Rect::from_min_size(pos2(panel.left() + 3., y), vec2((span - 6.).max(1.), 2.));
            painter.rect_filled(row, 1., muted);
            if project && !s.compact {
                painter.rect_filled(
                    Rect::from_min_size(row.min + vec2(0., 4.), vec2(row.width() * 0.6, 2.)),
                    1.,
                    muted,
                );
            }
            y += step;
        }
        if !project {
            let button = Rect::from_center_size(
                panel.center_bottom() - vec2(0., 5.),
                vec2((span - 6.).max(1.), 4.),
            );
            painter.rect_filled(button, 1., accent);
        }
    }
    let (paper, cols, rows) = sketch_page(view, center.shrink(2.));
    let mut body = paper;
    if s.pages && view.is_web() {
        let (bg, ink) = if s.dark {
            (Color32::from_gray(22), Color32::LIGHT_GRAY)
        } else {
            (Color32::from_gray(247), Color32::DARK_GRAY)
        };
        painter.rect_filled(paper, 2., bg);
        painter.rect_filled(
            Rect::from_center_size(
                paper.center_top() + vec2(0., 4.),
                vec2(paper.width() * 0.42, 2.),
            ),
            1.,
            ink,
        );
        body = paper.shrink(2.);
        body.min.y += 6.;
    } else if s.pages && matches!(base, 1 | 4 | BOOK) {
        painter.rect_filled(paper, 0., Color32::WHITE);
        body = paper.shrink(
            paper.width().min(paper.height()) * s.margin as f32
                / if s.letter { 612. } else { 595. },
        );
    }
    let cell = vec2(body.width() / cols as f32, body.height() / rows as f32);
    for row in 0..rows {
        for col in 0..cols {
            let r = Rect::from_min_size(
                body.min + vec2(col as f32 * cell.x, row as f32 * cell.y),
                cell,
            );
            painter.rect_filled(
                r.shrink(0.8),
                1.,
                accent.gamma_multiply(if (row + col) % 2 == 0 { 0.8 } else { 0.5 }),
            );
        }
    }
}
impl Workspace {
    pub(super) fn activate(&mut self, view: View) {
        self.view = view;
        self.page = Some(
            self.page
                .unwrap_or(0)
                .min(self.project.items.len().saturating_sub(1)),
        );
        self.reveal = self.page;
        self.drawer = None;
        self.web_mode = view.is_web();
        self.leave_view();
        if self.job.is_none() {
            self.status.clear();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sketch_matches_applied_settings_for_paper_and_mobile_views() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(180., 76.));
        let mut s = factory(1);
        s.rows = 6;
        s.cols = 3;
        s.landscape = true;
        for reuse in [false, true] {
            s.reuse = reuse;
            let options = serde_json::to_string(&s).unwrap();
            let view = resolved(1, &options).unwrap();
            let (page, cols, rows) = sketch_page(view, area);
            assert!(area.expand(0.01).contains_rect(page));
            assert_eq!(page.width() > page.height(), reuse);
            assert_eq!((cols, rows), if reuse { (3, 6) } else { (2, 2) });
            let mut workspace = Workspace::default();
            apply(&mut workspace, 1, &options);
            assert_eq!(workspace.view.prefs, view.prefs);
        }
        let mut web = resolved(3, "").unwrap();
        web.prefs.panels.phone = true;
        let (page, cols, rows) = sketch_page(web, area);
        assert_eq!((cols, rows), (1, 2));
        assert!((page.width() / page.height() - 0.52).abs() < 0.001);
        web.prefs.layout = 1;
        assert_eq!(sketch_page(web, area), (page, 1, 1));
        web.prefs.pages = false;
        assert!(sketch_page(web, area).0.width() > page.width());
    }

    #[test]
    fn sketch_is_paint_only_for_all_views_and_narrow_drawers() {
        let ctx = egui::Context::default();
        for (window, size) in [
            (780., egui::vec2(210., 86.)),
            (1440., egui::vec2(430., 135.)),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(window, 720.),
                )),
                ..Default::default()
            };
            let rect = egui::Rect::from_min_size(egui::pos2(30., 30.), size);
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let cursor = ui.cursor();
                    for base in 0..NAMES.len() {
                        sketch(ui, base, "", rect);
                    }
                    sketch(ui, NAMES.len(), "invalid", rect);
                    assert_eq!(ui.cursor(), cursor);
                });
            });
            assert!(out.shapes.iter().filter(|s| s.clip_rect == rect).count() > NAMES.len());
        }
    }
    #[test]
    fn views_isolate_content_and_validate_options() {
        let mut w = Workspace::default();
        w.project.include(vec!["private/photo.jpg".into()], false);
        w.project.items[0].caption = "private text".into();
        w.destination = Some("private/location".into());
        for base in 0..NAMES.len() {
            let mut s = factory(base);
            s.reuse = true;
            let data = serde_json::to_string(&s).unwrap();
            assert!(valid(base, &data));
            assert!(!data.contains("private"));
            apply(&mut w, base, &data);
            assert_eq!(w.view.base, base);
            assert_eq!(w.project.items[0].caption, "private text");
            assert!(w.job.is_none() && w.web_job.is_none() && w.playing.is_none());
            assert!(!w.dirty);
            assert!(w.view.output(&Default::default()).is_ok());
            let mut bad = serde_json::to_value(s).unwrap();
            bad["path"] = "private/gallery".into();
            assert!(!valid(base, &bad.to_string()));
        }
        assert!(!valid(NAMES.len(), ""));
        assert!(!valid(3, "bad json"));
    }
    #[test]
    fn capture_matches_live_controls_without_private_data() {
        let mut w = Workspace::default();
        w.project.include(vec!["private/photo.jpg".into()], false);
        w.destination = Some("private/output".into());
        w.project.edge = 3840;
        for base in 0..NAMES.len() {
            apply(&mut w, base, "");
            w.view.prefs.pages = true;
            w.view.prefs.cols = 3;
            let data = capture(&w);
            assert!(!data.contains("private"));
            let s = decode(base, &data).unwrap();
            assert!(s.pages);
            assert_eq!(s.reuse, base != 0);
            if base == 6 {
                assert_eq!(s.edge, 3840);
            }
            if base == 1 {
                assert_eq!(s.cols, 3);
            }
        }
    }
    #[test]
    fn panel_settings_survive_custom_views_and_legacy_views_open() {
        let mut w = Workspace::default();
        apply(&mut w, 1, "");
        w.view.prefs.panels.source = 350;
        w.view.prefs.panels.right = false;
        w.view.prefs.panels.guides = true;
        let data = capture(&w);
        apply(&mut w, 1, "");
        apply(&mut w, 1, &data);
        assert_eq!(w.view.prefs.panels.source, 350);
        assert!(!w.view.prefs.panels.right);
        assert!(w.view.prefs.panels.guides);
        let mut bad = serde_json::to_value(w.view.prefs).unwrap();
        bad["panels"]["source"] = 1000.into();
        assert!(!valid(1, &bad.to_string()));
        bad.as_object_mut().unwrap().remove("panels");
        assert_eq!(
            decode(1, &bad.to_string()).unwrap().panels,
            Panels::default()
        );
    }
    #[test]
    fn no_reuse_preserves_project_settings() {
        let mut w = Workspace::default();
        w.project.edge = 3840;
        let mut s = factory(6);
        s.edge = 1600;
        apply(&mut w, 6, &serde_json::to_string(&s).unwrap());
        assert_eq!(w.project.edge, 3840);
        assert!(!w.view.prefs.reuse);
    }
}
