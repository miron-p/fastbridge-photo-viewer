//! Restore an offline snapshot to an unused profile. Never open the source
//! with SQLite, replace an existing catalog, or switch the running app.
use super::*;
use crate::metadata::safe_id;
use std::{
    fs::{self, File},
    io::{self, Read},
};

fn standalone(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match fs::symlink_metadata(name) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => (),
            _ => return Err("Use a standalone verified backup without SQLite journals.".into()),
        }
    }
    Ok(())
}
fn check_copy(path: &Path) -> Result<()> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(err)?;
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(err)?;
    let status: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(err)?;
    if status != "ok" {
        return Err(format!("Catalog integrity check failed • {status}"));
    }
    let n:u32=c.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('marks','browser04','recipes')",[],|r|r.get(0)).map_err(err)?;
    if n != 3 {
        return Err("Missing required Grainstride catalog tables.".into());
    }
    for sql in [
        "SELECT path,folder,stars,reject,label,keywords,collections,mask FROM marks LIMIT 0",
        "SELECT path,v FROM recipes LIMIT 0",
        "SELECT k,v FROM browser04 LIMIT 0",
    ] {
        c.prepare(sql).map_err(err)?;
    }
    ready(&c)
}
fn compare(src: &Path, tmp: &Path) -> Result<()> {
    let mut left = File::open(src).map_err(err)?;
    let mut right = File::open(tmp).map_err(err)?;
    let mut a = vec![0; 128 * 1024];
    let mut b = vec![0; 128 * 1024];
    loop {
        let n = left.read(&mut a).map_err(err)?;
        right.read_exact(&mut b[..n]).map_err(err)?;
        if a[..n] != b[..n] || (n == 0 && right.read(&mut b).map_err(err)? != 0) {
            return Err("Snapshot changed while restoring.".into());
        }
        if n == 0 {
            return Ok(());
        }
    }
}
pub(super) fn restore(src: &Path, home: &Path) -> Result<PathBuf> {
    if !home.is_absolute() || !home.is_dir() || home.ancestors().any(library::is_link) {
        return Err("Choose an existing local folder without links.".into());
    }
    standalone(src)?;
    let stamp = safe_id(src)?;
    let profile = home.join("Grainstride");
    fs::create_dir(&profile)
        .map_err(|why| format!("Choose a folder with no Grainstride subfolder. {why}"))?;
    let tmp = profile.join("restore.pending");
    let dest = profile.join("catalog.sqlite3");
    let mut snapshot = File::open(src).map_err(err)?;
    let mut file = File::create_new(&tmp).map_err(err)?;
    let n = io::copy(&mut snapshot.by_ref().take(stamp.2), &mut file).map_err(err)?;
    file.sync_all().map_err(err)?;
    drop(file);
    drop(snapshot);
    let id = safe_id(&tmp)?;
    check_copy(&tmp)?;
    compare(src, &tmp)?;
    standalone(src)?;
    standalone(&dest)?;
    if n != stamp.2 || safe_id(src)? != stamp || safe_id(&tmp)? != id {
        return Err("Snapshot changed while restoring. Try a new folder.".into());
    }
    #[cfg(windows)]
    rename::mv(&tmp, &dest)?;
    #[cfg(not(windows))]
    {
        fs::hard_link(&tmp, &dest).map_err(err)?;
        fs::remove_file(&tmp)
            .map_err(|e| format!("Catalog restored. Unable to unlink temporary copy: {e}"))?;
    }
    Ok(dest)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        develop::{self, Recipe},
        metadata,
    };
    use std::{env, process::Command};

    fn recipe() -> Recipe {
        Recipe {
            exposure: 1.25,
            finish_process: false,
            contrast: 20.,
            crop: [0.125, 0., 0.125, 0.],
            ..Default::default()
        }
    }
    fn mark() -> catalog::Mark {
        catalog::Mark {
            mask: 15,
            stars: 5,
            reject: false,
            pick: false,
            external_flag_conflict: false,
            label: "Green".into(),
            keywords: vec!["summer".into(), "coast".into()],
            collections: vec!["Favourites".into()],
        }
    }
    fn create_snapshot(root: &Path, photo: &Path) -> PathBuf {
        let db_path = root.join("seed.sqlite3");
        let db = catalog::open(&db_path).unwrap();
        let mode: String = db
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        let service = catalog::Catalog::start(Default::default(), Some(db_path.clone()));
        service
            .tx
            .send(catalog::Task::Save(photo.to_owned(), Some(mark())))
            .unwrap();
        assert!(matches!(
            service.rx.recv().unwrap(),
            catalog::Event::Saved(Ok(()))
        ));
        drop(service);
        let meta = photo.metadata().unwrap();
        let stamp = (
            meta.len(),
            meta.modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        );
        let prior = Recipe {
            vibrance: 31.,
            finish_process: false,
            ..Default::default()
        };
        let record =
            serde_json::json!({"version":7,"stamp":stamp,"recipe":recipe(),"history":[prior]})
                .to_string();
        db.execute(
            "INSERT INTO recipes VALUES(?,?)",
            params![catalog::key(photo), record],
        )
        .unwrap();
        db.execute_batch(
            "CREATE TABLE iptc09(path BLOB PRIMARY KEY,v TEXT NOT NULL);
        CREATE TABLE places_v2(path BLOB PRIMARY KEY,lat REAL,lon REAL,photo TEXT NOT NULL);",
        )
        .unwrap();
        let mut fields = [None::<&str>; 18];
        fields[2] = Some("Test Photographer");
        fields[3] = Some("Studio");
        fields[17] = Some("2025-03-16T08:20:00");
        db.execute(
            "INSERT INTO iptc09 VALUES(?,?)",
            params![catalog::key(photo), serde_json::to_string(&fields).unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO places_v2 VALUES(?,50.25,4.125,?)",
            params![
                catalog::key(photo),
                format!("{:?}", safe_id(photo).unwrap())
            ],
        )
        .unwrap();
        desk::put(
            &db,
            "stacks",
            &vec![vec![photo.to_owned(), root.join("second.png")]],
        )
        .unwrap();
        let snapshot_key = format!("snapshot08/{:?}/{stamp:?}", catalog::key(photo));
        desk::put(&db, &snapshot_key, &BTreeMap::from([("Dawn", prior)])).unwrap();
        assert!(root.join("seed.sqlite3-wal").metadata().unwrap().len() > 0);
        let snapshot = backup(&db, root).unwrap();
        db.execute_batch("DELETE FROM marks; DELETE FROM recipes; DELETE FROM iptc09; DELETE FROM places_v2; DELETE FROM browser04;").unwrap();
        drop(db);
        fs::remove_file(db_path).unwrap();
        snapshot
    }
    fn check_reopened(root: &Path) {
        let home = root.join("empty");
        assert_eq!(
            catalog::location().unwrap(),
            home.join("Grainstride/catalog.sqlite3")
        );
        let photo = root.join("coast.png");
        let db = desk::db().unwrap();
        let service = catalog::Catalog::start(Default::default(), catalog::location());
        service
            .tx
            .send(catalog::Task::Load(8, vec![root.to_owned()]))
            .unwrap();
        let catalog::Event::Loaded(8, Ok(rows)) = service.rx.recv().unwrap() else {
            panic!("Catalog load failed")
        };
        assert_eq!(rows.get(catalog::key(&photo)), Some(&mark()));
        let r = develop::saved_recipe(&photo).unwrap();
        assert_eq!(r, recipe());
        let pixels = image::open(&photo).unwrap().to_rgb16();
        let edited = develop::render(&pixels, r, 64);
        assert_eq!(edited.dimensions(), (24, 24));
        assert_ne!(edited.get_pixel(10, 10), pixels.get_pixel(10, 10));
        assert_eq!(
            develop::saved_recipe(&root.join("second.png")).unwrap(),
            Recipe::default()
        );
        let history: String = db
            .query_row(
                "SELECT v FROM recipes WHERE path=?",
                [catalog::key(&photo)],
                |r| r.get(0),
            )
            .unwrap();
        let record: serde_json::Value = serde_json::from_str(&history).unwrap();
        let prior: Recipe = serde_json::from_value(record["history"][0].clone()).unwrap();
        assert_eq!(prior.vibrance, 31.);
        let stamp: Stamp = serde_json::from_value(record["stamp"].clone()).unwrap();
        let snapshot_key = format!("snapshot08/{:?}/{stamp:?}", catalog::key(&photo));
        let snapshots = desk::get::<BTreeMap<String, Recipe>>(&db, &snapshot_key).unwrap();
        assert_eq!(snapshots["Dawn"], prior);
        assert_eq!(
            desk::get::<Vec<Vec<PathBuf>>>(&db, "stacks").unwrap(),
            vec![vec![photo.clone(), root.join("second.png")]]
        );
        assert_eq!(
            metadata::credits(&photo).unwrap(),
            (Some("Test Photographer".into()), Some("Studio".into()))
        );
        assert_eq!(
            metadata::capture_override(&db, &photo).unwrap().as_deref(),
            Some("2025-03-16T08:20:00")
        );
        let location: (f64, f64) = db
            .query_row(
                "SELECT lat,lon FROM places_v2 WHERE path=? AND photo=?",
                params![
                    catalog::key(&photo),
                    format!("{:?}", safe_id(&photo).unwrap())
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(location, (50.25, 4.125));
        println!("CLEAN_PROFILE_CHECK_OK");
    }

    #[test]
    fn clean_profile_recovery() {
        const CHILD: &str = "GRAINSTRIDE_RECOVERY_TEST_FIXTURE";
        if let Some(path) = env::var_os(CHILD) {
            let root = PathBuf::from(path);
            assert_eq!(root.parent(), Some(env::temp_dir().as_path()));
            assert!(
                root.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("grain-test-restore-")
            );
            check_reopened(&root);
            return;
        }
        let root = env::temp_dir().join(format!(
            "grain-test-restore-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let home = root.join("empty");
        fs::create_dir(&home).unwrap();
        let photo = root.join("coast.png");
        let other = root.join("second.png");
        let side = root.join("coast.png.xmp");
        image::RgbImage::from_pixel(32, 24, image::Rgb([81, 70, 43]))
            .save(&photo)
            .unwrap();
        fs::copy(&photo, &other).unwrap();
        fs::write(&side, b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>").unwrap();
        let original = fs::read(&photo).unwrap();
        let snapshot = create_snapshot(&root, &photo);
        let bytes = fs::read(&snapshot).unwrap();
        let restored = restore(&snapshot, &home).unwrap();
        assert_eq!(fs::read(&restored).unwrap(), bytes);
        assert!(restore(&snapshot, &home).is_err());
        let child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "relink::recovery::tests::clean_profile_recovery",
                "--nocapture",
            ])
            .env(CHILD, &root)
            .env("GRAINSTRIDE_DATA_HOME", &home)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("CLEAN_PROFILE_CHECK_OK"),
            "{stdout} {}",
            String::from_utf8_lossy(&child.stderr)
        );
        assert_eq!(fs::read(&snapshot).unwrap(), bytes);
        assert_eq!(fs::read(&photo).unwrap(), original);
        assert_eq!(fs::read(&other).unwrap(), original);
        assert_eq!(
            fs::read(&side).unwrap(),
            b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>"
        );
        for file in [restored, snapshot, photo, other, side] {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(home.join("Grainstride")).unwrap();
        fs::remove_dir(home).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn refuses_incomplete_or_unrelated_snapshots() {
        let root = env::temp_dir().join(format!(
            "grain-test-restore-invalid-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let snapshot = root.join("snapshot.sqlite3");
        let journal = root.join("snapshot.sqlite3-wal");
        let profile = root.join("Grainstride");
        fs::write(&journal, b"unfinished").unwrap();
        fs::write(&snapshot, b"truncated").unwrap();
        assert!(restore(&snapshot, &root).is_err());
        assert!(!profile.exists());
        fs::remove_file(journal).unwrap();
        let rejected = || {
            assert!(restore(&snapshot, &root).is_err());
            assert!(!profile.join("catalog.sqlite3").exists());
            fs::remove_file(profile.join("restore.pending")).unwrap();
            fs::remove_dir(&profile).unwrap();
        };
        rejected();
        fs::remove_file(&snapshot).unwrap();
        Connection::open(&snapshot)
            .unwrap()
            .execute_batch("CREATE TABLE unrelated(x)")
            .unwrap();
        rejected();
        fs::remove_file(&snapshot).unwrap();
        let db = catalog::open(&snapshot).unwrap();
        desk::put(&db, "journal", &"rename pending").unwrap();
        assert!(backup(&db, &root).is_err());
        drop(db);
        rejected();
        fs::remove_file(snapshot).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
