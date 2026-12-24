use super::*;
use std::fs;
pub(super) struct Lab(pub(super) PathBuf);
impl Lab {
    pub(super) fn new() -> Self {
        static SERIAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "fastbridge-project-{}-{}-{}",
            SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn legacy_copy_requires_review_and_relinked_recipe_survives_reopen() {
    let lab = Lab::new();
    let path = lab.0.join("original.nef");
    let file = lab.0.join("legacy.fbdelivery");
    let mut p = Project::default();
    p.include(vec![path.clone()], false);
    p.items[0].version = Some("Print".into());
    let h = p.save(&file, None).unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains("copy_hash"));
    let (mut reopened, _) = Project::load(&file).unwrap();
    let recipe = develop::Recipe::default();
    let versions = [("Print".to_owned(), recipe.clone())]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    assert!(verified_copy("Print", reopened.items[0].copy_hash, versions.clone()).is_err());
    assert!(
        reopened.workflow_rows(false).workflow_copies()[0]
            .as_ref()
            .unwrap()
            .1
            .is_none()
    );
    let digest = copy_hash(&recipe).unwrap();
    reopened.items[0].copy_hash = Some(digest);
    reopened.save(&file, Some(h)).unwrap();
    let (confirmed, _) = Project::load(&file).unwrap();
    assert_eq!(
        confirmed.workflow_rows(false).workflow_copies()[0]
            .as_ref()
            .unwrap()
            .1
            .as_ref()
            .unwrap()
            .digest,
        digest
    );
    assert!(verified_copy("Print", confirmed.items[0].copy_hash, versions).unwrap() == recipe);
}

#[test]
fn renamed_removed_and_recreated_copies_never_substitute_a_different_recipe() {
    let recipe = develop::Recipe::default();
    let digest = Some(copy_hash(&recipe).unwrap());
    let replacement = develop::Recipe {
        exposure: 1.5,
        ..Default::default()
    };
    assert!(verified_copy("Print", digest, Default::default()).is_err());
    let renamed = [(String::from("New"), recipe.clone())];
    assert!(verified_copy("Print", digest, renamed.clone().into()).is_err());
    assert!(verified_copy("New", digest, renamed.into()).unwrap() == recipe);
    assert!(
        verified_copy(
            "Print",
            digest,
            [("Print".into(), replacement), ("New".into(), recipe)].into()
        )
        .is_err()
    );
}

#[test]
fn seven_finalists_reordered_and_reopened() {
    let lab = Lab::new();
    let paths = (1..=8)
        .map(|i| lab.0.join(format!("{i}.nef")))
        .collect::<Vec<_>>();
    let mut p = Project::default();
    p.include(paths[1..].to_vec(), false);
    p.items[5].caption = "private note".into();
    p.items[5].version = Some("Print".into());
    p.include(paths[1..].iter().rev().cloned().collect(), true);
    p.include(paths[2..].to_vec(), false);
    assert_eq!(p.items.len(), 7);
    let file = lab.0.join("test.fbdelivery");
    let h = p.save(&file, None).unwrap();
    let (p, read) = Project::load(&file).unwrap();
    assert_eq!(read, h);
    assert_eq!(p.items[1].id, 6);
    assert_eq!(p.items[1].caption, "private note");
    assert_eq!(p.items[1].path, paths[6]);
    assert_eq!(p.items[1].version.as_deref(), Some("Print"));
    assert!(
        !fs::read_to_string(&file)
            .unwrap()
            .contains("fastbridge-project")
    );
    assert!(p.save(&file, None).is_err());
    fs::write(&file, b"another window").unwrap();
    assert!(p.save(&file, Some(h)).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"another window");
}
#[test]
fn staged_publish_detects_unrelated_or_changed_outputs() {
    let lab = Lab::new();
    let out = lab.0.join("Photo-00001.jpg");
    stage(&out, b"one", None).unwrap();
    assert!(stage(&out, b"two", None).is_err());
    stage(&out, b"two", Some(hash(b"one"))).unwrap();
    assert!(stage(&out, b"three", Some(hash(b"one"))).is_err());
    assert_eq!(fs::read(&out).unwrap(), b"two");
    assert_eq!(fs::read_dir(&lab.0).unwrap().count(), 1);
}
#[test]
fn corrupt_project_rejected() {
    let lab = Lab::new();
    let mut p = Project::default();
    p.include(vec![lab.0.join("a.jpg"), lab.0.join("b.jpg")], false);
    p.items[1].id = p.items[0].id;
    let file = lab.0.join("unsafe.fbdelivery");
    p.save(&file, None).unwrap();
    assert!(Project::load(&file).is_err());
}
#[test]
fn publishing_same_jpeg_twice_skips_second_render() {
    let lab = Lab::new();
    let source = lab.0.join("sample.jpg");
    image::RgbImage::from_pixel(120, 80, image::Rgb([27, 90, 120]))
        .save(&source)
        .unwrap();
    let mut p = Project::default();
    p.include(vec![source.clone()], false);
    let item = &mut p.items[0];
    let folder = crate::ingest::directory_id(&lab.0).unwrap();
    let run = |item: &Item, edge, save: bool| {
        publish::run_one(
            item,
            &lab.0,
            edge,
            save.then_some(folder),
            &Default::default(),
        )
    };
    assert_eq!(run(item, 2400, false).unwrap().0, Status::New);
    let published = run(item, 2400, true).unwrap().1.unwrap();
    let dest = published.output.clone();
    item.record(published);
    assert_eq!(run(item, 2400, true).unwrap().0, Status::Current);
    assert!(run(item, 2400, true).unwrap().1.is_none());
    assert_eq!(run(item, 1600, false).unwrap().0, Status::Changed);
    fs::write(&dest, b"manual edit").unwrap();
    assert!(run(item, 1600, true).is_err());
    fs::remove_file(source).unwrap();
    assert_eq!(run(item, 2400, true).unwrap().0, Status::Missing);
    assert_eq!(fs::read(dest).unwrap(), b"manual edit");
}

#[test]
#[ignore = "requires FASTBRIDGE_PHOTO_FIXTURES with 000.CR2 and 001.NEF"]
fn real_raw_working_set_delivers_reviewed_jpegs() {
    const CHILD: &str = "FASTBRIDGE_REAL_DELIVERY_CHILD";
    let lab = Lab::new();
    if std::env::var_os(CHILD).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "deliver::tests::real_raw_working_set_delivers_reviewed_jpegs",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("GRAINSTRIDE_DATA_HOME", &lab.0)
            .env("GRAINSTRIDE_CACHE_HOME", &lab.0)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{} {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    }
    let fixtures =
        PathBuf::from(std::env::var_os("FASTBRIDGE_PHOTO_FIXTURES").expect("fixture folder"));
    let source_dir = lab.0.join("sources");
    let output_dir = lab.0.join("output");
    fs::create_dir(&source_dir).unwrap();
    fs::create_dir(&output_dir).unwrap();
    let sources: Vec<_> = ["000.CR2", "001.NEF"]
        .iter()
        .map(|name| {
            let path = source_dir.join(name);
            fs::copy(fixtures.join(name), &path).unwrap();
            path
        })
        .collect();
    let before: Vec<_> = sources.iter().map(|p| fs::read(p).unwrap()).collect();
    let mut set = crate::working_set::WorkingSet::default();
    assert_eq!(set.add(&sources), 2);
    let mut project = Project::default();
    project.include_picks(set.picks(), false).unwrap();
    assert_eq!(project.items.len(), 2);
    let folder = crate::ingest::directory_id(&output_dir).unwrap();
    for (index, item) in project.items.iter_mut().enumerate() {
        assert_eq!(item.path, sources[index]);
        assert_eq!(
            publish::run_one(item, &output_dir, 800, None, &Default::default())
                .unwrap()
                .0,
            Status::New
        );
        assert!(!item.file(&output_dir).exists());
        let publication = publish::run_one(item, &output_dir, 800, Some(folder), &Default::default())
            .unwrap()
            .1
            .unwrap();
        let jpeg = image::open(&publication.output).unwrap();
        assert!(jpeg.width() > 0 && jpeg.height() > 0);
        assert!(jpeg.width().max(jpeg.height()) <= 800);
        item.record(publication);
        assert_eq!(
            publish::run_one(item, &output_dir, 800, Some(folder), &Default::default())
                .unwrap()
                .0,
            Status::Current
        );
    }
    for (path, original) in sources.iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), original);
    }
}

