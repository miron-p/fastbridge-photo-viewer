use super::super::tests::Lab;
use super::*;

struct Gallery {
    lab: Lab,
    dir: PathBuf,
    project: Project,
    view: views::View,
}

fn photo(path: &Path, width: u32) {
    image::RgbImage::from_pixel(width, 70, image::Rgb([width as u8, 41, 118]))
        .save(path)
        .unwrap();
}

impl Gallery {
    fn new(base: usize) -> Self {
        let lab = Lab::new();
        let dir = lab.0.join("public");
        fs::create_dir(&dir).unwrap();
        let mut project = Project::default();
        project.web.id = "a".repeat(32);
        let paths = [lab.0.join("private-a.png"), lab.0.join("private-b.png")];
        photo(&paths[0], 95);
        photo(&paths[1], 120);
        project.include(paths.into(), false);
        let mut workspace = Workspace::default();
        views::apply(&mut workspace, base, "");
        Self {
            lab,
            dir,
            project,
            view: workspace.view,
        }
    }

    fn review(&self, changes: &[Change]) -> Staged {
        let staged = prepare(
            &self.project,
            &self.dir,
            &Default::default(),
            &AtomicUsize::default(),
            self.view,
            None,
        )
        .unwrap();
        let actual: Vec<_> = staged.rows.iter().map(|r| r.2).collect();
        assert_eq!(actual, changes);
        for (row, item) in staged.rows.iter().zip(&self.project.items) {
            assert_eq!(row.0, id(item.id));
        }
        staged
    }

    fn publish(&mut self, staged: Staged) {
        let report = staged
            .install(&self.project, &Default::default(), &AtomicUsize::default())
            .unwrap();
        self.project.web.sites = vec![report.site];
    }

    fn snapshot(&self) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
        fs::read_dir(&self.dir)
            .unwrap()
            .map(|entry| {
                let e = entry.unwrap();
                (e.file_name(), fs::read(e.path()).unwrap())
            })
            .collect()
    }

    fn reject_without_writes(&self, staged: Staged, token: speed::Cancel) {
        let before = self.snapshot();
        assert!(
            staged
                .install(&self.project, &token, &AtomicUsize::default())
                .is_err()
        );
        assert_eq!(self.snapshot(), before);
    }
}

#[test]
fn first_review_can_be_dismissed_cancelled_or_invalidated_by_another_writer() {
    let g = Gallery::new(2);
    let prepare = || g.review(&[Change::Added; 2]);
    let first = prepare();
    assert!(first.index_changed);
    assert!(g.snapshot().is_empty());
    drop(first);
    assert!(g.snapshot().is_empty());
    let stop = speed::Cancel::default();
    speed::stop(&stop);
    g.reject_without_writes(prepare(), stop);
    let stale = prepare();
    fs::write(g.dir.join("external.txt"), b"keep me").unwrap();
    g.reject_without_writes(stale, Default::default());
}

#[test]
fn proof_review_separates_page_changes_repair_and_new_or_changed_photos() {
    let mut g = Gallery::new(3);
    g.publish(g.review(&[Change::Added; 2]));
    let first = g.snapshot();
    let unchanged = g.review(&[Change::Reused; 2]);
    assert!(!unchanged.index_changed);
    drop(unchanged);
    g.project.web.title = "My edited title".into();
    let title = g.review(&[Change::Reused; 2]);
    assert!(title.index_changed);
    assert_eq!(g.snapshot(), first);
    g.publish(title);
    let titled = g.snapshot();
    let mut expected = first.clone();
    let index = std::ffi::OsStr::new("index.html");
    assert_ne!(first[index], titled[index]);
    expected.insert(index.to_owned(), titled[index].clone());
    assert_eq!(titled, expected);

    let key = id(1);
    let thumb = &g.project.web.sites[0].photos[&key].filenames(&key)[0];
    let path = g.dir.join(thumb);
    fs::remove_file(&path).unwrap();
    let repair = g.review(&[Change::Repaired, Change::Reused]);
    assert!(!repair.index_changed);
    assert!(!path.exists());
    g.publish(repair);
    assert_eq!(g.snapshot(), titled);

    let extra = g.lab.0.join("private-c.png");
    photo(&extra, 220);
    g.project.include(vec![extra], false);
    photo(&g.project.items[0].path, 310);
    g.project.items.reverse();
    let mixed = g.review(&[Change::Added, Change::Reused, Change::Changed]);
    assert!(mixed.index_changed);
    assert_eq!(g.snapshot(), titled);
    g.publish(mixed);
    let page = fs::read_to_string(g.dir.join(index)).unwrap();
    assert!(page.contains("My edited title") && !page.contains("private-"));
    assert!(page.find("P0003").unwrap() < page.find("P0001").unwrap());
}

