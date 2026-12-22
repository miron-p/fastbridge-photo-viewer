//! Browse holds a single modal operation. The worker owns the transaction
//! and either commits every target or drops it before reporting completion.
use super::*;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

const ACTIVE: u8 = 0;
const CANCELLING: u8 = 1;
const COMMITTING: u8 = 2;
const STOPPED: &str = "Cancelled. No changes were saved.";

#[derive(Default)]
struct Progress {
    phase: AtomicU8,
    cancel: speed::Cancel,
    current: AtomicUsize,
}
impl Progress {
    fn stop(&self) {
        if self
            .phase
            .compare_exchange(ACTIVE, CANCELLING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            speed::stop(&self.cancel);
        }
    }
    fn check(&self) -> Result<()> {
        if self.phase.load(Ordering::Acquire) == CANCELLING {
            Err(STOPPED.into())
        } else {
            Ok(())
        }
    }
    fn advance(&self) -> Result<()> {
        self.check()?;
        self.current.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn commit(&self, tx: rusqlite::Transaction<'_>) -> Result<()> {
        self.phase
            .compare_exchange(ACTIVE, COMMITTING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| STOPPED.to_owned())?;
        tx.commit().map_err(err)
    }
}

struct Changes {
    paths: Vec<PathBuf>,
    edits: EditMap,
}

impl Changes {
    fn read(db: &Connection, paths: Vec<PathBuf>, progress: &Progress) -> Result<Self> {
        // Read only the current settings, including the saved stamp. The UI
        // must not reopen a slow volume or expand every undo history.
        #[derive(Deserialize)]
        struct Current {
            stamp: Stamp,
            recipe: Recipe,
        }
        let mut edits = EditMap::new();
        let mut query = db
            .prepare("SELECT v FROM recipes WHERE path=?")
            .map_err(err)?;
        for path in &paths {
            progress.check()?;
            let key = catalog::key(path);
            let mut rows = query.query([key]).map_err(err)?;
            if let Some(row) = rows.next().map_err(err)? {
                let text = row.get_ref(0).map_err(err)?.as_str().map_err(err)?;
                let saved: Current = serde_json::from_str(text).map_err(err)?;
                if saved.recipe != Recipe::default() {
                    edits.insert(key.to_vec(), (saved.stamp, saved.recipe.into()));
                }
            }
        }
        Ok(Self { paths, edits })
    }

    fn install(mut self, browser: &mut Browser) {
        browser.extra.release_content_preview();
        browser.nav.tiles.edits = Default::default();
        let index = Arc::make_mut(&mut browser.store.edits.0);
        for p in &self.paths {
            index.remove(catalog::key(p));
        }
        index.extend(self.edits.drain());
        browser.nav.tiles.edits = browser.store.edits.clone();
        browser.invalidate_batch(&self.paths);
    }
}

fn run(
    p: &mut Paste,
    review: bool,
    db: &mut Connection,
    progress: &Progress,
) -> Result<Option<Changes>> {
    progress.check()?;
    if review {
        p.plan.review = None;
        let checked = p
            .plan
            .stage_with(db, &p.files, &p.source, || progress.advance())?;
        progress.check()?;
        p.plan.review = Some(checked);
        return Ok(None);
    }
    let tx = db.transaction().map_err(err)?;
    let paths = if let Some(undo) = &p.undo {
        undo.restore(&tx, &progress.cancel)?;
        undo.paths()
    } else {
        p.plan
            .apply_with(&tx, &p.files, &p.source, || progress.advance())?;
        p.plan.approved_paths().collect()
    };
    let changes = Changes::read(&tx, paths, progress)?;
    progress.commit(tx)?;
    Ok(Some(changes))
}

// A reservation lasts from confirmation through installation of the
// committed edit index. The write transaction separately checks each file.
#[derive(Default)]
struct Targets {
    paths: std::collections::HashSet<PathBuf>,
    files: std::collections::HashSet<(u64, u64)>,
}

impl Targets {
    fn insert(&mut self, path: &Path, id: crate::metadata::PhotoId) {
        self.paths.insert(path.to_owned());
        // Some network shares report zero for every file index.
        if id.1 != 0 {
            self.files.insert((id.0, id.1));
        }
    }
    fn contains(&self, path: &Path, id: crate::metadata::PhotoId) -> bool {
        self.paths.contains(path) || self.files.contains(&(id.0, id.1))
    }
    fn reserve(p: &Paste, session: &crate::studio::Session) -> Result<Self> {
        let mut targets = Self::default();
        if let Some(undo) = &p.undo {
            if !undo.ready() {
                return Err("Check all photos before restoring.".into());
            }
            for (path, id) in undo.sources() {
                targets.insert(path, id);
            }
        } else {
            for (path, id) in p.plan.approved_sources() {
                targets.insert(path, id);
            }
        }
        if targets.paths.is_empty() {
            return Err("Review the photos and include at least one target.".into());
        }
        if let Some((path, _)) = session
            .editing_sources()
            .find(|(path, id)| targets.contains(path, *id))
        {
            return Err(format!(
                "{} is in use in Develop. Finish editing it before applying this batch.",
                name(path)
            ));
        }
        Ok(targets)
    }
}

impl Paste {
    fn targets(&self) -> Option<&Targets> {
        self.running.as_ref()?.targets.as_deref()
    }
    pub(crate) fn writing(&self) -> bool {
        self.targets().is_some()
    }
    pub(crate) fn includes_path(&self, path: &Path) -> bool {
        self.targets().is_some_and(|t| t.paths.contains(path))
    }
    pub(crate) fn includes_file(&self, id: crate::metadata::PhotoId) -> bool {
        self.targets()
            .is_some_and(|t| t.files.contains(&(id.0, id.1)))
    }
}

type Reply = (Box<Paste>, Result<Option<Changes>>);
pub(super) struct Job {
    targets: Option<Box<Targets>>,
    rx: mpsc::Receiver<Reply>,
    progress: Arc<Progress>,
    title: &'static str,
    count: usize,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.progress.stop();
    }
}

