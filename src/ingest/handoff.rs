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

#[track_caller]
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
fn two_imports_and_two_exports_share_one_session() {
    let root = workspace();
    let ctx = Context::default();
    let mut output = crate::output::Dialog::default();
    output.poll_background(&ctx);
    let mut imports = Vec::new();
    for branch in ["a", "b"] {
        let mut job = Dialog::default();
        job.visible = true;
        let s = Settings {
            root: root.join(format!("card-{branch}")),
            destination: root.join(format!("copy-{branch}")),
            ..Default::default()
        };
        let export = root.join(format!("web-{branch}"));
        for dir in [&s.root, &s.destination, &export] {
            fs::create_dir(dir).unwrap();
        }
        let source = s.root.join("image.jpg");
        image::RgbImage::new(72, 48).save(&source).unwrap();
        let files = scan(&s, &Work::default()).unwrap();
        job.settings = s.clone();
        job.run("Copying and verifying", move |work| {
            transfer(&s, files, &work).map(Outcome::Report)
        });
        assert!(job.detach_ready());
        job.detach();
        imports.push(job);
        crate::output::enqueue_sample_export(&ctx, source, export);
    }
    output.poll_background(&ctx);
    assert_eq!(output.rows().len(), 2);
    assert!(!output.visible() && !output.busy());
    let deadline = Instant::now() + Duration::from_secs(15);
    while imports.iter().any(Dialog::running) || output.rows().iter().any(|(_, r)| !r.finished) {
        for job in &mut imports {
            job.poll_background(&ctx);
        }
        output.poll_background(&ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    for job in imports {
        assert!(!job.row().failed, "{}", job.row().detail);
        assert_eq!(
            fs::read(job.settings.destination.join("image.jpg")).unwrap(),
            fs::read(job.settings.root.join("image.jpg")).unwrap()
        );
    }
    for (_, row) in output.rows() {
        assert!(!row.failed, "{}", row.detail);
    }
    for branch in ["a", "b"] {
        assert!(root.join(format!("web-{branch}/image-proof.jpg")).is_file());
    }
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn long_import_target_keeps_filename_and_opens_full_path_on_click() {
    let ctx = Context::default();
    let path = PathBuf::from("a-long-directory-name/another-long-directory-name")
        .join("shoot")
        .join("DSC_1042.NEF");
    let mut draw = |events| {
        frame(&ctx, 1.7, events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rect = Rect::from_min_size(ui.cursor().min, egui::vec2(245., 32.));
                let mut column = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                path_preview(&mut column, "First target   ", &path, false);
            });
        })
    };
    let output = draw(vec![]);
    assert!(output.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().starts_with("First target   …")
            && t.galley.text().ends_with("DSC_1042.NEF") && !t.galley.elided
    )));
    click("First target", &mut draw);
    for _ in 0..3 {
        draw(vec![]);
    }
    let output = draw(vec![Event::PointerGone]);
    assert!(output.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text() == format!("First target   {}",path.display())
    )));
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
        repair_handoff(scale);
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

#[cfg(windows)]
#[test]
fn camera_inventory_can_be_selected_before_copying_on_a_laptop() {
    let ctx = Context::default();
    let mut import = Dialog::default();
    import.defaults.discover = false;
    import.open(false);
    import.native.sample_inventory();
    let mut draw = |events| frame(&ctx, 1.5, events, |ctx| import.ui(ctx));
    click("Select none", &mut draw);
    assert!(draw(vec![]).shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().starts_with("0 selected") && s.clip_rect.contains(t.pos))));
    click("Select all", &mut draw);
    let output = draw(vec![]);
    for label in [
        "Import 2 files",
        "Choose a destination first",
        "DSC_1234.NEF",
    ] {
        assert!(
            output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text()==label && s.clip_rect.contains(t.pos))),
            "Missing {label}"
        );
    }
    assert!(
        !import.running() && import.files.is_empty() && import.settings.root.as_os_str().is_empty()
    );
}