#[test]
fn jpeg_review_does_not_authorize_another_folder_at_the_same_path() {
    let lab = Lab::new();
    let dir = lab.0.join("client");
    let detached = lab.0.join("offline");
    fs::create_dir(&dir).unwrap();
    let source = lab.0.join("sample.jpg");
    image::RgbImage::new(120, 80).save(&source).unwrap();
    let mut workspace = Workspace {
        destination: Some(dir.clone()),
        ..Default::default()
    };
    workspace.include(vec![source.clone()], true);
    let output = workspace.project.items[0].file(&dir);
    let ctx = egui::Context::default();
    let step = |w: &mut Workspace, write| {
        w.run(ctx.clone(), write);
        let started = std::time::Instant::now();
        while w.job.is_some() {
            w.poll(&ctx);
            assert!(started.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    step(&mut workspace, false);
    assert_eq!(workspace.status.get(&1), Some(&Status::New));
    fs::rename(&dir, &detached).unwrap();
    fs::create_dir(&dir).unwrap();
    step(&mut workspace, true);
    assert!(workspace.note.contains("disconnected"));
    assert!(workspace.status.is_empty());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir(&dir).unwrap();
    step(&mut workspace, false);
    assert!(workspace.status.is_empty());
    fs::rename(&detached, &dir).unwrap();
    step(&mut workspace, true);
    assert!(!output.exists());
    step(&mut workspace, false);
    step(&mut workspace, true);
    assert!(output.is_file());
    assert_eq!(workspace.status.get(&1), Some(&Status::Current));
    let old = fs::read(&output).unwrap();
    image::RgbImage::new(160, 90).save(&source).unwrap();
    step(&mut workspace, false);
    assert_eq!(workspace.status.get(&1), Some(&Status::Changed));
    fs::rename(&dir, &detached).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(&output, &old).unwrap();
    step(&mut workspace, true);
    assert_eq!(fs::read(&output).unwrap(), old);
    assert_eq!(
        fs::read(workspace.project.items[0].file(&detached)).unwrap(),
        old
    );
    assert!(workspace.status.is_empty());
}

#[test]
#[ignore = "exercise a complete 800-file local delivery with 12 changes"]
fn twelve_of_eight_hundred() {
    let lab = Lab::new();
    let sources = (0..800)
        .map(|id| lab.0.join(format!("src-{id}.jpg")))
        .collect::<Vec<_>>();
    let frame = image::RgbImage::from_pixel(120, 80, image::Rgb([27, 90, 120]));
    for path in &sources {
        frame.save(path).unwrap();
    }
    let mut workspace = Workspace {
        destination: Some(lab.0.clone()),
        ..Default::default()
    };
    workspace.include(sources.clone(), true);
    let ctx = egui::Context::default();
    let step = |w: &mut Workspace, write: bool| {
        w.run(ctx.clone(), write);
        let started = std::time::Instant::now();
        while w.job.is_some() {
            w.poll(&ctx);
            assert!(started.elapsed().as_secs() < 240);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(w.status.len(), 800);
        assert!(
            !w.status
                .values()
                .any(|s| matches!(s, Status::Blocked(_) | Status::Missing))
        );
    };
    step(&mut workspace, false);
    assert_eq!(
        workspace.status.values().filter(|s| s.queued()).count(),
        800
    );
    step(&mut workspace, true);
    let original = workspace
        .project
        .items
        .iter()
        .map(|item| item.file(&lab.0).metadata().unwrap().modified().unwrap())
        .collect::<Vec<_>>();
    let second = image::RgbImage::from_pixel(150, 90, image::Rgb([220, 120, 100]));
    for path in &sources[..12] {
        second.save(path).unwrap();
    }
    step(&mut workspace, false);
    assert_eq!(
        workspace
            .status
            .values()
            .filter(|s| **s == Status::Changed)
            .count(),
        12
    );
    step(&mut workspace, true);
    assert!(workspace.status.values().all(|s| *s == Status::Current));
    for (i, item) in workspace.project.items.iter().enumerate().skip(12) {
        assert_eq!(
            item.file(&lab.0).metadata().unwrap().modified().unwrap(),
            original[i]
        );
    }
}

#[test]
fn workflow_source_preserves_order_and_named_versions() {
    let mut project = Project::default();
    assert!(project.workflow_rows(false).workflow_source().is_err());
    project.include(vec!["z.jpg".into(), "a.jpg".into()], false);
    project.items[1].version = Some("Proof".into());
    let versions = project.workflow_rows(false).workflow_copies();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[1].as_ref().unwrap().0, "Proof");
    assert!(versions[0].is_none());
    assert_eq!(project.items[0].path, Path::new("z.jpg"));
    assert_eq!(project.items[1].version.as_deref(), Some("Proof"));
}

#[test]
fn identified_delivery_survives_rename_and_rejects_reuse_after_restart() {
    // Exercise the real version store in an isolated profile, including
    // project serialization, relative paths and stale names.
    const CHILD: &str = "FASTBRIDGE_COPY_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let lab = Lab::new();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","deliver::tests::identified_delivery_survives_rename_and_rejects_reuse_after_restart","--nocapture"])
            .env(CHILD,"1").env("GRAINSTRIDE_DATA_HOME",&lab.0)
            .env("GRAINSTRIDE_CACHE_HOME",&lab.0).output().unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("VERIFIED_NAMED_COPY"),
            "{stdout} {}",
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    use crate::{catalog, desk};
    let lab = Lab::new();
    let root = &lab.0;
    let file = root.join("client.png");
    let project_path = root.join("session.fbdelivery");
    image::RgbImage::new(40, 30).save(&file).unwrap();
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
    let recipe = develop::Recipe {
        exposure: 0.75,
        ..Default::default()
    };
    let record = |name: &str, r: &develop::Recipe, id: Option<&str>| {
        let db = desk::db().unwrap();
        desk::put(&db, &key, &std::collections::BTreeMap::from([(name, r)])).unwrap();
        if let Some(id) = id {
            desk::put(
                &db,
                &format!("copy20/{key}"),
                &std::collections::BTreeMap::from([(name, id)]),
            )
            .unwrap();
        }
    };
    record("Proof", &recipe, None);
    let (version, edit, id) = develop::versions::delivery_choices(&file)
        .unwrap()
        .pop()
        .unwrap();
    let picks = vec![
        crate::working_set::Pick {
            path: file.clone(),
            version: None,
        },
        crate::working_set::Pick {
            path: file.clone(),
            version: Some(crate::working_set::CopyVersion {
                label: version.clone(),
                id: id.clone(),
                digest: copy_hash(&edit).unwrap(),
            }),
        },
    ];
    let mut mixed = Project::default();
    mixed.include_picks(&picks, false).unwrap();
    assert_eq!(mixed.items.len(), 2);
    assert!(mixed.items[0].version.is_none());
    assert_eq!(mixed.items[1].copy_id.as_deref(), Some(id.as_str()));
    let ids = (mixed.items[0].id, mixed.items[1].id);
    mixed
        .include_picks(&[picks[1].clone(), picks[0].clone()], true)
        .unwrap();
    assert_eq!((mixed.items[0].id, mixed.items[1].id), (ids.1, ids.0));
    let mut p = Project::default();
    p.include(vec![file.clone()], false);
    p.items[0].version = Some(version);
    p.items[0].copy_id = Some(id.clone());
    p.items[0].copy_hash = Some(copy_hash(&edit).unwrap());
    p.save(&project_path, None).unwrap();
    record("Renamed", &recipe, Some(&id));
    let (p, _) = Project::load(&project_path).unwrap();
    assert_eq!(p.workflow_rows(false).workflow_source().unwrap(), recipe);
    let checks = p.workflow_rows(false).workflow_copies();
    assert_eq!(
        resolve_copy(
            &file,
            "Proof",
            checks[0].as_ref().unwrap().1.as_ref(),
            |_| panic!("name fallback")
        )
        .unwrap(),
        recipe
    );
    record("Renamed", &develop::Recipe::default(), Some(&id));
    assert!(p.workflow_rows(false).workflow_source().is_err());
    record("Proof", &recipe, Some(&"f".repeat(32)));
    assert!(p.workflow_rows(false).workflow_source().is_err());
    println!("VERIFIED_NAMED_COPY");
}

#[test]
fn compact_project_menu_adds_a_separate_proof() {
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};
    let mut w = Workspace::default();
    let mut tiles = crate::library::Thumbs::default();
    let ctx = egui::Context::default();
    let file = PathBuf::from("portrait.nef");
    w.include(vec![file.clone()], false);
    w.view.prefs.compact = true;
    w.project.items[0].caption = "First edit".into();
    tiles.put(&ctx, file.clone(), Err("Test".to_owned()));
    let mut frame = |w: &mut Workspace, events: Vec<Event>| {
        w.copies = Some((1, vec![("Print".into(), 32, "a".repeat(32))]));
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 460.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::SidePanel::left("project-menu-test")
                    .exact_width(244.)
                    .show(ctx, |ui| {
                        w.rows(ui, &mut tiles);
                    });
            },
        )
    };
    for label in ["Edit", "+"] {
        frame(&mut w, vec![]);
        let out = frame(&mut w, vec![]);
        let pos = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    let center = t.pos + t.galley.size() * 0.5;
                    s.clip_rect.contains(center).then_some(center)
                }
                _ => None,
            })
            .next_back()
            .unwrap_or_else(|| panic!("Missing visible {label}"));
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut w, vec![Event::PointerMoved(pos), click(true)]);
        frame(&mut w, vec![click(false)]);
    }
    assert_eq!(w.project.items.len(), 2, "{}", w.note);
    assert_eq!(w.page, Some(1));
    let row = &w.project.items[1];
    assert_eq!(row.path, file);
    assert_eq!(row.id, 2);
    assert_eq!(row.version.as_deref(), Some("Print"));
    assert!(row.caption.is_empty() && row.published.is_empty());
    assert_eq!(w.project.items[0].caption, "First edit");
    assert!(w.project.items[0].version.is_none());
}

