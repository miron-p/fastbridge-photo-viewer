use super::*;
use crate::{catalog, deliver::tests::Lab, desk};

#[test]
fn same_source_renders_selected_edits_in_order() {
    // Exercise the real version store without touching the application profile.
    const CHILD: &str = "FASTBRIDGE_PDF_VERSION_CHILD";
    let lab = Lab::new();
    if std::env::var_os(CHILD).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "deliver::web::pdf_tests::same_source_renders_selected_edits_in_order",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("GRAINSTRIDE_DATA_HOME", &lab.0)
            .env("GRAINSTRIDE_CACHE_HOME", &lab.0)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success() && log.contains("CHECKED_PDF_SLOTS"),
            "{log} {}",
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    }
    let file = lab.0.join("original.png");
    image::RgbImage::from_pixel(40, 40, image::Rgb([110; 3]))
        .save(&file)
        .unwrap();
    let meta = fs::metadata(&file).unwrap();
    let stamp = (
        meta.len(),
        meta.modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    );
    let key = format!("snapshot08/{:?}/{stamp:?}", catalog::key(&file));
    let recipe = |exposure| develop::Recipe {
        exposure,
        ..Default::default()
    };
    let copies = BTreeMap::from([("Bright", recipe(2.)), ("Dark", recipe(-2.))]);
    desk::put(&desk::db().unwrap(), &key, &copies).unwrap();
    let mut w = Workspace::default();
    views::apply(&mut w, 1, "");
    w.view.prefs.rows = 1;
    w.view.prefs.cols = 2;
    w.view.prefs.numbers = false;
    let prefs = w.view.output(&Default::default()).unwrap();
    w.project.include(vec![file], false);
    let mut project = std::mem::take(&mut w.project);
    let choices = develop::versions::delivery_choices(&project.items[0].path).unwrap();
    let mut edits = Vec::new();
    for (name, recipe, id) in choices {
        let choice = Some((name, copy_hash(&recipe).unwrap(), id));
        let index = project.items.len() - 1;
        project.choose(index, choice.clone(), true).unwrap();
        assert!(project.choose(index, choice.clone(), true).is_err());
        edits.push(choice);
    }
    project.items.swap(0, 2); // Dark, bright, working edit on the second page.
    let mut items = project.items.clone();
    let path = lab.0.join("variants.pdf");
    render_pdf(&prefs, &path, &items, &Default::default(), |_| Ok(())).unwrap();
    let bytes = fs::read(path).unwrap();
    let mut tail = bytes.as_slice();
    let mut samples = Vec::new();
    for _ in 0..2 {
        let start = tail.windows(3).position(|s| s == [255, 216, 255]).unwrap();
        tail = &tail[start..];
        let end = tail.windows(2).position(|s| s == [255, 217]).unwrap() + 2;
        let page = image::load_from_memory(&tail[..end]).unwrap().into_rgb8();
        for x in [page.width() / 4, page.width() * 3 / 4] {
            samples.push(page.get_pixel(x, page.height() / 2).0[0]);
        }
        tail = &tail[end..];
    }
    assert!(
        samples[0] + 10 < samples[2] && samples[2] + 10 < samples[1],
        "{samples:?}"
    );
    items[1].copy_hash = Some(0);
    let stale = lab.0.join("stale.pdf");
    let error = render_pdf(&prefs, &stale, &items, &Default::default(), |_| Ok(())).unwrap_err();
    assert!(error.contains("Photo 2"), "{error}");
    assert!(!stale.exists());
    views::apply(&mut w, 3, "");
    let dir = lab.0.join("proof");
    fs::create_dir(&dir).unwrap();
    project.web.id = "a".repeat(32);
    let view = w.view;
    let publish = |p: &Project| build(p, &dir, &Default::default(), &AtomicUsize::default(), view);
    let first = publish(&project).unwrap();
    let dark = first.site.photos["P0003"].preview;
    let bright = first.site.photos["P0002"].preview;
    assert_ne!(dark, bright);
    let html = fs::read_to_string(dir.join("index.html")).unwrap();
    for private in ["Dark", "Bright", "original.png"] {
        assert!(!html.contains(private));
    }
    project.web.sites.push(first.site);
    let payload =
        json!({"project":project.web.id,"revision":1,"picks":{"P0002":"Selected"}}).to_string();
    let reply_file = lab.0.join("choices.json");
    fs::write(&reply_file, &payload).unwrap();
    let review = ReplyReview::new(&project, project.web.import(&reply_file).unwrap());
    assert!(project.web.picks.is_empty());
    assert_eq!(review.apply(&mut project).unwrap(), 1);

    // Paste the same reply through the actual dialog and explicitly approve it.
    w.project = project.clone();
    w.project.web.picks.clear();
    w.reply_paste = Some(std::time::Instant::now());
    let ctx = egui::Context::default();
    let frame = |w: &mut Workspace, events: Vec<egui::Event>| {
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
                w.show_reply_review(ctx);
            },
        )
    };
    frame(&mut w, vec![egui::Event::Paste(payload)]);
    assert!(w.reply_review.is_some() && w.project.web.picks.is_empty());
    frame(&mut w, vec![]);
    let out = frame(&mut w, vec![]);
    let pos = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Merge selected" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(&mut w, vec![egui::Event::PointerMoved(pos), button(true)]);
    frame(&mut w, vec![button(false)]);
    assert!(w.dirty && w.reply_review.is_none());
    assert_eq!(w.project.web.picks, project.web.picks);
    project.items.reverse();
    project.include(vec![project.items[0].path.clone()], true);
    let save = lab.0.join("session.fbdelivery");
    project.save(&save, None).unwrap();
    let (mut project, _) = Project::load(&save).unwrap();
    assert_eq!(project.items.len(), 3);
    assert_eq!(project.web.picked(project.items[1].id), Some("Selected"));
    let chosen = project.workflow_rows(true);
    assert_eq!(chosen.items.len(), 1);
    assert_eq!(chosen.workflow_source().unwrap(), recipe(2.));
    assert_eq!(chosen.workflow_copies()[0].as_ref().unwrap().0, "Bright");
    let slots = project.workflow_rows(false).workflow_copies();
    assert!(slots[0].is_none());
    assert_eq!(slots[1].as_ref().unwrap().0, "Bright");
    assert_eq!(slots[2].as_ref().unwrap().0, "Dark");
    assert!(
        project
            .choose(1, Some(("New".into(), 12, "a".repeat(32))), false)
            .is_err()
    );
    let mut updated = copies;
    updated.insert("Dark", recipe(-1.));
    desk::put(&desk::db().unwrap(), &key, &updated).unwrap();
    assert!(publish(&project).is_err());
    let mut dark_edit = edits.pop().unwrap().unwrap();
    dark_edit.1 = copy_hash(&recipe(-1.)).unwrap();
    project.choose(2, Some(dark_edit), false).unwrap();
    let second = publish(&project).unwrap();
    assert_eq!(second.reused, 2);
    assert_eq!(bright, second.site.photos["P0002"].preview);
    assert_ne!(dark, second.site.photos["P0003"].preview);
    println!("CHECKED_PDF_SLOTS");
}

