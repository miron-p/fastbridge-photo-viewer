//! Contextual guidance. The guide points at controls registered in this frame.
//! It never synthesises input, loads photographs, writes edits or changes layouts.
use crate::{desk, egui};
use egui::{Context, Id, Key, Rect, Ui, vec2};
use serde::{Deserialize, Serialize};
use std::time::Duration;
pub(crate) const BUILD: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " · ",
    env!("FASTBRIDGE_REVISION")
);
pub(crate) const TITLE: &str = concat!(
    "FastBridge Photo Viewer ",
    env!("CARGO_PKG_VERSION"),
    " · ",
    env!("FASTBRIDGE_REVISION")
);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEY: &str = "guidance-v1";
const TARGETS: [&str; 7] = [
    "Browse", "Develop", "Deliver", "Workflow", "Windows", "Gradient", "Gallery",
];
fn index(name: &str) -> Option<usize> {
    TARGETS.iter().position(|v| *v == name)
}
fn id() -> Id {
    Id::new("fastbridge-guidance")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    tips: bool,
    upgrades: bool,
    welcome: bool,
    last_version: String,
    seen: Vec<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            tips: true,
            upgrades: true,
            welcome: true,
            last_version: String::new(),
            seen: vec![],
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tour {
    Welcome,
    Changes,
    Gradient,
    Gallery,
    Workflow,
    Windows,
}
impl Tour {
    fn name(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome to FastBridge",
            Self::Changes => "What's New",
            Self::Gradient => "Linear gradient",
            Self::Gallery => "Client proofs",
            Self::Workflow => "Workflow",
            Self::Windows => "Multiple screens",
        }
    }
    fn steps(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Self::Welcome => &[
                (
                    "Browse",
                    "Start with a folder",
                    "Open a folder in the drive tree. Select a thumbnail and press Space for a full-screen preview.",
                ),
                (
                    "Develop",
                    "Edit one photo",
                    "Select Develop for the active photo. Done returns to the browser. The filmstrip keeps your other choices nearby.",
                ),
                (
                    "Deliver",
                    "Make a client proof",
                    "Choose Deliver and add the selected photos. Order them here before exporting a PDF or a web gallery.",
                ),
                (
                    "Workflow",
                    "Automate repeat exports",
                    "Choose Workflow to create web and print copies together. Review the proposed names with Dry run before starting.",
                ),
                (
                    "Windows",
                    "Use a second screen",
                    "The Window menu lets you keep Browse visible while you edit. Move the detached editor to another display.",
                ),
            ],
            Self::Changes => &[
                (
                    "Browse",
                    "Four modules",
                    "Browse folders, Develop an edit, Deliver a proof or automate exports in Workflow. The tabs share your selection.",
                ),
                (
                    "Windows",
                    "Edit on another screen",
                    "Detach Develop or open a clean live preview from Window. Closing a detached editor keeps the browser available.",
                ),
                (
                    "Develop",
                    "More precise masking",
                    "Start a linear gradient outside the photo. The end handles adjust the fade. The green handle rotates the line.",
                ),
                (
                    "Deliver",
                    "Track client proofs",
                    "Save the order and versions in a local project. Check changes before refreshing the output.",
                ),
                (
                    "Workflow",
                    "Make several outputs",
                    "Try Web + Print. Each branch can have its own destination, size and filters. Inspect the dry run for conflicts.",
                ),
            ],
            Self::Gradient => &[
                (
                    "Gradient",
                    "Start in the margin",
                    "In Develop, choose Masking and a linear gradient. Drag from the grey margin onto the photograph.",
                ),
                (
                    "Gradient",
                    "Shape the fade",
                    "Pull an end to change the fade. Drag the centre to move the gradient or the green handle to rotate it.",
                ),
                (
                    "Gradient",
                    "Check the result",
                    "Adjust the mask exposure. Press O to inspect coverage. Closing this guide leaves any edits you made in place.",
                ),
            ],
            Self::Gallery => &[
                (
                    "Gallery",
                    "Choose the audience",
                    "In Deliver, add photos and open Portfolio / client proof. Choose Client proofs to collect choices or Final downloads for delivery.",
                ),
                (
                    "Gallery",
                    "Review access",
                    "Check the watermark and which downloads you allow. Review captions and details before sharing.",
                ),
                (
                    "Gallery",
                    "Check the local site",
                    "Build the gallery locally and open index.html to check desktop and phone layouts. Sharing the files is a separate step.",
                ),
            ],
            Self::Workflow => &[
                (
                    "Workflow",
                    "Try Web + Print",
                    "Start with a selection in Browse. In Workflow choose Web + Print to prepare two independent outputs.",
                ),
                (
                    "Workflow",
                    "Choose the branches",
                    "Select a branch to change its format, size, filters and destination. Up and Down change the processing order.",
                ),
                (
                    "Workflow",
                    "Check before running",
                    "Dry run lists destination names and metadata. Resolve any conflicts before choosing Run workflow.",
                ),
            ],
            Self::Windows => &[
                (
                    "Windows",
                    "Detach the editor",
                    "Choose Window → Develop in New Window. Move the editor to the other screen while Browse stays open.",
                ),
                (
                    "Windows",
                    "Inspect the result",
                    "Open Live preview for a clean view. You can also use this arrangement with windows side by side.",
                ),
            ],
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Changes => "changes",
            Self::Gradient => "gradient",
            Self::Gallery => "gallery",
            Self::Workflow => "workflow",
            Self::Windows => "windows",
        }
    }
}