#[test]
fn working_set_paths_preserve_master_identity_and_order() {
    let a = PathBuf::from("a.nef");
    let b = PathBuf::from("b.nef");
    let mut project = Project::default();
    project
        .receive_copy(a.clone(), "Print".into(), 42, "copy-id".into())
        .unwrap();
    project.include_working_set(vec![b.clone(), a.clone(), b.clone()], false);
    assert_eq!(project.items.len(), 3);
    assert_eq!(project.items[0].copy_id.as_deref(), Some("copy-id"));
    assert_eq!(project.items[1].path, b);
    assert_eq!(project.items[2].path, a);
    assert!(project.items[2].version.is_none());
    let master_id = project.items[2].id;
    project.include_working_set(vec![a.clone(), b.clone()], true);
    assert_eq!(project.items.len(), 2);
    assert_eq!(project.items[0].path, a);
    assert_eq!(project.items[0].id, master_id);
    assert!(project.items.iter().all(|i| i.version.is_none()));
}

#[test]
fn stale_working_set_copy_does_not_change_project() {
    let lab = Lab::new();
    let a = lab.0.join("a.nef");
    let mut project = Project::default();
    project.include(vec![a.clone()], false);
    let original_id = project.items[0].id;
    let picks = vec![
        crate::working_set::Pick {
            path: lab.0.join("new.nef"),
            version: None,
        },
        crate::working_set::Pick {
            path: lab.0.join("unavailable.nef"),
            version: Some(crate::working_set::CopyVersion {
                label: "Print".into(),
                id: "00000000000000000000000000000000".into(),
                digest: 1,
            }),
        },
    ];
    assert!(project.include_picks(&picks, true).is_err());
    assert_eq!(project.items.len(), 1);
    assert_eq!(project.items[0].id, original_id);
    assert_eq!(project.items[0].path, a);
}
