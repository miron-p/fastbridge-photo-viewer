//! Session-only routing. A pinned source never reveals a different photo on close.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Choice {
    #[default]
    Follow,
    Hover,
    Main,
    Detached,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::Hover => "Follow Browse pointer",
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
    caption: String,
    choice: Choice,
    last_detached: bool,
    tools: Option<Box<Tools>>,
}

#[derive(Default)]
struct Tools {
    owner: Option<egui::Id>,
    zoom: zoom::Zoom,
    gesture: bool,
    wait_release: bool,
}

impl Routing {
    pub(super) fn follows_pointer(&self) -> bool {
        self.choice == Choice::Hover && !self.locked()
    }
    fn edit_toggle(&mut self, ui: &mut egui::Ui) -> bool {
        let mut enabled = self.tools.is_some();
        if ui.checkbox(&mut enabled, "Edit in live preview")
            .on_hover_text("Use the same adjustments and Undo history in both windows. Save or discard in Develop.")
            .changed()
        {
            self.tools = enabled.then(Box::default);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            return enabled;
        }
        false
    }

    pub(super) fn zoom_image(&mut self, ui: &mut egui::Ui, texture: &egui::TextureHandle) {
        self.lock_key(ui);
        if let Some(tools) = &mut self.tools {
            tools.zoom.image(ui, texture);
        }
    }

    pub(super) fn show_controls(
        &mut self,
        ctx: &egui::Context,
        route: Source,
        editor: Option<&mut develop::Editor>,
    ) -> bool {
        if self.locked() || editor.is_none() {
            if let Some(tools) = &mut self.tools {
                tools.gesture = false;
                tools.owner = None;
            }
            return false;
        }
        let Some(tools) = self.tools.as_mut() else {
            return false;
        };
        let editor = editor.unwrap();
        let version = editor.named.editing_name();
        let owner = egui::Id::new((route.label(), &editor.file, editor.photo_id, version));
        if tools.owner != Some(owner) {
            tools.owner = Some(owner);
            tools.gesture = false;
            tools.wait_release = true;
            tools.zoom = Default::default();
            ctx.request_repaint();
        }
        let waiting = tools.wait_release;
        tools.wait_release &= ctx.input(|i| i.pointer.any_down());
        let mut hide = false;
        let mut lock = false;
        egui::TopBottomPanel::top("shared-preview-tools").show(ctx, |ui| {
            ui.horizontal(|ui| {
                tools.zoom.toolbar(ui);
                ui.separator();
                lock = ui
                    .button("Lock")
                    .on_hover_text("Freeze this frame and pause adjustments (L)")
                    .clicked();
                hide = ui.button("Hide tools").clicked();
                let title = format!(
                    "{} · {} · {}",
                    route.label(),
                    name(&editor.file),
                    version.unwrap_or("Working edit")
                );
                ui.add(egui::Label::new(&title).truncate())
                    .on_hover_text(title);
            });
        });
        if hide || lock {
            if lock {
                self.toggle();
            } else {
                self.tools = None;
            }
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            return false;
        }
        egui::SidePanel::right("live-adjustments")
            .default_width(290.)
            .width_range(268.0..=380.)
            .show(ctx, |ui| {
                ui.push_id(owner, |ui| {
                    ui.strong("Shared adjustments");
                    ui.small("Save or discard in Develop.");
                    if !waiting {
                        editor.shared_adjustments(ui, &mut tools.gesture);
                    }
                });
            });
        true
    }