fn version(v: &str) -> [u32; 3] {
    let mut parts = v.split(['.', '-']);
    std::array::from_fn(|_| {
        parts
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or_default()
    })
}
impl Preferences {
    fn next(&self) -> Option<Tour> {
        if self.last_version.is_empty() {
            self.welcome.then_some(Tour::Welcome)
        } else if self.upgrades && version(&self.last_version) < version(VERSION) {
            Some(Tour::Changes)
        } else {
            None
        }
    }
    fn acknowledge(&mut self, tour: Tour) {
        if matches!(tour, Tour::Welcome | Tour::Changes) {
            if version(&self.last_version) <= version(VERSION) {
                self.last_version = VERSION.to_owned();
            }
        } else if !self.seen.iter().any(|k| k == tour.key()) {
            self.seen.push(tour.key().into());
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Later,
    Finish,
    Back,
    Next,
    Start,
    Show,
}
#[derive(Clone, Copy)]
struct Card {
    tour: Tour,
    step: usize,
    invitation: bool,
}
#[derive(Default, Clone)]
struct State {
    about: bool,
    anchors: [Option<Rect>; 7],
    active: Option<usize>,
    prefs: Preferences,
    loaded: bool,
    dirty: bool,
    initial: bool,
    delay: Option<f64>,
    card: Option<Card>,
    shown: bool,
    error: Option<String>,
    postponed: Vec<Tour>,
}
impl State {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match desk::db().and_then(|db|{
       let mut prefs:Preferences=desk::get(&db,KEY)?;
       if prefs.last_version.is_empty() {
         // Only established users with pre-guidance preferences qualify as upgrades.
         let old:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM browser04 WHERE k='prefs') AND NOT EXISTS(SELECT 1 FROM browser04 WHERE k=?1)",[KEY],|r|r.get(0)).map_err(|e|e.to_string())?;
         if old {prefs.last_version="1.9.0".into();}
       }
       Ok(prefs)
    }){
      Ok(p)=>self.prefs=p,
      Err(e)=>{self.error=Some(e);self.initial=true;self.prefs.tips=false;}
    }
    }
    fn flush(&mut self) {
        if self.dirty {
            self.dirty = false;
            self.error = desk::db()
                .and_then(|db| desk::put(&db, KEY, &self.prefs))
                .err();
        }
    }
    fn open(&mut self, tour: Tour, invitation: bool) {
        self.card = Some(Card {
            tour,
            step: 0,
            invitation,
        });
        self.shown = false;
    }
    fn action(&mut self, a: Action) {
        let Some(mut c) = self.card else { return };
        let n = c.tour.steps().len();
        match a {
            Action::Later => {
                self.postponed.push(c.tour);
                self.card = None;
                return;
            }
            Action::Finish => {
                self.prefs.acknowledge(c.tour);
                self.dirty = true;
                self.card = None;
                return;
            }
            Action::Back => c.step = c.step.saturating_sub(1),
            Action::Start => c.invitation = false,
            Action::Show => {
                let next = match c.step {
                    1 => Tour::Windows,
                    2 => Tour::Gradient,
                    3 => Tour::Gallery,
                    4 => Tour::Workflow,
                    _ => Tour::Welcome,
                };
                self.prefs.acknowledge(c.tour);
                self.dirty = true;
                self.open(next, false);
                return;
            }
            Action::Next if c.invitation => c.invitation = false,
            Action::Next if c.step + 1 < n => c.step += 1,
            Action::Next => {
                self.action(Action::Finish);
                return;
            }
        }
        self.card = Some(c);
    }
    fn automatic(&mut self) {
        if self.card.is_some() {
            return;
        }
        if !self.initial && self.active == index("Browse") {
            self.initial = true;
            if let Some(t) = self.prefs.next() {
                self.open(t, true);
                return;
            }
        }
        if !self.prefs.tips {
            return;
        }
        for (t, i) in [(Tour::Gradient, 5), (Tour::Gallery, 6), (Tour::Workflow, 3)] {
            if (if i == 3 {
                self.active == Some(i)
            } else {
                self.anchors[i].is_some()
            }) && !self.postponed.contains(&t)
                && !self.prefs.seen.iter().any(|s| s == t.key())
            {
                self.open(t, true);
                break;
            }
        }
    }
}
pub(crate) fn begin(ctx: &Context) {
    let (shown, manual) = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_default::<State>(id());
        s.anchors = [None; 7];
        s.active = None;
        (
            std::mem::take(&mut s.shown),
            s.card.is_some_and(|c| !c.invitation),
        )
    });
    if !shown
        || ctx.wants_keyboard_input()
        || ctx.memory(|m| m.any_popup_open())
        || ctx.input(|i| i.pointer.any_down())
    {
        return;
    }
    let action = ctx.input_mut(|i| {
        let plain = egui::Modifiers::NONE;
        if i.consume_key(plain, Key::Escape) {
            Some(Action::Finish)
        } else if manual
            && (i.consume_key(plain, Key::Enter) || i.consume_key(plain, Key::ArrowRight))
        {
            Some(Action::Next)
        } else if manual && i.consume_key(plain, Key::ArrowLeft) {
            Some(Action::Back)
        } else {
            None
        }
    });
    if let Some(a) = action {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<State>(id()).action(a));
    }
}
pub(crate) fn anchor(ctx: &Context, label: &str, rect: Rect) {
    if let Some(i) = index(label)
        && rect.is_positive()
        && rect.is_finite()
    {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<State>(id()).anchors[i] = Some(rect));
    }
}
pub(crate) fn first_use(ctx: &Context, label: &str, rect: Rect) {
    anchor(ctx, label, rect);
}
pub(crate) fn active(ctx: &Context, label: &str) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<State>(id()).active = index(label));
}
pub(crate) fn help(ui: &mut Ui) {
    if ui.button(format!("About FastBridge {VERSION}…")).clicked() {
        ui.ctx()
            .data_mut(|d| d.get_temp_mut_or_default::<State>(id()).about = true);
        ui.close_menu();
    }
    ui.separator();
    let mut choice = None;
    ui.menu_button("Replay tours", |ui| {
        for t in [
            Tour::Welcome,
            Tour::Gradient,
            Tour::Gallery,
            Tour::Workflow,
            Tour::Windows,
        ] {
            if ui.button(t.name()).clicked() {
                choice = Some(t);
                ui.close_menu();
            }
        }
    });
    if ui.button("What's New…").clicked() {
        choice = Some(Tour::Changes);
        ui.close_menu();
    }
    if let Some(t) = choice {
        ui.ctx().data_mut(|d| {
            let s = d.get_temp_mut_or_default::<State>(id());
            s.initial = true;
            s.open(t, false);
        });
    }
}
pub(crate) fn settings(ui: &mut Ui) {
    let mut s = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<State>(id()))
        .unwrap_or_default();
    s.load();
    ui.strong("Guidance");
    ui.small("Saved immediately. Replay any tour from Help.");
    let a = ui
        .checkbox(
            &mut s.prefs.welcome,
            "Offer the welcome tour on first launch",
        )
        .changed();
    let b = ui
        .checkbox(&mut s.prefs.tips, "Show first-use tool tips")
        .changed();
    let c = ui
        .checkbox(&mut s.prefs.upgrades, "Show What's New after updates")
        .changed();
    if a || b || c {
        s.dirty = true;
        if let Some(card) = s.card
            && card.invitation
            && match card.tour {
                Tour::Changes => !s.prefs.upgrades,
                Tour::Welcome => !s.prefs.welcome,
                _ => !s.prefs.tips,
            }
        {
            s.card = None;
        }
        s.flush();
    }
    if let Some(e) = &s.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id(), s));
}