#[test]
fn develop_copy_to_workflow_proof_preserves_local_pixels() {
    const CHILD: &str = "FASTBRIDGE_TEST_DEVELOP_SITE";
    let lab = Lab::new();
    if std::env::var_os(CHILD).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "deliver::web::pdf_tests::develop_copy_to_workflow_proof_preserves_local_pixels",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("GRAINSTRIDE_DATA_HOME", &lab.0)
            .env("GRAINSTRIDE_CACHE_HOME", &lab.0)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success() && log.contains("CHECKED_COPY_SITE"),
            "{log} {}",
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    }
    let root = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").unwrap());
    let path = root.join("working.png");
    let portrait = root.join("portrait.png");
    let dir = root.join("site");
    fs::create_dir(&dir).unwrap();
    image::RgbImage::from_pixel(320, 160, image::Rgb([90; 3]))
        .save(&path)
        .unwrap();
    image::RgbImage::from_pixel(96, 192, image::Rgb([140; 3]))
        .save(&portrait)
        .unwrap();
    let originals = [&path, &portrait].map(|p| fs::read(p).unwrap());
    let ctx = egui::Context::default();
    let mut editor = develop::Editor::new(
        path.clone(),
        ctx.clone(),
        None,
        vec![],
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let settle = |e: &mut develop::Editor| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !e.settled_for_test() {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(920., 550.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    assert!(!e.tick(ctx));
                },
            );
            assert!(std::time::Instant::now() < until, "{}", e.status);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    settle(&mut editor);
    editor.start_window_smoke();
    editor.named.window_request = None;
    editor.recipe.crop = [0.25, 0., 0.25, 0.];
    crate::advanced::proof_test_mask(&mut editor.recipe.advanced);
    settle(&mut editor);
    let expected = editor.recipe.clone();
    assert_eq!(editor.pending_working_edits(), 0);
    let (label, check, saved) = editor.commit_output_copy().unwrap();
    assert!(saved == expected && editor.recipe == editor.initial);
    assert_eq!(label, "Light");
    let mut flow = crate::output::Dialog::default();
    flow.open_browser(&Default::default());
    flow.set_project_copies(vec![Some((label, Some(check))), None]);
    let paths = [path.clone(), portrait.clone()];
    let draft = flow.proof_test_draft(&paths, &dir, saved).unwrap();
    let mut w = Workspace::default();
    w.accept_site(draft, &ctx).unwrap();
    assert!(w.project.items[0].current(1600).unwrap().1 == expected);
    assert!(w.project.items[1].version.is_none());
    // A project save/reopen must not silently approve a new file under
    // the same name, even if its length and modification time match.
    w.project.web.id = "b".repeat(32);
    let project_file = root.join("handoff.fbdelivery");
    w.project.save(&project_file, None).unwrap();
    w.project = Project::load(&project_file).unwrap().0;
    let held = root.join("held.png");
    let modified = fs::metadata(&portrait).unwrap().modified().unwrap();
    fs::rename(&portrait, &held).unwrap();
    fs::copy(&held, &portrait).unwrap();
    fs::File::options()
        .write(true)
        .open(&portrait)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let error = prepare(
        &w.project,
        &dir,
        &Default::default(),
        &AtomicUsize::default(),
        w.view,
        w.workflow_folder_id,
    )
    .err()
    .expect("replacement should invalidate the dry run");
    assert!(
        error.contains("portrait.png") && error.contains("dry run"),
        "{error}"
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_file(&portrait).unwrap();
    fs::rename(&held, &portrait).unwrap();
    let staged = prepare(
        &w.project,
        &dir,
        &Default::default(),
        &AtomicUsize::default(),
        w.view,
        w.workflow_folder_id,
    )
    .unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let report = staged
        .install(&w.project, &Default::default(), &AtomicUsize::default())
        .unwrap();
    let view = |key: &str| {
        image::open(dir.join(&report.site.photos[key].filenames(key)[1]))
            .unwrap()
            .into_rgb8()
    };
    let copy = view("P0001");
    assert_eq!(copy.dimensions(), (160, 160));
    assert_eq!(view("P0002").dimensions(), (96, 192));
    let center = copy.get_pixel(80, 80).0[0];
    let edge = copy.get_pixel(6, 6).0[0];
    assert!(
        center.abs_diff(edge) > 12,
        "mask missing: {center} / {edge}"
    );
    let html = fs::read_to_string(dir.join("index.html")).unwrap();
    assert!(!html.contains("working.png") && !html.contains("Light"));
    assert_eq!(originals, [&path, &portrait].map(|p| fs::read(p).unwrap()));
    assert!(develop::saved_recipe(&path).unwrap() == develop::Recipe::default());
    println!("CHECKED_COPY_SITE");
}