    pub(super) fn clear_reference(&mut self) {
        self.frozen = None;
        self.shown = None;
        self.caption.clear();
    }
    pub(super) fn frame(&mut self, live: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        if let Some(frame) = &self.frozen {
            return Some(frame.clone());
        }
        let current = live();
        self.shown = current.as_ref().map(Frame::weak);
        current
    }
    // Keep the label of the displayed pixels when focus moves or the editor closes.
    pub(super) fn caption(
        &mut self,
        route: Source,
        path: Option<&Path>,
        pointer: Option<&str>,
    ) -> String {
        if self.locked() {
            return format!("Locked reference · {}", self.caption);
        }
        self.caption = if let Some(title) = pointer {
            title.to_owned()
        } else if let Some(path) = path {
            format!("{} · {}", name(path), route.label())
        } else {
            route.label().to_owned()
        };
        if pointer.is_some() && self.shown.is_some() {
            format!("{}  (middle-click thumbnail to lock)", self.caption)
        } else {
            self.caption.clone()
        }
    }

    pub(super) fn locked(&self) -> bool {
        self.frozen.is_some()
    }
    pub(super) fn lock_pointer(&mut self) {
        if self.follows_pointer() && matches!(self.shown, Some(Shown::Browse(..))) {
            self.toggle();
        }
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
    fn lock_key(&mut self, ui: &mut egui::Ui) {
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
    }
    pub(super) fn shortcuts(&mut self, ui: &mut egui::Ui) {
        self.lock_key(ui);
        ui.interact(
            ui.max_rect(),
            ui.id().with("preview-lock"),
            egui::Sense::click(),
        )
        .context_menu(|ui| {
            self.lock_button(ui);
            self.edit_toggle(ui);
        });
    }

    pub(super) fn menu(&mut self, ui: &mut egui::Ui, open: &mut bool) {
        ui.menu_button("Preview source", |ui| {
            self.lock_button(ui);
            if self.edit_toggle(ui) {
                *open = true;
            }
            ui.separator();
            for choice in [
                Choice::Follow,
                Choice::Hover,
                Choice::Main,
                Choice::Detached,
            ] {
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
            ui.small("Pointer previews Browse thumbnails without selecting them.");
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
            Choice::Hover if main => Source::Main,
            Choice::Hover => Source::Browse,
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
    // eframe 0.31 does not forward screenshot requests from immediate viewports.
    // Render the same controls on the capture surface for the separate layout check.
    pub(crate) fn capture_shared_layout(
        &mut self,
        ctx: &egui::Context,
        editor: &mut develop::Editor,
    ) {
        self.routing.tools.get_or_insert_with(Default::default);
        let source = editor.mirror_source().expect("Develop frame");
        self.routing.show_controls(ctx, Source::Main, Some(editor));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(C::BLACK))
            .show(ctx, |ui| {
                let t = self
                    .mirror_cache
                    .get_or_insert_with(Default::default)
                    .image(ctx, &source);
                self.routing.zoom_image(ui, &t);
            });
    }

    pub(crate) fn open_shared_test(&mut self) {
        self.mirror = true;
        self.routing.tools = Some(Box::default());
    }

    pub(super) fn close_mirror(&mut self) {
        self.mirror = false;
        self.hover = None;
        self.routing.clear_reference();
        self.routing.tools = None;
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
    let pointer = r.caption(
        Source::Browse,
        Some(Path::new("other.jpg")),
        Some("Pointer - second.jpg"),
    );
    assert!(pointer.contains("middle-click"));
    assert_eq!(Arc::strong_count(&pixels), 1);
    r.toggle();
    drop(pixels);
    assert_eq!(
        r.caption(Source::Main, Some(Path::new("other.jpg")), None),
        "Locked reference · Pointer - second.jpg"
    );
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
    assert_eq!(
        r.caption(Source::Main, Some(Path::new("other.jpg")), None),
        "other.jpg · Main Develop"
    );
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

#[test]
#[ignore = "Use an isolated profile and the public camera samples"]
fn shared_view_gesture_is_one_edit_and_owner_switch_is_safe() {
    if std::env::var_os("GRAINSTRIDE_DATA_HOME").is_none() {
        return;
    }
    let ctx = egui::Context::default();
    let mut a = super::transfer::sample_editor(&ctx, "samples/Nikon D40X.NEF");
    let mut b = super::transfer::sample_editor(&ctx, "samples/Canon EOS 350D.CR2");
    let mut routing = Routing {
        tools: Some(Box::default()),
        ..Default::default()
    };
    let frame = |r: &mut Routing, e: &mut develop::Editor, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760., 460.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                r.show_controls(ctx, Source::Main, Some(e));
                egui::CentralPanel::default().show(ctx, |_| {});
            },
        )
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let find = |out: egui::FullOutput, label: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    };
    // Switching versions rebuilds the display texture from the decoded frame.
    // Wait for that frame instead of keeping the toolbar fixture's placeholder.
    a.texture = None;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while a.mirror_source().is_none() {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760., 460.),
                )),
                ..Default::default()
            },
            |ctx| {
                assert!(!a.tick(ctx));
            },
        );
        assert!(std::time::Instant::now() < until, "{}", a.status);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    a.recipe.exposure = 0.427;
    let old = a.recipe.clone();
    let other = b.recipe.clone();
    for _ in 0..5 {
        frame(&mut routing, &mut a, vec![]);
    }
    assert!(a.recipe == old && a.state.undo.is_empty());
    let label = find(frame(&mut routing, &mut a, vec![]), "Exposure");
    let start = label + egui::vec2(128., 0.);
    frame(&mut routing, &mut a, vec![egui::Event::PointerMoved(start)]);
    frame(&mut routing, &mut a, vec![button(start, true)]);
    for dx in [15., 24., 32., 40.] {
        frame(
            &mut routing,
            &mut a,
            vec![egui::Event::PointerMoved(start + egui::vec2(dx, 0.))],
        );
    }
    let end = start + egui::vec2(40., 0.);
    frame(&mut routing, &mut a, vec![button(end, false)]);
    assert_ne!(a.recipe.exposure, old.exposure);
    assert_eq!(a.state.undo.len(), 1);
    let edited = a.recipe.clone();
    // Undo in the original window and redo in the linked viewport.
    a.state.step(&mut a.recipe, false);
    assert!(a.recipe == old);
    let redo = find(frame(&mut routing, &mut a, vec![]), "Redo");
    frame(&mut routing, &mut a, vec![egui::Event::PointerMoved(redo)]);
    frame(&mut routing, &mut a, vec![button(redo, true)]);
    frame(&mut routing, &mut a, vec![button(redo, false)]);
    assert!(a.recipe == edited && a.state.undo.len() == 1);
    let owner = routing.tools.as_ref().unwrap().owner;
    a.start_test_copy("Proof", other.clone());
    for _ in 0..4 {
        frame(&mut routing, &mut a, vec![]);
    }
    assert_ne!(routing.tools.as_ref().unwrap().owner, owner);
    assert!(a.recipe == other && a.state.undo.is_empty());
    let exposure = find(frame(&mut routing, &mut a, vec![]), "Exposure");
    let point = exposure + egui::vec2(144., 0.);
    frame(&mut routing, &mut a, vec![egui::Event::PointerMoved(point)]);
    frame(&mut routing, &mut a, vec![button(point, true)]);
    frame(&mut routing, &mut a, vec![button(point, false)]);
    assert_ne!(a.recipe.exposure, other.exposure);
    assert_eq!(a.state.undo.len(), 1);
    a.finish_branch(false);
    for _ in 0..4 {
        frame(&mut routing, &mut a, vec![]);
    }
    assert_eq!(routing.tools.as_ref().unwrap().owner, owner);
    assert!(a.recipe == edited && a.state.undo.len() == 1);
    frame(&mut routing, &mut a, vec![egui::Event::PointerMoved(start)]);
    frame(&mut routing, &mut a, vec![button(start, true)]);
    frame(&mut routing, &mut b, vec![egui::Event::PointerMoved(end)]);
    frame(&mut routing, &mut b, vec![button(end, false)]);
    frame(&mut routing, &mut b, vec![]);
    assert!(b.recipe == other && b.state.undo.is_empty());
    routing.frozen = Some(Frame::Develop(Arc::new(egui::ColorImage::new(
        [2, 2],
        C::BLACK,
    ))));
    let out = frame(&mut routing, &mut b, vec![]);
    assert!(
        !out.shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Exposure"))
    );
}