#[test]
fn background_import_controls_are_independent() {
    use crate::activity::Action;
    let mut import = Dialog::default();
    import.visible = true;
    let mut other = Dialog::default();
    other.visible = true;
    for dialog in [&mut import, &mut other] {
        dialog.run("Copying and verifying", |work| {
            work.total.store(10, Ordering::Relaxed);
            while work.active().is_ok() {
                thread::sleep(Duration::from_millis(5));
            }
            Err("Stopped".into())
        });
        assert!(dialog.detach_ready());
        dialog.detach();
    }
    import.control(Action::Pause);
    assert!(import.row().paused && !other.row().paused);
    import.control(Action::Resume);
    assert!(!import.row().paused);
    import.control(Action::Pause);
    import.control(Action::Stop);
    let ctx = Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while import.running() {
        import.poll_background(&ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(import.row().failed && import.row().finished);
    assert!(other.running() && other.work.active().is_ok());
    other.control(Action::Stop);
    let _ = other.job.take().unwrap().join();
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
    // Exercise the same scan, preview and transfer controls as a real import.
    let ctx = Context::default();
    import.defaults.discover = false;
    import.open(false);
    import.settings = settings.clone();
    click("Scan source", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    while import.job.is_some() {
        frame(&ctx, scale, vec![], |ctx| import.ui(ctx));
        assert!(Instant::now() < deadline);
    }
    assert_eq!(import.files.len(), 2, "{}", import.status);
    assert!(import.sheet.enabled);
    // Keep the chosen subset through the three panels and the narrow fallback.
    let mut draw = |events| frame(&ctx, scale, events, |ctx| import.ui(ctx));
    click("List", &mut draw);
    click("Select none", &mut draw);
    let output = draw(vec![]);
    let centers = ["Source", "Preview", "Destination"].map(|title| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == title && s.clip_rect.contains(t.pos) => {
                    Some(t.pos.x)
                }
                _ => None,
            })
            .expect("visible import panel")
    });
    assert!(centers[0] < centers[1] && centers[1] < centers[2]);
    // A small laptop still shows both destinations beside the selection.
    let laptop = Context::default();
    let mut compact = |events| frame(&laptop, 1.7, events, |ctx| import.ui(ctx));
    click("Contact sheet", &mut compact);
    click("Select all", &mut compact);
    click("Planned folders", &mut compact);
    click("2   Destination", &mut compact);
    let planned = compact(vec![]);
    for label in ["First copy  ·  primary", "Second copy  ·  backup"] {
        assert!(
            planned.shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == label && s.clip_rect.contains(t.pos)
            )),
            "Missing {label}"
        );
    }
    click("Select none", &mut compact);
    assert!(compact(vec![]).shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().starts_with("Select files in Preview")
    )));
    click("Options", &mut compact);
    let output = compact(vec![]);
    for title in ["Source", "Preview", "Destination", "Close"] {
        assert!(
            output.shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == title && s.clip_rect.contains(t.pos)
            )),
            "Missing {title}"
        );
    }
    assert!(import.sheet.enabled && import.files.iter().all(|f| !f.selected));
    // Shrink the available width, check the fallback and expand again.
    let narrow = Context::default();
    click("Source & destinations", |events| {
        frame(&narrow, 1.8, events, |ctx| import.ui(ctx))
    });
    assert!(import.setup_page && import.files.iter().all(|f| !f.selected));
    click("Choose files", |events| {
        frame(&narrow, 1.8, events, |ctx| import.ui(ctx))
    });
    let mut draw = |events| frame(&ctx, scale, events, |ctx| import.ui(ctx));
    click("Contact sheet", &mut draw);
    assert!(!import.setup_page && import.sheet.enabled && import.files.iter().all(|f| !f.selected));
    click("Select all", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    assert!(import.files.iter().all(|f| f.selected));
    click("Review in Workflow", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    assert!(import.auto_review);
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
    click("Import 2 files", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    assert!(
        import.job.is_some() || import.report.is_some(),
        "{}",
        import.status
    );
    let mut output = crate::output::Dialog::default();
    let defaults = crate::output::Defaults::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while import.job.is_some() {
        frame(&ctx, scale, vec![], |ctx| import.ui(ctx));
        assert!(Instant::now() < deadline);
    }
    let report = import.report.as_ref().expect("verified transfer report");
    assert!(report.ready_for_review());
    let expected: Vec<_> = report.workflow_photos().cloned().collect();
    for r in &report.receipts {
        assert_eq!(r.copies.len(), 2);
        for (path, _) in &r.copies {
            assert!(equal(path, &r.entry.src, &Work::default()).unwrap());
        }
    }
    fs::rename(&settings.root, dir.join("ejected")).unwrap();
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

fn repair_handoff(scale: f32) {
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
    for file in [
        "a.jpg",
        "b.jpg",
        "complete.jpg",
        "conflict.jpg",
        "missing.jpg",
    ] {
        image::RgbImage::new(32, 48)
            .save(settings.root.join(file))
            .unwrap();
    }
    fs::write(settings.root.join("a.xmp"), b"sidecar").unwrap();
    let source = fs::read(settings.root.join("a.jpg")).unwrap();
    fs::write(settings.destination.join("a.jpg"), &source[..35]).unwrap();
    for file in ["a.jpg", "a.xmp", "complete.jpg"] {
        fs::copy(settings.root.join(file), settings.backup.join(file)).unwrap();
    }
    for file in ["b.jpg", "complete.jpg"] {
        fs::copy(settings.root.join(file), settings.destination.join(file)).unwrap();
    }
    fs::write(settings.destination.join("conflict.jpg"), b"other").unwrap();
    let files = scan(&settings, &Work::default()).unwrap();
    let Outcome::Report(preview) = storage::review(&settings, files, &Work::default()).unwrap()
    else {
        panic!()
    };
    assert_eq!(preview.repair.as_ref().unwrap().writes, 3);
    let ctx = Context::default();
    let mut import = Dialog::default();
    import.visible = true;
    import.auto_review = true;
    import.settings = settings.clone();
    import.report = Some(preview);
    click("Confirm reviewed repairs", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    let until = Instant::now() + Duration::from_secs(8);
    while import.job.is_some() {
        frame(&ctx, scale, vec![], |ctx| import.ui(ctx));
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    let report = import.report.as_ref().unwrap();
    assert!(!report.eligible && report.receipts.is_empty());
    assert!(!report.ready_for_review() && !import.workflow_requested);
    let primary = settings.destination.canonicalize().unwrap();
    let recovered = primary.join("FastBridge Recovered").join("a.jpg");
    let other = primary.join("b.jpg");
    assert_eq!(
        report.verified_inputs().unwrap(),
        vec![
            (recovered.clone(), identity(&recovered).unwrap()),
            (other.clone(), identity(&other).unwrap()),
        ]
    );
    assert_eq!(fs::read(&recovered).unwrap(), source);
    assert_eq!(fs::read(primary.join("a.jpg")).unwrap(), &source[..35]);
    assert_eq!(fs::read(primary.join("a.xmp")).unwrap(), b"sidecar");
    assert_eq!(fs::read(primary.join("conflict.jpg")).unwrap(), b"other");
    assert_eq!(fs::read(settings.backup.join("b.jpg")).unwrap(), source);
    assert!(!primary.join("missing.jpg").exists());
    fs::rename(&settings.root, dir.join("removed")).unwrap();
    click("Dry run repaired photos", |events| {
        frame(&ctx, scale, events, |ctx| import.ui(ctx))
    });
    assert!(import.workflow_requested && import.clean == 0);
    let mut output = crate::output::Dialog::default();
    let (active, others, recipe) = import
        .take_review(&mut output, &Default::default())
        .unwrap();
    assert_eq!(active, recovered);
    assert_eq!(others, vec![other]);
    let org = crate::organize::Organizer::isolated(ctx.clone());
    let running = std::cell::Cell::new(false);
    let mut workflow = |events| {
        let out = frame(&ctx, scale, events, |ctx| {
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
        });
        running.set(output.busy());
        out
    };
    // Swap the folder to simulate a different volume at the same path.
    // Moving the file itself can change its ID permanently on exFAT.
    let folder = active.parent().unwrap();
    let held = dir.join("held");
    let original = identity(&active).unwrap();
    let mut replaced = false;
    click("Run workflow", |events| {
        if !events.is_empty() && !replaced {
            assert_eq!(fs::read_dir(&primary).unwrap().count(), 6);
            assert!(!running.get());
            fs::rename(folder, &held).unwrap();
            fs::create_dir(folder).unwrap();
            fs::copy(held.join("a.jpg"), &active).unwrap();
            assert_ne!(identity(&active).unwrap(), original);
            replaced = true;
        }
        workflow(events)
    });
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let out = workflow(vec![]);
        if out.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t)
            if t.galley.text().contains("changed since import"))
        }) {
            break;
        }
        assert!(
            !running.get() && Instant::now() < until,
            "Replaced recovery was not rejected"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read_dir(&primary).unwrap().count(), 6);
    fs::remove_file(&active).unwrap();
    fs::remove_dir(folder).unwrap();
    fs::rename(&held, folder).unwrap();
    assert_eq!(identity(&active).unwrap(), original);
    click("Dry run workflow", &mut workflow);
    click("Run workflow", &mut workflow);
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        workflow(vec![]);
        if !running.get()
            && primary.join("a-edited.jpg").is_file()
            && primary.join("b-edited.jpg").is_file()
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "Expected exports from both repaired photos"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read_dir(dir.join("removed")).unwrap().count(), 6);
    assert_eq!(fs::read_dir(&primary).unwrap().count(), 8);
    assert_eq!(fs::read(primary.join("a.jpg")).unwrap(), &source[..35]);
    assert_eq!(fs::read(active).unwrap(), source);
    assert_eq!(fs::read(others.first().unwrap()).unwrap(), source);
    fs::remove_dir_all(dir).unwrap();
}
