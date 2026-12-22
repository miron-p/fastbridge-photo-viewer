//! Drive the real import report and dry run on a compact logical display.
use super::*;
use egui::{Context, Event, FullOutput, Rect};
use std::time::Instant;

fn frame(ctx: &Context, scale: f32, events: Vec<Event>, draw: impl FnMut(&Context)) -> FullOutput {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1350., 720.) / scale,
        )),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    ctx.run(raw, draw)
}

fn click(label: &str, mut draw: impl FnMut(Vec<Event>) -> FullOutput) {
    for _ in 0..4 {
        draw(vec![]);
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    let pos = loop {
        let output = draw(vec![]);
        if let Some(pos) = output.shapes.iter().find_map(|s| {
            let egui::Shape::Text(t) = &s.shape else {
                return None;
            };
            if !t.galley.text().starts_with(label) {
                return None;
            }
            let rect = Rect::from_min_size(t.pos, t.galley.size());
            assert!(
                s.clip_rect.contains(rect.center()),
                "{label} clipped {rect:?}"
            );
            assert!(
                rect.left() >= 0.
                    && rect.right() <= 1350. / output.pixels_per_point
                    && rect.top() >= 0.
                    && rect.bottom() <= 720. / output.pixels_per_point,
                "{label}: {rect:?}"
            );
            Some(rect.center())
        }) {
            break pos;
        }
        assert!(Instant::now() < deadline, "Missing {label}");
        thread::sleep(Duration::from_millis(10));
    };
    draw(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(vec![Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
}

#[test]
fn retry_missing_workflow_after_card_removal_and_disconnect_before_run() {
    const CHILD: &str = "FASTBRIDGE_IMPORT_RECOVERY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = workspace();
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ingest::handoff::retry_missing_workflow_after_card_removal_and_disconnect_before_run", "--nocapture"])
            .env(CHILD,"1").env("GRAINSTRIDE_DATA_HOME",&home)
            .env("GRAINSTRIDE_CACHE_HOME",&home).output().unwrap();
        let stdout = String::from_utf8_lossy(&process.stdout);
        assert!(
            process.status.success() && stdout.contains("RECONNECTED_AND_EXPORTED"),
            "{stdout} {}",
            String::from_utf8_lossy(&process.stderr)
        );
        fs::remove_dir_all(home).unwrap();
        return;
    }
    for scale in [1., 1.25, 1.5] {
        run_handoff(scale);
    }
    println!("RECONNECTED_AND_EXPORTED");
}

fn workspace() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "fb-handoff-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    dir
}

fn run_handoff(scale: f32) {
    let dir = workspace();
    let mut import = Dialog::default();
    let settings = Settings {
        root: dir.join("card"),
        destination: dir.join("primary"),
        backup: dir.join("backup"),
        ..Default::default()
    };
    for d in [&settings.root, &settings.destination, &settings.backup] {
        fs::create_dir(d).unwrap();
    }
    for (name, w, h) in [("portrait.jpg", 32, 48), ("landscape.jpg", 50, 32)] {
        image::RgbImage::new(w, h)
            .save(settings.root.join(name))
            .unwrap();
    }
    let files = scan(&settings, &Work::default()).unwrap();
    // The compact import tabs must retain the user's chosen subset.
    let ctx = Context::default();
    import.visible = true;
    import.settings = settings.clone();
    import.files = files.clone();
    import.sheet.sort(&import.files, &import.settings);
    let mut draw = |events| frame(&ctx, scale, events, |ctx| import.ui(ctx));
    click("Select none", &mut draw);
    click("Source & destinations", &mut draw);
    assert!(import.setup_page && import.files.iter().all(|f| !f.selected));
    let mut draw = |events| frame(&ctx, scale, events, |ctx| import.ui(ctx));
    click("Choose files", &mut draw);
    click("Contact sheet", &mut draw);
    assert!(!import.setup_page && import.sheet.enabled && import.files.iter().all(|f| !f.selected));
    click("Select all", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    assert!(import.files.iter().all(|f| f.selected));
    let report = transfer(&settings, import.files.clone(), &Work::default()).unwrap();
    assert!(report.ready_for_review());
    let expected: Vec<_> = report.workflow_photos().cloned().collect();
    for r in &report.receipts {
        assert_eq!(r.copies.len(), 2);
        for (path, _) in &r.copies {
            assert!(equal(path, &r.entry.src, &Work::default()).unwrap());
        }
    }
    fs::rename(&settings.root, dir.join("ejected")).unwrap();
    import.visible = true;
    import.settings = settings;
    import.auto_review = true;
    let missing = format!(
        "missing-{}",
        dir.file_name()
            .unwrap()
            .to_string_lossy()
            .rsplit('-')
            .next()
            .unwrap()
    );
    import.workflow_preset = Some(missing.clone());
    import.run("Copying and verifying", move |_| {
        Ok(Outcome::Report(report))
    });
    let ctx = Context::default();
    let mut output = crate::output::Dialog::default();
    let defaults = crate::output::Defaults::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while import.job.is_some() {
        frame(&ctx, scale, vec![], |ctx| import.ui(ctx));
        assert!(Instant::now() < deadline);
    }
    assert_eq!(ctx.pixels_per_point(), scale);
    assert!(import.workflow_requested);
    assert!(import.take_review(&mut output, &defaults).is_none());
    assert!(
        import.status.contains("no longer available"),
        "{}",
        import.status
    );
    assert!(!output.retained() && !import.workflow_requested && import.report.is_some());
    let mut report_frame = |events| frame(&ctx, scale, events, |ctx| import.ui(ctx));
    click(&format!("Saved: {missing}"), &mut report_frame);
    click("Default export", &mut report_frame);
    click("Dry run imported photos", &mut report_frame);
    assert!(import.workflow_preset.is_none() && import.workflow_requested);
    let (active, others, recipe) = import.take_review(&mut output, &defaults).unwrap();
    assert_eq!(active, expected[0]);
    assert_eq!(others, expected[1..]);
    let org = crate::organize::Organizer::isolated(ctx.clone());
    let allow_run = std::cell::Cell::new(false);
    let running = std::cell::Cell::new(false);
    let mut workflow = |events| {
        frame(&ctx, scale, events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                output.workflow_workspace(
                    ui,
                    &active,
                    &others,
                    recipe.clone(),
                    &mut String::new(),
                    &org,
                );
            });
            running.set(output.busy());
            assert!(allow_run.get() || !running.get());
        })
    };
    let offline = dir.join("disconnected");
    let mut removed = false;
    click("Run workflow", |events| {
        if !events.is_empty() && !removed {
            fs::rename(&import.settings.destination, &offline).unwrap();
            removed = true;
        }
        workflow(events)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = workflow(vec![]);
        if out.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t)
            if t.galley.text().starts_with("Destination unavailable. Reconnect"))
        }) {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!import.settings.destination.exists());
    for d in [&offline, &import.settings.backup, &dir.join("ejected")] {
        assert_eq!(fs::read_dir(d).unwrap().count(), 2);
    }
    fs::rename(&offline, &import.settings.destination).unwrap();
    click("Dry run workflow", &mut workflow);
    click("Run workflow", |events| {
        if events
            .iter()
            .any(|event| matches!(event, Event::PointerButton { pressed: false, .. }))
        {
            allow_run.set(true);
        }
        workflow(events)
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        workflow(vec![]);
        if !running.get() && fs::read_dir(&import.settings.destination).unwrap().count() == 4 {
            break;
        }
        assert!(Instant::now() < deadline, "Expected two completed exports");
        thread::sleep(Duration::from_millis(10));
    }
    for source in expected {
        let file = source.file_name().unwrap();
        let original = fs::read(dir.join("ejected").join(file)).unwrap();
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(
            fs::read(import.settings.backup.join(file)).unwrap(),
            original
        );
        let export = source.with_file_name(format!(
            "{}-edited.jpg",
            source.file_stem().unwrap().to_string_lossy()
        ));
        assert_eq!(
            image::image_dimensions(&export).unwrap(),
            image::image_dimensions(&source).unwrap()
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn partial_import_skips_automatic_review_and_rejects_replaced_backup() {
    let dir = workspace();
    let settings = Settings {
        root: dir.join("card"),
        destination: dir.join("primary"),
        backup: dir.join("backup"),
        ..Default::default()
    };
    for d in [&settings.root, &settings.destination, &settings.backup] {
        fs::create_dir(d).unwrap();
    }
    let src = settings.root.join("first.jpg");
    let other = settings.root.join("second.jpg");
    fs::write(&src, b"photo one").unwrap();
    fs::write(&other, b"photo two").unwrap();
    let mut files = scan(&settings, &Work::default()).unwrap();
    files.sort_by_key(|e| e.src.clone());
    fs::rename(&other, dir.join("unavailable")).unwrap();
    let report = transfer(&settings, files, &Work::default()).unwrap();
    assert_eq!(report.checked, 2);
    assert!(!report.ready_for_review());
    assert_eq!(report.verified_inputs().unwrap().len(), 1);
    assert_eq!(report.receipts[0].entry.src, src);
    let primary = settings.destination.join("first.jpg");
    let backup = settings.backup.join("first.jpg");
    assert_eq!(fs::read(&primary).unwrap(), b"photo one");
    assert_eq!(fs::read(&backup).unwrap(), b"photo one");

    // Plan a repair of the missing backup. Disconnect before confirmation,
    // then put a different folder at the same path.
    fs::rename(&backup, dir.join("saved.jpg")).unwrap();
    let files = scan(&settings, &Work::default()).unwrap();
    let Outcome::Report(mut review) =
        storage::review(&settings, files.clone(), &Work::default()).unwrap()
    else {
        panic!()
    };
    let plan = review.repair.take().unwrap();
    assert_eq!(plan.writes, 1);
    let roots = drive::capture(&targets(&settings).unwrap()).unwrap();
    fs::rename(&settings.backup, dir.join("offline")).unwrap();
    assert!(!settings.backup.exists());
    let path = dir
        .canonicalize()
        .unwrap()
        .join("backup")
        .join("new")
        .join("first.jpg");
    assert!(copy_parts(&roots[1], &files[0], &path, &Work::default(), None).is_err());
    assert!(!settings.backup.exists());
    fs::create_dir(&settings.backup).unwrap();
    assert!(copy_parts(&roots[1], &files[0], &path, &Work::default(), None).is_err());
    assert!(plan.confirm(&settings, &Work::default()).is_err());
    assert_eq!(fs::read_dir(&settings.backup).unwrap().count(), 0);
    assert_eq!(fs::read(&primary).unwrap(), fs::read(&src).unwrap());
    fs::remove_dir_all(dir).unwrap();
}
