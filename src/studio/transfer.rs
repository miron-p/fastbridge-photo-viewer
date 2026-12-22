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
    to.single_paste = Some(develop::batch::Transfer::new(
        &from.recipe,
        Some(from.file.clone()),
    ));
}

#[test]
#[ignore = "Use an isolated profile and the public camera samples"]
fn both_directions_preserve_clipboards_and_freeze_source() {
    if std::env::var_os("GRAINSTRIDE_DATA_HOME").is_none() {
        return;
    }
    let ctx = egui::Context::default();
    let make = |file: &str| {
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
        editor.copied = Some(develop::Recipe {
            exposure: 2.,
            ..Default::default()
        });
        editor
    };
    let mut main = make("samples/Nikon D40X.NEF");
    let mut detached = make("samples/Canon EOS 350D.CR2");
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
