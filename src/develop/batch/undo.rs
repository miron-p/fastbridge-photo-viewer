//! One on-demand review of the last committed settings batch.
use super::*;
use crate::metadata::PhotoId;

// Keep the three-column transfer journal readable by previous builds. Their
// DELETE before writing a batch must also discard our identity records.
pub(super) fn begin(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS last_transfer(path BLOB PRIMARY KEY, prior TEXT, applied TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS last_transfer_files(path BLOB PRIMARY KEY, identity TEXT NOT NULL, token BLOB NOT NULL);
         CREATE TRIGGER IF NOT EXISTS forget_transfer_file AFTER DELETE ON last_transfer
         BEGIN DELETE FROM last_transfer_files WHERE path=OLD.path; END;
         DELETE FROM last_transfer;"
    ).map_err(err)
}

pub(super) fn track(db: &Connection, key: &[u8], id: PhotoId) -> Result<()> {
    db.execute(
        "INSERT INTO last_transfer_files VALUES(?,?,randomblob(16))",
        params![key, serde_json::to_string(&id).map_err(err)?],
    )
    .map_err(err)?;
    Ok(())
}

#[derive(PartialEq)]
struct Target {
    path: PathBuf,
    reset: bool,
    token: Vec<u8>,
    identity: Option<PhotoId>,
    legacy_stamp: Option<Stamp>,
    problem: Option<&'static str>,
}

#[cfg(unix)]
fn decode_path(bytes: Vec<u8>) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_vec(bytes).into())
}
#[cfg(not(unix))]
fn decode_path(bytes: Vec<u8>) -> Result<PathBuf> {
    String::from_utf8(bytes).map(PathBuf::from).map_err(err)
}

#[derive(PartialEq)]
pub(super) struct Review {
    rows: Vec<Target>,
    blocked: usize,
    legacy: bool,
}

impl Review {
    pub(super) fn inspect(db: &Connection, cancel: &speed::Cancel) -> Result<Self> {
        let exists = |table: &str| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
                [table],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)
        };
        if !exists("last_transfer")? {
            return Err("No settings batch to restore.".into());
        }
        let join = if exists("last_transfer_files")? {
            "LEFT JOIN last_transfer_files f ON f.path=t.path"
        } else {
            "LEFT JOIN (SELECT NULL AS identity, NULL AS token) f ON 0"
        };
        let mut rows = vec![];
        let mut legacy = false;
        {
            let mut query = db
                .prepare(&format!(
                    "SELECT t.path,t.prior IS NULL,r.v IS NOT t.applied,f.identity,f.token,
                 CASE WHEN f.token IS NULL THEN t.applied END,
                 CASE WHEN f.token IS NULL THEN t.prior END
                 FROM last_transfer t LEFT JOIN recipes r ON r.path=t.path {join} ORDER BY t.path"
                ))
                .map_err(err)?;
            let mut iter = query.query([]).map_err(err)?;
            while let Some(row) = iter.next().map_err(err)? {
                if speed::cancelled(cancel) {
                    return Err("Cancelled".into());
                }
                let path = decode_path(row.get(0).map_err(err)?)?;
                let changed: bool = row.get(2).map_err(err)?;
                let (identity, token, legacy_stamp) =
                    if let Some(id) = row.get::<_, Option<String>>(3).map_err(err)? {
                        (
                            Some(serde_json::from_str(&id).map_err(err)?),
                            row.get(4).map_err(err)?,
                            None,
                        )
                    } else {
                        // Older journals have no file ID. Detect a new batch during
                        // review even if the same files were selected again.
                        use std::hash::{DefaultHasher, Hash, Hasher};
                        legacy = true;
                        let applied: String = row.get(5).map_err(err)?;
                        let mut tag = DefaultHasher::new();
                        applied.hash(&mut tag);
                        row.get::<_, Option<String>>(6).map_err(err)?.hash(&mut tag);
                        let record: Record = serde_json::from_str(&applied).map_err(err)?;
                        (
                            None,
                            tag.finish().to_le_bytes().to_vec(),
                            Some(record.stamp),
                        )
                    };
                rows.push(Target {
                    path,
                    reset: row.get(1).map_err(err)?,
                    token,
                    identity,
                    legacy_stamp,
                    problem: changed.then_some("Later edits"),
                });
            }
        }
        if rows.is_empty() {
            return Err("No settings batch to restore.".into());
        }
        let mut blocked = 0;
        for t in &mut rows {
            if speed::cancelled(cancel) {
                return Err("Cancelled".into());
            }
            if t.problem.is_none() {
                match file_id(&t.path) {
                    Err(_) => t.problem = Some("Offline or unreadable"),
                    Ok(id) => {
                        if t.identity.is_some_and(|expected| id != expected)
                            || t.legacy_stamp
                                .is_some_and(|s| stamp(&t.path).ok() != Some(s))
                        {
                            t.problem = Some("Photo changed");
                        }
                        t.identity = Some(id);
                    }
                }
            }
            blocked += usize::from(t.problem.is_some());
        }
        rows.sort_by_key(|r| r.problem.is_none());
        Ok(Self {
            rows,
            blocked,
            legacy,
        })
    }

    #[cfg(test)]
    pub(super) fn restore(&self, tx: &rusqlite::Transaction<'_>) -> Result<()> {
        self.restore_checked(tx, &Default::default())
    }
    fn restore_checked(
        &self,
        tx: &rusqlite::Transaction<'_>,
        cancel: &speed::Cancel,
    ) -> Result<()> {
        if self.blocked != 0 || Self::inspect(tx, cancel)? != *self {
            return Err("The batch or a photo changed. Nothing restored. Check again.".into());
        }
        tx.execute_batch(
            "DELETE FROM recipes WHERE path IN (SELECT path FROM last_transfer);
             INSERT INTO recipes(path,v) SELECT path,prior FROM last_transfer WHERE prior IS NOT NULL;
             DELETE FROM last_transfer;"
        ).map_err(err)
    }
}