#[test]
fn review_rechecks_originals_reused_derivatives_and_index_before_install() {
    let mut g = Gallery::new(3);
    g.publish(g.review(&[Change::Added; 2]));
    let original = &g.project.items[1].path;
    photo(original, 300);
    let prepare = || g.review(&[Change::Reused, Change::Changed]);
    let replaced = prepare();
    // Keep an unchanged derivative in the review but replace its source.
    let source = &g.project.items[0].path;
    let backup = g.lab.0.join("original.png");
    fs::rename(source, &backup).unwrap();
    photo(source, 511);
    g.reject_without_writes(replaced, Default::default());
    fs::remove_file(source).unwrap();
    fs::rename(backup, source).unwrap();

    let stale_image = prepare();
    let key = id(1);
    let preview = g
        .dir
        .join(&g.project.web.sites[0].photos[&key].filenames(&key)[1]);
    let bytes = fs::read(&preview).unwrap();
    fs::write(&preview, b"external edit").unwrap();
    g.reject_without_writes(stale_image, Default::default());
    fs::write(&preview, bytes).unwrap();

    let stale_page = prepare();
    fs::write(g.dir.join("index.html"), b"external page").unwrap();
    g.reject_without_writes(stale_page, Default::default());
}

#[test]
fn web_worker_waits_for_explicit_publish_and_disposes_abandoned_review() {
    let g = Gallery::new(3);
    let ctx = egui::Context::default();
    let mut w = Workspace::default();
    let folder_id = crate::ingest::directory_id(&g.dir).unwrap();
    w.accept_site(
        crate::deliver::SiteDraft {
            proof: true,
            folder: g.dir.clone(),
            folder_id,
            rows: g
                .project
                .items
                .iter()
                .map(|i| {
                    (
                        i.path.clone(),
                        None,
                        crate::metadata::safe_id(&i.path).unwrap(),
                    )
                })
                .collect(),
        },
        &ctx,
    )
    .unwrap();
    let detached = g.lab.0.join("detached");
    let replace = || {
        fs::rename(&g.dir, &detached).unwrap();
        fs::create_dir(&g.dir).unwrap();
    };
    let restore = || {
        assert!(g.snapshot().is_empty());
        assert_eq!(fs::read_dir(&detached).unwrap().count(), 0);
        fs::remove_dir(&g.dir).unwrap();
        fs::rename(&detached, &g.dir).unwrap();
    };
    let wait = |w: &mut Workspace, review: bool| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            w.poll_web(&ctx);
            if w.web_job.as_ref().is_none_or(|job| job.review.is_some()) {
                assert_eq!(w.web_job.is_some(), review, "{}", w.note);
                return;
            }
            assert!(std::time::Instant::now() < until, "{}", w.note);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // A replacement drive at the same path must not inherit Workflow approval.
    replace();
    w.start_web(g.dir.clone(), ctx.clone()).unwrap();
    wait(&mut w, false);
    assert!(w.note.contains("folder changed"), "{}", w.note);
    assert!(w.dirty && w.project.items.len() == 2);
    restore();
    w.start_web(g.dir.clone(), ctx.clone()).unwrap();
    wait(&mut w, true);
    w.leave_view();
    assert!(w.web_job.is_none() && g.snapshot().is_empty());
    w.start_web(g.dir.clone(), ctx.clone()).unwrap();
    wait(&mut w, true);
    let frame = |w: &mut Workspace, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                w.show_web_review(ctx);
            },
        )
    };
    let publish = |w: &mut Workspace| {
        for _ in 0..4 {
            frame(w, vec![]);
        }
        let pos = frame(w, vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Publish local proof" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap();
        assert!(g.snapshot().is_empty() && w.project.web.sites.is_empty());
        frame(w, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                w,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        wait(w, false);
    };
    // Disconnect after rendering, before approving the staged proof.
    replace();
    publish(&mut w);
    assert!(w.note.contains("folder changed"), "{}", w.note);
    assert!(w.dirty && w.project.items.len() == 2 && w.project.web.sites.is_empty());
    assert_eq!(w.workflow_folder_id, Some(folder_id));
    assert!(w.project.items.iter().all(|i| i.workflow_source.is_some()));
    restore();
    w.start_web(g.dir.clone(), ctx.clone()).unwrap();
    wait(&mut w, true);
    publish(&mut w);
    assert!(g.dir.join("index.html").is_file(), "{}", w.note);
    assert!(w.dirty && w.project.web.sites.len() == 1);
    assert!(w.project.items.iter().all(|i| i.workflow_source.is_none()));
}

#[test]
fn same_tick_reviews_stage_separate_private_files() {
    let mut a = PendingAssets::open_spool_at(12345).unwrap();
    let mut b = PendingAssets::open_spool_at(12345).unwrap();
    a.write_all(b"first").unwrap();
    b.write_all(b"other").unwrap();
    for (mut file, expected) in [(a, "first"), (b, "other")] {
        file.rewind().unwrap();
        let mut contents = String::new();
        file.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, expected);
    }
}

#[test]
fn replacing_a_source_with_matching_size_and_timestamp_invalidates_its_preview() {
    let mut g = Gallery::new(3);
    let path = g.project.items[0].path.clone();
    let first = g.review(&[Change::Added, Change::Added]);
    g.publish(first);
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let held = g.lab.0.join("original.png");
    fs::rename(&path, &held).unwrap();
    fs::copy(&held, &path).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let changed = g.review(&[Change::Changed, Change::Reused]);
    assert_eq!(changed.reused, 1);
    g.publish(changed);
    let unchanged = g.review(&[Change::Reused, Change::Reused]);
    assert_eq!(unchanged.reused, 2);
}