// Prefer a free edge, then the least overlap on a very small screen.
fn location(screen: Rect, target: Rect, size: egui::Vec2) -> Rect {
    let left = screen.left();
    let right = (screen.right() - size.x).max(left);
    let top = screen.top();
    let bottom = (screen.bottom() - size.y).max(top);
    let x = (target.center().x - size.x / 2.).clamp(left, right);
    let y = (target.center().y - size.y / 2.).clamp(top, bottom);
    let mut best = Rect::from_min_size(egui::pos2(right, bottom), size);
    let mut area = f32::INFINITY;
    for (xx, yy) in [
        (x, target.bottom() + 14.),
        (x, target.top() - size.y - 14.),
        (target.left() - size.x - 14., y),
        (target.right() + 14., y),
        (right, bottom),
        (left, bottom),
        (right, top),
        (left, top),
    ] {
        let r = Rect::from_min_size(
            egui::pos2(xx.clamp(left, right), yy.clamp(top, bottom)),
            size,
        );
        let overlap = r.intersect(target.expand(6.));
        let score = if overlap.is_positive() {
            overlap.area()
        } else {
            0.
        };
        if score < area {
            best = r;
            area = score;
        }
        if score == 0. {
            break;
        }
    }
    best
}
pub(crate) fn show(ctx: &Context) {
    let mut s = ctx
        .data_mut(|d| d.remove_temp::<State>(id()))
        .unwrap_or_default();
    if s.about {
        let response = egui::Modal::new("about-fastbridge".into()).show(ctx, |ui| {
            ui.set_width(334.);
            ui.heading("FastBridge Photo Viewer");
            ui.label(env!("CARGO_PKG_DESCRIPTION"));
            ui.separator();
            let target = env!("FASTBRIDGE_TARGET");
            let mode = if cfg!(debug_assertions) {
                "Debug"
            } else {
                "Optimized"
            };
            egui::Grid::new("build-details").show(ui, |ui| {
                for (name, value) in [
                    ("Version", VERSION),
                    ("Revision", env!("FASTBRIDGE_REVISION")),
                    ("Platform", target),
                    ("Build", mode),
                    ("License", env!("CARGO_PKG_LICENSE")),
                ] {
                    ui.weak(name);
                    ui.label(value);
                    ui.end_row();
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Copy build info").clicked() {
                    ctx.copy_text(format!("{TITLE} · {target} · {mode}"));
                }
                if ui.button("Close").clicked() {
                    s.about = false;
                }
            });
        });
        if response.should_close() {
            s.about = false;
        }
    } else {
        draw(ctx, &mut s);
    }
    s.flush();
    ctx.data_mut(|d| d.insert_temp(id(), s));
}
fn draw(ctx: &Context, s: &mut State) {
    if s.active.is_none() && s.anchors[6].is_none() {
        return;
    }
    if ctx.memory(|m| m.any_popup_open())
        || ctx.wants_keyboard_input()
        || ctx.input(|i| i.pointer.is_decidedly_dragging() || !i.focused)
    {
        return;
    }
    // Defer all profile reads until after the first frames and skip them entirely in benchmarks.
    let now = ctx.input(|i| i.time);
    if !s.loaded && s.card.is_none() && now < *s.delay.get_or_insert(now + 0.9) {
        ctx.request_repaint_after(Duration::from_millis(950));
        return;
    }
    s.load();
    if s.card.is_some_and(|c| {
        c.invitation
            && match c.tour {
                Tour::Gradient => s.anchors[5].is_none(),
                Tour::Gallery => s.anchors[6].is_none(),
                Tour::Workflow => s.active != Some(3),
                _ => s.active != Some(0),
            }
    }) {
        s.action(Action::Later);
    }
    s.automatic();
    let Some(c) = s.card else { return };
    let steps = c.tour.steps();
    let (label, title, body) = steps[c.step];
    let screen = ctx.screen_rect().shrink(10.);
    if screen.width() < 220. || screen.height() < 156. {
        return;
    }
    let target = index(label)
        .and_then(|i| s.anchors[i])
        .or_else(|| match c.tour {
            Tour::Gradient => s.anchors[1],
            Tour::Gallery => s.anchors[2],
            _ => None,
        })
        .map(|r| r.intersect(screen))
        .filter(Rect::is_positive);
    let width = screen.width().min(318.);
    let size = vec2(
        width,
        screen.height().min(if c.invitation { 142. } else { 205. }),
    );
    let anchor = target.unwrap_or(Rect::from_center_size(screen.center(), vec2(1., 1.)));
    let placement = if c.invitation && matches!(c.tour, Tour::Welcome | Tour::Changes) {
        Rect::from_min_size(screen.max - size, size)
    } else {
        location(screen, anchor, size)
    };
    let area_id = Id::new("fastbridge-tour-card");
    let mut action = None;
    let panel = egui::Area::new(area_id)
        .fixed_pos(placement.min)
        .movable(false)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width((width - 20.).max(180.));
                ui.spacing_mut().button_padding = vec2(8., 5.);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(c.tour.name());
                    if c.tour == Tour::Changes {
                        ui.small(VERSION);
                    }
                    if !c.invitation {
                        ui.small(format!("{} / {}", c.step + 1, steps.len()));
                    }
                });
                if c.invitation {
                    ui.label(match c.tour {
                        Tour::Welcome => "Take a quick tour of the four modules.",
                        Tour::Changes => "See the changes in this version.",
                        _ => title,
                    });
                } else {
                    ui.separator();
                    ui.strong(title);
                    egui::ScrollArea::vertical()
                        .id_salt("tour-body")
                        .max_height((size.y - 119.).max(34.))
                        .show(ui, |ui| {
                            ui.label(body);
                        });
                }
                ui.horizontal_wrapped(|ui| {
                    if c.invitation {
                        if ui.button("Show me").clicked() {
                            action = Some(Action::Start);
                        }
                        if ui.button("Later").clicked() {
                            action = Some(Action::Later);
                        }
                        if ui.button("Dismiss").clicked() {
                            action = Some(Action::Finish);
                        }
                    } else {
                        if ui
                            .add_enabled(c.step > 0, egui::Button::new("Back"))
                            .clicked()
                        {
                            action = Some(Action::Back);
                        }
                        if ui
                            .button(if c.step + 1 == steps.len() {
                                "Done"
                            } else {
                                "Next"
                            })
                            .clicked()
                        {
                            action = Some(Action::Next);
                        }
                        if c.tour == Tour::Changes && ui.button("Show me").clicked() {
                            action = Some(Action::Show);
                        }
                        if ui.button("Skip").clicked() {
                            action = Some(Action::Finish);
                        }
                    }
                });
            });
        });
    if let Some(target) = target
        && !c.invitation
    {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::new("tour-outline"),
        ));
        let stroke = egui::Stroke::new(2_f32, egui::Color32::from_rgb(61, 164, 255));
        painter.rect_stroke(target.expand(2.), 4., stroke, egui::StrokeKind::Outside);
        if !target.intersects(panel.response.rect) {
            let a = target.clamp(panel.response.rect.center());
            let b = panel.response.rect.clamp(a);
            painter.line_segment([a, b], stroke);
        }
    }
    s.shown = true;
    if let Some(a) = action {
        s.action(a);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escape_dismisses_visible_tour_without_reaching_the_editor() {
        let ctx = Context::default();
        let mut state = State::default();
        state.open(Tour::Gradient, false);
        state.shown = true;
        state.anchors[5] = Some(Rect::EVERYTHING);
        ctx.data_mut(|d| d.insert_temp(id(), state));
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            begin(ctx);
            assert!(!ctx.input(|i| i.key_pressed(Key::Escape)));
            let state = ctx.data(|d| d.get_temp::<State>(id()).unwrap());
            assert!(state.card.is_none());
            assert_eq!(state.prefs.seen, vec!["gradient".to_owned()]);
            assert!(state.anchors.iter().all(Option::is_none));
        });
    }
    #[test]
    fn first_launch_and_upgrade_do_not_reset_other_tours() {
        let mut p = Preferences::default();
        assert_eq!(p.next(), Some(Tour::Welcome));
        p.acknowledge(Tour::Gradient);
        p.acknowledge(Tour::Welcome);
        assert_eq!(p.next(), None);
        p.last_version = "1.0.0".into();
        assert_eq!(p.next(), Some(Tour::Changes));
        p.upgrades = false;
        assert_eq!(p.next(), None);
        p.acknowledge(Tour::Changes);
        assert_eq!(p.seen, vec!["gradient".to_owned()]);
        assert!(version("1.10.1") > version("1.9.9"));
    }
    #[test]
    fn anchored_card_fits_small_screens() {
        for scale in [1., 1.25, 1.5] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1366., 768.) / scale);
            for p in [
                screen.left_top(),
                screen.center(),
                screen.right_bottom() - vec2(80., 30.),
            ] {
                let target = Rect::from_min_size(p, vec2(80., 30.));
                let card = location(screen.shrink(8.), target, vec2(318., 205.));
                assert!(screen.contains_rect(card));
                assert!(!card.intersects(target));
            }
        }
    }
    #[test]
    fn skip_dismiss_and_replay_are_independent() {
        let mut s = State {
            initial: true,
            ..Default::default()
        };
        s.anchors[5] = Some(Rect::EVERYTHING);
        s.automatic();
        s.action(Action::Later);
        s.automatic();
        assert!(s.card.is_none());
        assert!(s.prefs.seen.is_empty());
        s.open(Tour::Gradient, false);
        s.action(Action::Next);
        assert_eq!(s.card.unwrap().step, 1);
        s.action(Action::Back);
        assert_eq!(s.card.unwrap().step, 0);
        s.action(Action::Finish);
        s.postponed.clear();
        s.automatic();
        assert!(s.card.is_none());
        s.open(Tour::Gradient, false);
        assert!(s.card.is_some());
    }
}

#[test]
fn build_identifier_is_visible_and_portable() {
    assert!(TITLE.contains(BUILD));
    assert!(BUILD.starts_with(env!("CARGO_PKG_VERSION")));
    assert!(!env!("FASTBRIDGE_REVISION").is_empty());
    assert!(!env!("FASTBRIDGE_TARGET").is_empty());
}
