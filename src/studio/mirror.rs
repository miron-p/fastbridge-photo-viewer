//! Session-only routing. A pinned source never reveals a different photo on close.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Choice {
    #[default]
    Follow,
    Main,
    Detached,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::Follow => "Follow focused editor",
            Self::Main => "Main Develop",
            Self::Detached => "Detached Develop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Main,
    Detached,
    Browse,
    NoMain,
    NoDetached,
}

impl Source {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Main => "Main Develop",
            Self::Detached => "Detached Develop",
            Self::Browse => "Browse",
            Self::NoMain => "Main Develop unavailable",
            Self::NoDetached => "Detached Develop unavailable",
        }
    }
}

// Keep only a weak record of what was actually displayed until the user
// locks it. A menu in another window must never re-resolve to a new photo.
#[derive(Clone)]
pub(super) enum Frame {
    Develop(Arc<egui::ColorImage>),
    Browse(Arc<image::RgbaImage>, u64, f32),
}
enum Shown {
    Develop(std::sync::Weak<egui::ColorImage>),
    Browse(std::sync::Weak<image::RgbaImage>, u64, f32),
}
impl Frame {
    fn weak(&self) -> Shown {
        match self {
            Self::Develop(image) => Shown::Develop(Arc::downgrade(image)),
            Self::Browse(image, generation, ev) => {
                Shown::Browse(Arc::downgrade(image), *generation, *ev)
            }
        }
    }
}
impl Shown {
    fn capture(&self) -> Option<Frame> {
        match self {
            Self::Develop(image) => Some(Frame::Develop(image.upgrade()?)),
            Self::Browse(image, generation, ev) => {
                Some(Frame::Browse(image.upgrade()?, *generation, *ev))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Routing {
    frozen: Option<Frame>,
    shown: Option<Shown>,
    choice: Choice,
    last_detached: bool,
}

impl Routing {
    pub(super) fn clear_reference(&mut self) {
        self.frozen = None;
        self.shown = None;
    }
    pub(super) fn frame(&mut self, live: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        if let Some(frame) = &self.frozen {
            return Some(frame.clone());
        }
        let current = live();
        self.shown = current.as_ref().map(Frame::weak);
        current
    }
    pub(super) fn locked(&self) -> bool {
        self.frozen.is_some()
    }
    fn toggle(&mut self) {
        if self.locked() {
            self.clear_reference();
        } else {
            self.frozen = self.shown.as_ref().and_then(Shown::capture);
        }
    }
    fn lock_button(&mut self, ui: &mut egui::Ui) {
        let text = if self.locked() {
            "Resume live preview"
        } else {
            "Lock reference photo"
        };
        if ui.add_enabled(self.locked() || self.shown.is_some(), egui::Button::new(text))
            .on_hover_text("Open Live preview and press L there to lock or resume. A locked photo stays unchanged while you edit or browse.")
            .clicked() {
            self.toggle();
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            ui.close_menu();
        }
    }
    pub(super) fn shortcuts(&mut self, ui: &mut egui::Ui) {
        if !ui.ctx().wants_keyboard_input()
            && ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key {
                key: egui::Key::L, pressed: true, repeat: false, modifiers, ..
            } if modifiers.is_none())
                })
            })
        {
            self.toggle();
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        ui.interact(
            ui.max_rect(),
            ui.id().with("preview-lock"),
            egui::Sense::click(),
        )
        .context_menu(|ui| self.lock_button(ui));
    }