impl Job {
    pub(super) fn start(
        slot: &mut Box<Paste>,
        ctx: &egui::Context,
        review: bool,
        session: &crate::studio::Session,
    ) -> Result<()> {
        let targets = if review {
            None
        } else {
            Some(Box::new(Targets::reserve(slot, session)?))
        };
        let mut p = std::mem::replace(slot, Box::new(Paste::new(Default::default(), vec![])));
        let (title, count) = if review {
            ("Reviewing photos", p.files.len())
        } else if p.undo.is_some() {
            ("Checking and restoring the last batch", 0)
        } else {
            ("Applying settings", p.plan.approved())
        };
        let progress = Arc::new(Progress::default());
        let worker = progress.clone();
        ctx.request_repaint();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        p.plan.error.clear();
        std::thread::spawn(move || {
            let result = desk::db().and_then(|mut db| run(&mut p, review, &mut db, &worker));
            let _ = tx.send((p, result));
            ctx.request_repaint();
        });
        slot.running = Some(Job {
            targets,
            rx,
            progress,
            title,
            count,
        });
        Ok(())
    }

    fn panel(&self, ctx: &egui::Context) {
        let phase = self.progress.phase.load(Ordering::Acquire);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(440.);
                ui.add_space(16.);
                ui.heading(self.title);
                if phase == COMMITTING {
                    ui.label("Finishing the save…");
                } else if phase == CANCELLING {
                    ui.label("Cancelling after the current file…");
                } else {
                    if self.count > 0 {
                        let current = self
                            .progress
                            .current
                            .load(Ordering::Relaxed)
                            .min(self.count);
                        ui.add(
                            egui::ProgressBar::new(current as f32 / self.count as f32)
                                .text(format!("{current} of {}", self.count)),
                        );
                    } else {
                        ui.spinner();
                    }
                    if ui.button("Cancel").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        self.progress.stop();
                    }
                }
                ui.small("Wait for this window to return to the review or Browse before quitting.");
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

impl Browser {
    pub(crate) fn batch_progress(&mut self, ctx: &egui::Context) -> bool {
        let Some(p) = self.paste_plan.as_mut() else {
            return false;
        };
        let Some(job) = p.running.as_ref() else {
            return false;
        };
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        match job.rx.try_recv() {
            Ok((_, Ok(Some(changes)))) => {
                self.paste_plan = None;
                changes.install(self);
            }
            Ok((mut original, result)) => {
                if let Err(e) = result {
                    original.plan.error = if job.progress.check().is_err() {
                        STOPPED.into()
                    } else {
                        e
                    };
                }
                *p = original;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.paste_plan = None;
                self.desk.message = "Batch worker stopped. Refresh before retrying.".into();
                self.edits_changed();
            }
            Err(mpsc::TryRecvError::Empty) => {
                job.panel(ctx);
                return true;
            }
        }
        ctx.request_repaint();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        c
    }
    #[test]
    fn reservations_include_aliases_and_ignore_unknown_file_indices() {
        let mut t = Targets::default();
        t.insert(Path::new("one"), (2, 4, 10, 500));
        t.insert(Path::new("share"), (3, 0, 10, 500));
        assert!(t.contains(Path::new("one"), (9, 0, 0, 0)));
        assert!(t.contains(Path::new("alias"), (2, 4, 11, 700)));
        assert!(!t.contains(Path::new("other"), (3, 4, 10, 500)));
        assert!(!t.contains(Path::new("other"), (3, 0, 10, 500)));
    }
    fn escape(progress: Arc<Progress>) {
        let job = Job {
            targets: None,
            rx: mpsc::channel().1,
            progress,
            title: "Applying settings",
            count: 2,
        };
        let ctx = egui::Context::default();
        let event = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(340., 230.),
            )),
            events: vec![event],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| job.panel(ctx));
        assert!(job.progress.check().is_err());
    }
    #[test]
    fn escape_after_first_change_preserves_previous_batch_and_journal() {
        let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("README.md")];
        let mut db = db();
        let mut first = Paste::relative(files.clone(), [0.25, 0., 0.]);
        first.quick(&mut db).unwrap();
        let previous = undo::Review::inspect(&db, &Default::default()).unwrap();
        let mut next = Paste::relative(files.clone(), [1., 0., 0.]);
        run(&mut next, true, &mut db, &Progress::default()).unwrap();
        let progress = Arc::new(Progress::default());
        {
            let tx = db.transaction().unwrap();
            let result = next.plan.apply_with(&tx, &files, &next.source, || {
                if progress.current.load(Ordering::Relaxed) == 1 {
                    assert_eq!(
                        load(&tx, &files[0], stamp(&files[0]).unwrap())
                            .unwrap()
                            .exposure,
                        1.25
                    );
                    escape(progress.clone());
                }
                progress.advance()
            });
            assert_eq!(result.unwrap_err(), STOPPED);
        }
        for f in &files {
            assert_eq!(load(&db, f, stamp(f).unwrap()).unwrap().exposure, 0.25);
        }
        let tx = db.transaction().unwrap();
        previous.restore(&tx).unwrap();
        tx.commit().unwrap();
        assert!(
            files
                .iter()
                .all(|f| raw(&db, catalog::key(f)).unwrap().is_none())
        );
    }

    #[test]
    fn one_read_review_rejects_corruption_and_rechecks_later_edits() {
        let mut db = db();
        let photos = vec![PathBuf::from("Cargo.toml"), PathBuf::from("README.md")];
        let mut batch = Paste::relative(photos.clone(), [0.5, 0., 0.]);
        let key = catalog::key(&photos[1]);
        db.execute("INSERT INTO recipes VALUES(?,?)", params![key, "broken"])
            .unwrap();
        run(&mut batch, true, &mut db, &Progress::default()).unwrap();
        let review = batch.plan.review.as_ref().unwrap();
        assert_eq!(review.rows.len(), 1);
        assert!(review.first_error.is_some());
        assert_eq!(raw(&db, key).unwrap().as_deref(), Some("broken"));
        db.execute("DELETE FROM recipes", []).unwrap();
        run(&mut batch, true, &mut db, &Progress::default()).unwrap();
        assert_eq!(batch.plan.approved(), 2);
        let stamp = stamp(&photos[1]).unwrap();
        persist(
            &db,
            &photos[1],
            stamp,
            Recipe {
                exposure: -1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(run(&mut batch, false, &mut db, &Progress::default()).is_err());
        assert!(raw(&db, catalog::key(&photos[0])).unwrap().is_none());
        assert_eq!(load(&db, &photos[1], stamp).unwrap().exposure, -1.);
    }

    #[test]
    fn cancellation_and_commit_are_mutually_exclusive() {
        let mut db = db();
        let insert = |tx: &rusqlite::Transaction<'_>| {
            tx.execute(
                "INSERT INTO recipes VALUES(?,?)",
                params![b"test".as_slice(), "pending"],
            )
            .unwrap();
        };
        let stopped = Progress::default();
        let tx = db.transaction().unwrap();
        insert(&tx);
        stopped.stop();
        assert!(stopped.commit(tx).is_err());
        assert_eq!(raw(&db, b"test").unwrap(), None);
        let finished = Progress::default();
        let tx = db.transaction().unwrap();
        insert(&tx);
        finished.commit(tx).unwrap();
        finished.stop();
        assert_eq!(finished.phase.load(Ordering::Acquire), COMMITTING);
        assert_eq!(raw(&db, b"test").unwrap().as_deref(), Some("pending"));
    }
}