#[test]
fn pointer_mode_bypasses_detached_editor_and_pauses_when_locked() {
    let mut r = Routing {
        choice: Choice::Hover,
        ..Default::default()
    };
    assert!(r.follows_pointer());
    assert_eq!(r.resolve(false, true, false, true), Source::Browse);
    assert_eq!(r.resolve(true, true, false, true), Source::Main);
    let img = Arc::new(image::RgbaImage::new(10, 10));
    r.frame(|| Some(Frame::Browse(img.clone(), 42, 0.)));
    r.lock_pointer();
    assert!(!r.follows_pointer());
    assert!(matches!(
        r.frame(|| unreachable!()),
        Some(Frame::Browse(_, 42, _))
    ));
    r.toggle();
    assert!(r.follows_pointer());
}

#[test]
fn middle_press_on_hovered_thumbnail_holds_preview_after_pointer_exit() {
    let ctx = egui::Context::default();
    let mut session = Session::default();
    session.mirror = true;
    session.routing.choice = Choice::Hover;
    let path = Path::new("second.jpg");
    let img = Arc::new(image::RgbaImage::new(25, 30));
    let pos = egui::pos2(32., 32.);
    let paint = |session: &mut Session, events| {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(egui::vec2(128., 96.), egui::Sense::click());
                    session.pointer_tile(&response, path);
                });
            },
        );
    };
    paint(&mut session, vec![]);
    paint(&mut session, vec![egui::Event::PointerMoved(pos)]);
    session.hover.as_mut().unwrap().ready = Some(Some(img.clone()));
    session
        .routing
        .frame(|| Some(Frame::Browse(img.clone(), 42, 0.)));
    paint(
        &mut session,
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: Default::default(),
        }],
    );
    paint(&mut session, vec![egui::Event::PointerGone]);
    assert!(
        matches!(session.routing.frame(|| None), Some(Frame::Browse(frame,42,_)) if Arc::ptr_eq(&frame,&img))
    );
}

