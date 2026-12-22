//! One-shot reviewed settings transfers between independent Develop windows.
use super::*;
use develop::Editor;

pub(super) fn buttons(ui: &mut egui::Ui, main: &mut Editor, detached: &mut Editor) {
    let ready = main.can_transfer_settings() && detached.can_transfer_settings();
    ui.add_enabled_ui(ready, |ui| {
        if action(ui, "Sync from main…", main, detached) {
            begin(main, detached);
        } else if action(ui, "Sync to main…", detached, main) {
            begin(detached, main);
            ui.ctx()
                .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    });
}

fn action(ui: &mut egui::Ui, label: &str, from: &Editor, to: &Editor) -> bool {
    let button = ui
        .button(label)
        .on_disabled_hover_text("Wait for both photos and finish any open review, crop or export.");
    if button.hovered() {
        button
            .on_hover_text(format!(
                "Review settings from {} on {}",
                name(&from.file),
                name(&to.file)
            ))
            .clicked()
    } else {
        button.clicked()
    }
}

fn begin(from: &Editor, to: &mut Editor) {
    let mut review = develop::batch::Transfer::new(&from.recipe, Some(from.file.clone()));
    if from.named.branch.is_some() || to.named.branch.is_some() {
        review.versions = [from.named.editing_name(), to.named.editing_name()]
            .map(|v| Some(v.unwrap_or("Working edit").to_owned()));
    }
    review.watch(from);
    to.single_paste = Some(review);
}

impl Session {
    pub(crate) fn review_smoke(&mut self, main: &mut Editor, step: &mut u32) {
        if !main.settled_for_test() {
            return;
        }
        if *step == 0 {
            main.start_window_smoke();
        } else {
            let other = self.child.as_mut().expect("Second version did not open");
            if !other.settled_for_test() {
                return;
            }
            begin(other, main);
            other.recipe.exposure = -1.;
        }
        *step += 1;
    }
}

#[test]
#[ignore = "Use an isolated profile and the public camera samples"]
fn both_directions_preserve_clipboards_and_freeze_source() {
    if std::env::var_os("GRAINSTRIDE_DATA_HOME").is_none() {
        return;
    }
    let ctx = egui::Context::default();
    let mut main = sample_editor(&ctx, "samples/Nikon D40X.NEF");
    let mut detached = sample_editor(&ctx, "samples/Canon EOS 350D.CR2");
    let frame = |a: &mut Editor, b: &mut Editor, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(860., 530.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("transfer").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        buttons(ui, a, b);
                    });
                });
            },
        )
    };
    let click = |a: &mut Editor, b: &mut Editor, label: &str| {
        let out = frame(a, b, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap();
        frame(a, b, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                a,
                b,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    };
    main.recipe.exposure = 0.25;
    detached.recipe.exposure = -0.75;
    main.exporting = true;
    click(&mut main, &mut detached, "Sync to main…");
    assert!(main.single_paste.is_none());
    main.exporting = false;
    click(&mut main, &mut detached, "Sync to main…");
    detached.recipe.exposure = -1.;
    let transfer = main.single_paste.as_ref().unwrap();
    assert_eq!(transfer.origin.as_ref(), Some(&detached.file));
    assert_eq!(transfer.source.exposure, -0.75);
    assert!(!transfer.plan.active());
    click(&mut main, &mut detached, "Sync from main…");
    assert!(detached.single_paste.is_none());
    main.single_paste = None;
    click(&mut main, &mut detached, "Sync from main…");
    let transfer = detached.single_paste.as_ref().unwrap();
    assert_eq!(transfer.origin.as_ref(), Some(&main.file));
    assert_eq!(transfer.source.exposure, 0.25);
    assert_eq!(main.recipe.exposure, 0.25);
    assert_eq!(detached.recipe.exposure, -1.);
    for e in [&main, &detached] {
        assert_eq!(e.copied.as_ref().unwrap().exposure, 2.);
    }
}

#[cfg(test)]
pub(super) fn sample_editor(ctx: &egui::Context, file: &str) -> Editor {
    let mut editor = Editor::new(
        file.into(),
        ctx.clone(),
        None,
        vec![],
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    editor.texture = Some(ctx.load_texture(
        "sample",
        egui::ColorImage::new([2, 2], egui::Color32::BLACK),
        Default::default(),
    ));
    editor.dimensions = [2, 2];
    editor.source = [2, 2];
    editor.copied = Some(develop::Recipe {
        exposure: 2.,
        ..Default::default()
    });
    editor
}

#[test]
#[ignore = "Use an isolated profile and the public camera samples"]
fn compact_transfer_review_isolates_keys_and_target_history() {
    use egui::{Event, Key, Modifiers};
    if std::env::var_os("GRAINSTRIDE_DATA_HOME").is_none() {
        return;
    }
    let ctx = egui::Context::default();
    let mut source = sample_editor(&ctx, "samples/Canon EOS 350D.CR2");
    let mut target = sample_editor(&ctx, "samples/Nikon D40X.NEF");
    source.recipe.exposure = -1.;
    target.recipe.exposure = 0.25;
    target.recipe.temperature = 15.;
    let original = source.recipe.clone();
    let draft = target.recipe.clone();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.));
    let frame = |e: &mut Editor, modifiers, events| {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                modifiers,
                events,
                ..Default::default()
            },
            |ctx| assert!(!e.ui(ctx), "Review should never close Develop"),
        );
        assert!(!e.saved && !e.finishing && !e.roll.done && !e.roll.close);
        out
    };
    let key = |e: &mut Editor, key, modifiers| {
        let events = [true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                modifiers,
                pressed,
                repeat: false,
            })
            .collect();
        frame(e, modifiers, events);
    };
    let click = |e: &mut Editor, label: &str| {
        let out = frame(e, Modifiers::NONE, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        screen.contains_rect(rect) && s.clip_rect.contains(rect.center()),
                        "{label} clipped"
                    );
                    Some(rect.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        frame(e, Modifiers::NONE, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                e,
                Modifiers::NONE,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    begin(&source, &mut target);
    frame(&mut target, Modifiers::NONE, vec![]);
    key(&mut target, Key::Enter, Modifiers::NONE);
    assert!(target.single_paste.is_some());
    click(&mut target, "Light");
    assert!(target.single_paste.as_ref().unwrap().plan.active());
    key(&mut target, Key::Escape, Modifiers::NONE);
    assert!(target.single_paste.is_none() && target.recipe == draft);
    begin(&source, &mut target);
    frame(&mut target, Modifiers::NONE, vec![]);
    click(&mut target, "Light");
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_none());
    let applied = target.recipe.clone();
    assert_eq!(applied.exposure, original.exposure);
    assert_eq!(applied.temperature, draft.temperature);
    let command = Modifiers::COMMAND | Modifiers::CTRL;
    key(&mut target, Key::Z, command);
    assert!(target.recipe == draft && source.recipe == original);
    key(&mut target, Key::Y, command);
    assert!(target.recipe == applied && source.recipe == original);

    // Request a real small preview from the camera sample. Only the result can
    // approve a spatial transfer, even after toggling back to the current view.
    source.recipe.crop = [0.12, 0.1, 0.05, 0.08];
    begin(&source, &mut target);
    frame(&mut target, Modifiers::NONE, vec![]);
    click(&mut target, "Crop / geometry");
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_some() && target.recipe == applied);
    click(&mut target, "Preview result");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        frame(&mut target, Modifiers::NONE, vec![]);
        if let Some(size) = target.single_paste.as_mut().unwrap().result_size() {
            assert_eq!(size.into_iter().max(), Some(640));
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "No rendered placement preview"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut target, "Follow edits");
    source.recipe.temperature = 36.;
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    frame(&mut target, Modifiers::NONE, vec![]);
    let review = target.single_paste.as_mut().unwrap();
    assert_eq!(review.source.temperature, 36.);
    assert!(
        review.result_size().is_some(),
        "Unchecked colour invalidated a crop-only result"
    );
    source.recipe.crop = [0.08, 0.12, 0.09, 0.06];
    source.exporting = true;
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_some() && target.recipe == applied);
    source.exporting = false;
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    assert!(
        target
            .single_paste
            .as_mut()
            .unwrap()
            .result_size()
            .is_none()
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        frame(&mut target, Modifiers::NONE, vec![]);
        if target
            .single_paste
            .as_mut()
            .unwrap()
            .result_size()
            .is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "Updated placement never rendered"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut target, "Current");
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_some() && target.recipe == applied);
    click(&mut target, "Result");
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_none());
    assert_eq!(target.recipe.crop, source.recipe.crop);
    assert_eq!(target.recipe.temperature, draft.temperature);
    key(&mut target, Key::Z, command);
    assert!(target.recipe == applied);
    key(&mut target, Key::Z, command);
    assert!(target.recipe == draft);

    // A changed source stays frozen until explicitly refreshed. Revisiting
    // the same name in another editor session must not reconnect the review.
    begin(&source, &mut target);
    click(&mut target, "Light");
    source.recipe.exposure = 0.85;
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    assert_eq!(target.single_paste.as_ref().unwrap().source.exposure, -1.);
    click(&mut target, "Refresh source");
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    assert_eq!(target.single_paste.as_ref().unwrap().source.exposure, 0.85);
    assert!(target.single_paste.as_ref().unwrap().plan.active());
    click(&mut target, "Follow edits");
    let other = sample_editor(&ctx, "samples/Canon EOS 350D.CR2");
    target.single_paste.as_mut().unwrap().observe(Some(&other));
    source.recipe.exposure = 1.5;
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    assert_eq!(target.single_paste.as_ref().unwrap().source.exposure, 0.85);
    click(&mut target, "Apply settings");
    assert_eq!(target.recipe.exposure, 0.85);
    key(&mut target, Key::Z, command);
    assert!(target.recipe == draft);

    source.start_test_copy("Daylight", original.clone());
    source.texture = other.texture.clone();
    begin(&source, &mut target);
    click(&mut target, "Follow edits");
    source.finish_branch(false);
    source.start_test_copy("Daylight", draft.clone());
    source.texture = other.texture.clone();
    target.single_paste.as_mut().unwrap().observe(Some(&source));
    assert!(target.single_paste.as_ref().unwrap().source == original);
    target.single_paste.as_mut().unwrap().observe(None);
    key(&mut target, Key::Escape, Modifiers::NONE);
    assert!(target.recipe == draft && target.single_paste.is_none());

    begin(&other, &mut target);
    click(&mut target, "Follow edits");
    drop(other);
    let review = target.single_paste.as_mut().unwrap();
    let frozen = review.source.clone();
    review.observe(None);
    review.observe(Some(&source));
    assert!(review.source == frozen);
    let output = frame(&mut target, Modifiers::NONE, vec![]);
    assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Source closed or switched"))));
    key(&mut target, Key::Escape, Modifiers::NONE);
    assert!(target.recipe == draft);

    // Replacing a file after opening the editor cannot redirect an Apply.
    source.recipe.exposure = 1.25;
    begin(&source, &mut target);
    let id = target.photo_id;
    target.photo_id = source.photo_id;
    click(&mut target, "Light");
    click(&mut target, "Apply settings");
    assert!(target.single_paste.is_some() && target.recipe == draft);
    let output = frame(&mut target, Modifiers::NONE, vec![]);
    assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Destination changed"))));
    target.photo_id = id;
    key(&mut target, Key::Escape, Modifiers::NONE);
}