pub(super) struct Dialog {
    pending: Option<mpsc::Receiver<Result<Review>>>,
    cancel: speed::Cancel,
    review: Option<Review>,
    message: String,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        speed::stop(&self.cancel)
    }
}
impl Dialog {
    pub(super) fn start(ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = speed::Cancel::default();
        let worker = cancel.clone();
        std::thread::spawn(move || {
            let result = desk::db().and_then(|db| Review::inspect(&db, &worker));
            if tx.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
        Self {
            pending: Some(rx),
            cancel,
            review: None,
            message: String::new(),
        }
    }
    pub(super) fn sources(&self) -> impl Iterator<Item = (&Path, PhotoId)> + '_ {
        self.review.iter().flat_map(|review| {
            review
                .rows
                .iter()
                .filter_map(|row| Some((row.path.as_path(), row.identity?)))
        })
    }
    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.review
            .iter()
            .flat_map(|r| r.rows.iter().map(|t| t.path.clone()))
            .collect()
    }
    pub(super) fn ready(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.blocked == 0)
    }
    pub(super) fn restore(
        &self,
        tx: &rusqlite::Transaction<'_>,
        cancel: &speed::Cancel,
    ) -> Result<()> {
        self.review
            .as_ref()
            .ok_or("Check the batch before restoring.")?
            .restore_checked(tx, cancel)
    }
    pub(super) fn panel(&mut self, ui: &mut egui::Ui, error: &mut String) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(review)) => self.review = Some(review),
                Ok(Err(e)) => self.message = e,
                Err(mpsc::TryRecvError::Disconnected) => self.message = "Check interrupted.".into(),
                Err(mpsc::TryRecvError::Empty) => {
                    ui.label("Checking photos…");
                    return;
                }
            }
            self.pending = None;
            ui.ctx().request_repaint();
        }
        if ui.button("Check again").clicked() {
            *self = Self::start(ui.ctx().clone());
            error.clear();
            return;
        }
        if !error.is_empty() {
            ui.label(&*error);
        }
        let Some(review) = &self.review else {
            ui.label(&self.message);
            return;
        };
        ui.label(format!(
            "{} photos · {} blocked · All photos must be available and unchanged.",
            review.rows.len(),
            review.blocked
        ));
        if review.legacy {
            ui.small("Older batch · Only file size and modification time were recorded. Confirm the original files are present.");
        }
        let height = ui.text_style_height(&egui::TextStyle::Body)
            + ui.text_style_height(&egui::TextStyle::Small)
            + 6.;
        egui::ScrollArea::vertical().show_rows(ui, height, review.rows.len(), |ui, range| {
            for i in range {
                let t = &review.rows[i];
                let label = t.problem.unwrap_or(if t.reset {
                    "Reset to original"
                } else {
                    "Restore prior edit"
                });
                ui.add(egui::Label::new(format!("{label} · {}", name(&t.path))).truncate())
                    .on_hover_text(t.path.display().to_string());
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            t.path
                                .parent()
                                .unwrap_or(Path::new(""))
                                .display()
                                .to_string(),
                        )
                        .small(),
                    )
                    .truncate(),
                )
                .on_hover_text(t.path.display().to_string());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        db
    }
    fn inspect(db: &Connection) -> Review {
        Review::inspect(db, &Default::default()).unwrap()
    }
    fn undo(db: &mut Connection, review: &Review) -> Result<()> {
        let tx = db.transaction().map_err(err)?;
        review.restore(&tx)?;
        tx.commit().map_err(err)
    }
    #[test]
    fn checked_batch_and_undo_survive_drive_loss_and_reject_identical_stamps() {
        let mut db = database();
        let dir = std::env::temp_dir().join(format!("fb-undo-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let card = dir.join("card");
        let offline = dir.join("removed");
        fs::create_dir(&card).unwrap();
        let a = dir.join("same.NEF");
        let b = card.join("same.NEF");
        let other = dir.join("swap.NEF");
        let held = dir.join("held.NEF");
        fs::write(&a, b"first").unwrap();
        fs::write(&b, b"original").unwrap();
        fs::write(&other, b"replaced").unwrap();
        let modified = b.metadata().unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(stamp(&b).unwrap(), stamp(&other).unwrap());
        let files = vec![a.clone(), b.clone()];
        let swap = || {
            fs::rename(&b, &held).unwrap();
            fs::rename(&other, &b).unwrap();
        };
        let recover = || {
            fs::rename(&b, &other).unwrap();
            fs::rename(&held, &b).unwrap();
        };
        let adjust = || Paste::relative(files.clone(), [0.5, 0., 0.]);
        let mut batch = adjust();
        batch.plan.review = Some(batch.plan.stage(&db, &files, &batch.source).unwrap());
        swap();
        {
            let tx = db.transaction().unwrap();
            assert!(batch.plan.apply(&tx, &files, &batch.source).is_err());
        }
        assert!(raw(&db, catalog::key(&a)).unwrap().is_none());
        recover();
        adjust().quick(&mut db).unwrap();
        let approved = inspect(&db);
        assert!(!approved.legacy);
        assert_eq!(approved.blocked, 0);
        fs::rename(&card, &offline).unwrap();
        let missing = inspect(&db);
        assert_eq!(missing.rows[0].path, b);
        assert_eq!(missing.rows[0].problem, Some("Offline or unreadable"));
        assert!(undo(&mut db, &approved).is_err());
        fs::rename(&offline, &card).unwrap();
        assert!(undo(&mut db, &missing).is_err());
        swap();
        assert_eq!(inspect(&db).rows[0].problem, Some("Photo changed"));
        assert!(undo(&mut db, &approved).is_err());
        recover();
        for p in &files {
            assert_eq!(load(&db, p, stamp(p).unwrap()).unwrap().exposure, 0.5);
        }
        adjust().quick(&mut db).unwrap();
        assert!(undo(&mut db, &approved).is_err());
        let next = inspect(&db);
        assert!(next.rows.iter().all(|t| !t.reset));
        undo(&mut db, &next).unwrap();
        assert!(Review::inspect(&db, &Default::default()).is_err());
        for p in &files {
            assert_eq!(load(&db, p, stamp(p).unwrap()).unwrap().exposure, 0.5);
        }
        assert_eq!(fs::read(&b).unwrap(), b"original");
        assert_eq!(fs::read(&other).unwrap(), b"replaced");
        for p in [a, b, other] {
            fs::remove_file(p).unwrap();
        }
        fs::remove_dir(card).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn compact_review_shows_blockers_and_virtualizes_large_lists() {
        let rows = (0..800)
            .map(|i| Target {
                path: PathBuf::from(format!("shoot/day-{i}/frame.NEF")),
                reset: false,
                token: vec![],
                identity: None,
                legacy_stamp: None,
                problem: (i == 0).then_some("Offline or unreadable"),
            })
            .collect();
        let mut dialog = Dialog {
            pending: None,
            cancel: Default::default(),
            message: String::new(),
            review: Some(Review {
                rows,
                blocked: 1,
                legacy: false,
            }),
        };
        assert!(!dialog.ready());
        let ctx = egui::Context::default();
        for width in [340., 660.] {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 300.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.vertical_centered(|ui| dialog.panel(ui, &mut String::new()));
                    });
                },
            );
            let mut shown = vec![];
            for s in &frame.shapes {
                if let egui::Shape::Text(t) = &s.shape {
                    let center = t.pos + t.galley.size() * 0.5;
                    if s.clip_rect.contains(center) {
                        shown.push(t.galley.text());
                    }
                }
            }
            for label in [
                "Check again",
                "800 photos",
                "Offline or unreadable",
                "shoot/day-0",
            ] {
                assert!(
                    shown.iter().any(|text| text.starts_with(label)),
                    "Missing {label} at {width}: {shown:?}"
                );
            }
            assert!(frame.shapes.len() < 100);
        }
    }

    #[test]
    fn legacy_journal_and_later_edits() {
        let mut db = database();
        let p = PathBuf::from("Cargo.toml");
        let s = stamp(&p).unwrap();
        let adjust = || Paste::relative(vec![p.clone()], [0.25, 0., 0.]);
        adjust().quick(&mut db).unwrap();
        db.execute_batch("DROP TRIGGER forget_transfer_file; DROP TABLE last_transfer_files;")
            .unwrap();
        let old = inspect(&db);
        assert!(old.legacy && old.rows[0].reset);
        undo(&mut db, &old).unwrap();
        assert!(raw(&db, catalog::key(&p)).unwrap().is_none());
        adjust().quick(&mut db).unwrap();
        let current = inspect(&db);
        assert!(!current.legacy);
        persist(
            &db,
            &p,
            s,
            Recipe {
                exposure: 2.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(inspect(&db).rows[0].problem, Some("Later edits"));
        assert!(undo(&mut db, &current).is_err());
        assert_eq!(load(&db, &p, s).unwrap().exposure, 2.);
    }
}

impl Browser {
    // Runs only in the temporary Done test after verifying the
    // selected photo and its edits. Exercise a batch outside that selection.
    pub(crate) fn check_batch_cache(&mut self) {
        let ctx = self.nav.ctx.clone();
        let key = egui::Id::new("batch-cache-before");
        let timer = egui::Id::new("batch-clock");
        let start = || ctx.data_mut(|d| d.insert_temp(timer, Instant::now()));
        let finish = |label| {
            let time = ctx.data(|d| d.get_temp::<Instant>(timer)).unwrap();
            crate::bench::sample(label, time.elapsed().as_secs_f64() * 1000.);
        };
        let large = std::env::var_os("FASTBRIDGE_BATCH_STRESS").is_some();
        assert!(self.smoke && self.paths.len() == if large { 802 } else { 24 });
        let detached = std::env::var_os("FASTBRIDGE_BATCH_DETACHED").is_some();
        if detached && matches!(self.review_frames, 4 | 10) && !self.prepare_batch_child(&ctx) {
            self.review_frames = 10;
            ctx.request_repaint();
            return;
        }
        let files = &self.paths[1..if large { 801 } else { 3 }];
        ctx.request_repaint();
        match self.review_frames {
            4 | 10 => {
                let home = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").unwrap());
                let folder = home.join("photos").canonicalize().unwrap();
                assert!(
                    self.paths
                        .iter()
                        .all(|p| p.canonicalize().unwrap().parent() == Some(&folder))
                );
                if detached {
                    // The other editor is already open before review begins.
                    let mut busy = Box::new(Paste::relative(
                        vec![self.paths.last().unwrap().clone()],
                        [0., 5., 0.],
                    ));
                    busy.plan.review = Some(
                        busy.plan
                            .stage(&desk::db().unwrap(), &busy.files, &busy.source)
                            .unwrap(),
                    );
                    let conflict =
                        job::Job::start(&mut busy, &ctx, false, &self.studio).unwrap_err();
                    assert!(conflict.contains("in use in Develop"));
                    assert!(busy.running.is_none());
                }
                let snapshot = (
                    self.selected,
                    self.photo.as_ref().unwrap().img.clone(),
                    self.desk.scroll,
                    self.nav.tiles.len(),
                );
                ctx.data_mut(|d| d.insert_temp(key, snapshot));
                let mut paste = Box::new(Paste::relative(files.to_vec(), [0., 5., 0.]));
                start();
                job::Job::start(&mut paste, &ctx, true, &self.studio).unwrap();
                self.paste_plan = Some(paste);
                self.review_frames = 5;
            }
            5 => {
                finish("batch-review");
                let paste = self.paste_plan.as_mut().unwrap();
                assert_eq!(paste.plan.approved_paths().collect::<Vec<_>>(), files);
                start();
                job::Job::start(paste, &ctx, false, &self.studio).unwrap();
                self.review_frames = 6;
            }
            6 => {
                finish("batch-apply");
                assert!(self.paste_plan.is_none());
                assert!(
                    files
                        .iter()
                        .all(|p| self.store.edits.get(p).unwrap().shadows == 5.)
                );
                start();
                self.request_restore();
                self.review_frames = 7;
            }
            7 => {
                let paste = self.paste_plan.as_mut().unwrap();
                let undo = paste.undo.as_ref().unwrap();
                if undo.pending.is_some() {
                    self.paste_ui(&ctx);
                    return;
                }
                finish("batch-inspect");
                assert!(undo.ready(), "{}", undo.message);
                let review = undo.review.as_ref().unwrap();
                assert_eq!(review.rows.len(), files.len());
                assert!(
                    review
                        .rows
                        .iter()
                        .all(|t| files.contains(&t.path) && t.reset)
                );
                start();
                job::Job::start(paste, &ctx, false, &self.studio).unwrap();
                self.review_frames = 8;
            }
            8 => {
                finish("batch-undo");
                assert!(self.paste_plan.is_none());
                let (selected, preview, scroll, tiles) = ctx
                    .data(|d| d.get_temp::<(usize, Arc<image::RgbaImage>, f32, usize)>(key))
                    .unwrap();
                assert!(files.iter().all(|p| self.store.edits.get(p).is_none()));
                assert_eq!(self.selected, selected);
                assert_eq!(self.desk.scroll, scroll);
                assert!(!self.pending && Arc::ptr_eq(&preview, &self.photo.as_ref().unwrap().img));
                assert!(self.nav.tiles.len() >= tiles.saturating_sub(files.len()));
                println!("DONE_BATCH,{tiles},{}", self.nav.tiles.len());
                if detached {
                    self.verify_batch_child();
                }
                self.review_frames = 9;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}