#[test]
fn preview_source_menu_routes_and_unlocks_on_small_screens() {
    for scale in [1.25, 1.5] {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1366., 768.) / scale);
        let mut r = Routing::default();
        let mut open = false;
        let mut click = |r: &mut Routing, label: &str| {
            let mut draw = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("test-menu").show(ctx, |ui| {
                            egui::menu::bar(ui, |ui| r.menu(ui, &mut open));
                        });
                    },
                )
            };
            for _ in 0..4 {
                draw(vec![]);
            }
            let out = draw(vec![]);
            let pos = out
                .shapes
                .iter()
                .find_map(|s| {
                    let egui::Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    if t.galley.text() != label {
                        return None;
                    }
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        screen.contains_rect(rect) && s.clip_rect.contains_rect(rect),
                        "{label} clipped"
                    );
                    Some(rect.center())
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            draw(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(vec![egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }]);
            }
        };
        let image = Arc::new(image::RgbaImage::new(4, 3));
        r.frame(|| Some(Frame::Browse(image.clone(), 1, 0.)));
        click(&mut r, "Preview source");
        click(&mut r, "Lock reference photo");
        assert!(r.locked());
        for choice in [
            Choice::Detached,
            Choice::Main,
            Choice::Hover,
            Choice::Follow,
        ] {
            click(&mut r, "Preview source");
            click(&mut r, choice.label());
            assert_eq!(r.choice, choice);
            assert!(!r.locked());
        }
        assert!(open);
    }
}
