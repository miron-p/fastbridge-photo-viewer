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
pub(crate) fn apply(workspace: &mut super::Workspace, base: usize, options: &str) {
    let Some(mut prefs) = decode(base, options) else {
        return;
    };
    if !prefs.reuse {
        prefs = Settings {
            panels: prefs.panels,
            pages: prefs.pages,
            compact: prefs.compact,
            ..factory(base)
        };
    }
    workspace.activate(View { base, prefs });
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
