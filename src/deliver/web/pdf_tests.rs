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
