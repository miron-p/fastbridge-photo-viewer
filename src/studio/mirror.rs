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

#[derive(Default)]
pub(super) struct Routing {
    choice: Choice,
    last_detached: bool,
}

impl Routing {
    pub(super) fn menu(&mut self, ui: &mut egui::Ui, open: &mut bool) {
        ui.menu_button("Preview source", |ui| {
            for choice in [Choice::Follow, Choice::Main, Choice::Detached] {
                if ui
                    .selectable_label(self.choice == choice, choice.label())
                    .clicked()
                {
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