#[test]
fn interrupted_site_update_removes_only_its_own_derivatives() {
    let mut g = Gallery::new(3);
    g.publish(g.review(&[Change::Added; 2]));
    let before = g.snapshot();
    photo(&g.project.items[0].path, 316);
    let update = g.review(&[Change::Changed, Change::Reused]);
    // Lose the second JPEG after the first one has already been installed.
    let first_len = update.pending.entries[0].1 as u64;
    assert!(update.pending.entries.len() > 1);
    update
        .pending
        .spool
        .as_ref()
        .unwrap()
        .set_len(first_len)
        .unwrap();
    assert!(
        update
            .install(&g.project, &Default::default(), &AtomicUsize::default())
            .is_err()
    );
    assert_eq!(g.snapshot(), before);

    let mut retry = g.review(&[Change::Changed, Change::Reused]);
    retry.pending.install(&Default::default()).unwrap();
    let path = retry.pending.installed[0].0.clone();
    let held = g.lab.0.join("held.jpg");
    fs::rename(&path, &held).unwrap();
    fs::copy(&held, &path).unwrap();
    // Simulate cancellation before index.html. The independently created copy
    // must survive even though its bytes have the same digest.
    drop(retry);
    let mut expected = before;
    expected.insert(
        path.file_name().unwrap().to_owned(),
        fs::read(&held).unwrap(),
    );
    assert_eq!(g.snapshot(), expected);
    g.publish(g.review(&[Change::Changed, Change::Reused]));
    assert_eq!(g.review(&[Change::Reused; 2]).reused, 2);
}

#[test]
fn switched_folder_during_final_page_write_is_not_touched_on_cleanup() {
    let g = Gallery::new(2);
    let index = g.dir.join("index.html");
    fs::write(&index, b"old page").unwrap();
    let detached = g.lab.0.join("disconnected");
    let reviewed = crate::ingest::directory_id(&g.dir).unwrap();
    let checks = std::cell::Cell::new(0);
    let result = stage_checked(&index, b"new page", Some(hash(b"old page")), || {
        checks.set(checks.get() + 1);
        if checks.get() == 2 {
            fs::rename(&g.dir, &detached).unwrap();
            fs::create_dir(&g.dir).unwrap();
            for entry in fs::read_dir(&detached).unwrap() {
                let entry = entry.unwrap();
                fs::copy(entry.path(), g.dir.join(entry.file_name())).unwrap();
            }
        }
        verify_folder(&g.dir, reviewed)
    });
    assert!(result.unwrap_err().contains("folder changed"));
    assert_eq!(fs::read(&index).unwrap(), b"old page");
    assert_eq!(fs::read(detached.join("index.html")).unwrap(), b"old page");
    assert_eq!(g.snapshot().len(), 2);
}

#[test]
fn recover_saved_proof_after_process_exit_before_index() {
    const CHILD: &str = "FASTBRIDGE_TEST_PROOF_EXIT";
    const PROJECT: &str = "private.fbdelivery";
    if std::env::var_os(CHILD).is_some() {
        let mut g = Gallery::new(3);
        g.publish(g.review(&[Change::Added; 2]));
        g.project.save(&g.lab.0.join(PROJECT), None).unwrap();
        photo(&g.project.items[0].path, 316);
        let mut update = g.review(&[Change::Changed, Change::Reused]);
        update.pending.install(&Default::default()).unwrap();
        assert_eq!(update.pending.installed.len(), 2);
        // Bypass Drop exactly between installing JPEGs and swapping the page.
        std::process::exit(73);
    }

    let root = Lab::new();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("recover_saved_proof_after_process_exit_before_index")
        .arg("--nocapture")
        .env(CHILD, "1")
        .env("TMPDIR", &root.0)
        .env("TMP", &root.0)
        .env("TEMP", &root.0)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(73),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut dirs = fs::read_dir(&root.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join(PROJECT).is_file());
    let dir = dirs.next().unwrap();
    assert!(dirs.next().is_none());
    let file = dir.join(PROJECT);
    let (project, previous) = Project::load(&file).unwrap();
    let public = dir.join("public");
    let site = &project.web.sites[0];
    assert_eq!(fingerprint(&public.join("index.html")).unwrap(), site.index);
    assert_eq!(fs::read_dir(&public).unwrap().count(), 7);
    for (key, asset) in &site.photos {
        assert!(asset.matches(key, &public));
    }

    let mut workspace = Workspace::default();
    views::apply(&mut workspace, 3, "");
    let mut g = Gallery {
        lab: Lab(dir),
        dir: public,
        project,
        view: workspace.view,
    };
    g.publish(g.review(&[Change::Changed, Change::Reused]));
    g.project.save(&file, Some(previous)).unwrap();
    g.project = Project::load(&file).unwrap().0;
    assert_eq!(g.review(&[Change::Reused; 2]).reused, 2);
}