    pub(super) fn menu(&mut self, ui: &mut egui::Ui, open: &mut bool) {
        ui.menu_button("Preview source", |ui| {
            self.lock_button(ui);
            ui.separator();
            for choice in [Choice::Follow, Choice::Main, Choice::Detached] {
                if ui
                    .selectable_label(!self.locked() && self.choice == choice, choice.label())
                    .clicked()
                {
                    self.clear_reference();
                    self.choice = choice;
                    *open = true;
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.small("Follow shows Browse when both editors close.");
            ui.small("A pinned preview waits for its editor to reopen.");
        });
    }

    pub(super) fn resolve(
        &mut self,
        main: bool,
        detached: bool,
        main_focus: bool,
        detached_focus: bool,
    ) -> Source {
        // Keep the last focused editor when focus moves to the mirror or another app.
        match (main, detached) {
            (false, true) => self.last_detached = true,
            (true, true) if main_focus != detached_focus => self.last_detached = detached_focus,
            (_, false) => self.last_detached = false,
            _ => {}
        }
        match self.choice {
            Choice::Main if !main => Source::NoMain,
            Choice::Main => Source::Main,
            Choice::Detached if !detached => Source::NoDetached,
            Choice::Detached => Source::Detached,
            Choice::Follow if self.last_detached => Source::Detached,
            Choice::Follow if main => Source::Main,
            Choice::Follow => Source::Browse,
        }
    }
}

impl Session {
    pub(super) fn close_mirror(&mut self) {
        self.mirror = false;
        self.routing.clear_reference();
        self.preview = None;
        self.mirror_cache = None;
    }
}

#[test]
fn follow_keeps_focus_when_preview_activates_and_recovers_on_close() {
    let mut r = Routing::default();
    assert_eq!(r.resolve(true, true, true, false), Source::Main);
    assert_eq!(r.resolve(true, true, false, true), Source::Detached);
    assert_eq!(r.resolve(true, true, false, false), Source::Detached);
    assert_eq!(r.resolve(true, false, false, false), Source::Main);
    assert_eq!(r.resolve(false, true, true, false), Source::Detached);
    assert_eq!(r.resolve(false, false, true, false), Source::Browse);
}

#[test]
fn pinned_preview_waits_without_exposing_a_different_source() {
    let mut session = Session::default();
    session.mirror = true;
    session.routing.choice = Choice::Main;
    assert_eq!(
        session.routing.resolve(true, true, false, true),
        Source::Main
    );
    assert_eq!(
        session.routing.resolve(false, true, false, true),
        Source::NoMain
    );
    session.routing.choice = Choice::Detached;
    assert_eq!(
        session.routing.resolve(true, false, true, false),
        Source::NoDetached
    );
    assert_eq!(
        session.routing.resolve(true, true, true, false),
        Source::Detached
    );
    session.preview = Some(Box::default());
    session.mirror_cache = Some(Box::default());
    session.close_mirror();
    assert!(!session.mirror && session.preview.is_none() && session.mirror_cache.is_none());
    assert_eq!(session.routing.choice, Choice::Detached);
}

#[test]
fn locked_browse_preserves_pixels_generation_and_exposure_then_releases() {
    let mut r = Routing::default();
    let pixels = Arc::new(image::RgbaImage::new(4, 3));
    let weak = Arc::downgrade(&pixels);
    drop(r.frame(|| Some(Frame::Browse(pixels.clone(), 42, -0.75))));
    assert_eq!(Arc::strong_count(&pixels), 1);
    r.toggle();
    drop(pixels);
    let Some(Frame::Browse(still, generation, ev)) =
        r.frame(|| panic!("locked preview fetched another photo"))
    else {
        panic!()
    };
    assert!(std::sync::Weak::ptr_eq(&weak, &Arc::downgrade(&still)));
    assert_eq!((generation, ev), (42, -0.75));
    drop(still);
    r.toggle();
    assert!(weak.upgrade().is_none());
    assert!(r.frame(|| None).is_none());
}

#[test]
fn locked_editor_survives_source_close_but_not_preview_close() {
    let mut session = Session::default();
    let image = Arc::new(egui::ColorImage::new([2, 2], C::BLACK));
    let weak = Arc::downgrade(&image);
    drop(
        session
            .routing
            .frame(|| Some(Frame::Develop(image.clone()))),
    );
    session.routing.toggle();
    drop(image);
    assert!(matches!(
        session.routing.frame(|| None),
        Some(Frame::Develop(_))
    ));
    session.close_mirror();
    assert!(weak.upgrade().is_none());
    session.routing.toggle();
    assert!(!session.routing.locked());
}

#[test]
fn unavailable_or_expired_frame_cannot_lock_another_photo() {
    let mut r = Routing::default();
    drop(r.frame(|| Some(Frame::Browse(Arc::new(image::RgbaImage::new(1, 1)), 2, 0.))));
    r.toggle();
    assert!(!r.locked());
    let image = Arc::new(egui::ColorImage::new([1, 1], C::RED));
    drop(r.frame(|| Some(Frame::Develop(image.clone()))));
    drop(r.frame(|| None));
    r.toggle();
    assert!(!r.locked());
}
