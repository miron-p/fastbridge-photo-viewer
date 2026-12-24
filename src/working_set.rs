use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

enum WriteCommand {
    Save(Vec<Pick>),
    Flush(std::sync::mpsc::Sender<Result<(), String>>),
}

/// One ordered list of references; membership never owns or changes source files.
#[derive(Default)]
pub(crate) struct WorkingSet {
    picks: Vec<Pick>,
    paths: Vec<PathBuf>,
    members: HashSet<PathBuf>,
    undo: Vec<Vec<Pick>>,
    writer: Option<std::sync::mpsc::Sender<WriteCommand>>,
    errors: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub error: Option<String>,
    load_failed: bool,
    pending: bool,
    close_frame: bool,
    closing: Option<(std::sync::mpsc::Receiver<Result<(), String>>, bool)>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(crate) struct Pick {
    pub path: PathBuf,
    pub version: Option<CopyVersion>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(crate) struct CopyVersion {
    pub label: String,
    pub id: String,
    pub digest: u64,
}
/// Validate identities before returning ordered additions; a renamed copy with the
/// same stable ID and edit digest remains the same pick.
pub(crate) fn merge_additions(existing: &[Pick], incoming: &[Pick]) -> Result<Vec<Pick>, String> {
    let mut seen: std::collections::HashMap<(PathBuf, Option<String>), Option<u64>> = existing
        .iter()
        .map(|p| {
            (
                (p.path.clone(), p.version.as_ref().map(|v| v.id.clone())),
                p.version.as_ref().map(|v| v.digest),
            )
        })
        .collect();
    let mut additions = Vec::new();
    for pick in incoming {
        let key = (
            pick.path.clone(),
            pick.version.as_ref().map(|v| v.id.clone()),
        );
        let digest = pick.version.as_ref().map(|v| v.digest);
        if let Some(old) = seen.get(&key) {
            if *old != digest {
                return Err(
                    "A saved copy changed since it was added. Review the existing entry first."
                        .into(),
                );
            }
        } else {
            seen.insert(key, digest);
            additions.push(pick.clone());
        }
    }
    Ok(additions)
}
pub(crate) struct FolderSnapshot {
    pub paths: Vec<PathBuf>,
    pub all: Option<Vec<PathBuf>>,
    pub filter: crate::organize::Filter,
    pub sidecars: Vec<PathBuf>,
    pub stamps: crate::index::Stamps,
    pub selected: usize,
    pub multi: std::collections::BTreeSet<PathBuf>,
    pub scroll: f32,
}
#[derive(Clone)]
pub(crate) enum PathSource {
    WorkingSet,
    Collection(String),
}
impl PathSource {
    pub fn label(&self) -> &str {
        match self {
            Self::WorkingSet => "Working Set",
            Self::Collection(name) => name,
        }
    }
}
#[derive(Clone)]
pub(crate) struct DragPhotos(pub Vec<PathBuf>);
#[derive(Clone)]
pub(crate) struct StripDrag(pub usize);
impl WorkingSet {
    pub fn load() -> Self {
        let mut result = Self::default();
        let Some(file) =
            crate::catalog::location().map(|p| p.with_file_name("working-set.sqlite3"))
        else {
            result.error = Some("Working Set has no local data directory".into());
            result.load_failed = true;
            return result;
        };
        Self::at(file)
    }
    fn at(file: PathBuf) -> Self {
        let mut result = Self::default();
        let open = || -> Result<rusqlite::Connection, String> {
            std::fs::create_dir_all(file.parent().ok_or("Missing data directory")?)
                .map_err(|e| e.to_string())?;
            let db = rusqlite::Connection::open(&file).map_err(|e| e.to_string())?;
            db.execute_batch("CREATE TABLE IF NOT EXISTS working_set (id INTEGER PRIMARY KEY CHECK(id=1), paths TEXT NOT NULL)").map_err(|e| e.to_string())?;
            Ok(db)
        };
        match open() {
            Ok(db) => {
                let loaded: rusqlite::Result<String> =
                    db.query_row("SELECT paths FROM working_set WHERE id=1", [], |r| r.get(0));
                let initial_raw = loaded.as_ref().ok().cloned();
                match loaded {
                    Ok(data) => match serde_json::from_str::<Vec<Pick>>(&data).or_else(|_| {
                        serde_json::from_str::<Vec<PathBuf>>(&data).map(|paths| {
                            paths
                                .into_iter()
                                .map(|path| Pick {
                                    path,
                                    version: None,
                                })
                                .collect()
                        })
                    }) {
                        Ok(picks) => match merge_additions(&[], &picks) {
                            Ok(validated) => result.replace(validated),
                            Err(e) => {
                                result.error = Some(format!("Working Set could not be read: {e}"))
                            }
                        },
                        Err(e) => {
                            result.error = Some(format!("Working Set could not be read: {e}"))
                        }
                    },
                    Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(e) => result.error = Some(format!("Working Set could not be read: {e}")),
                }
                if result.error.is_some() {
                    result.load_failed = true;
                    return result;
                }
                let (tx, rx) = std::sync::mpsc::channel::<WriteCommand>();
                let (errors_tx, errors_rx) = std::sync::mpsc::channel();
                let worker = std::thread::spawn(move || {
                    let mut db = db;
                    let mut expected = initial_raw;
                    let mut last_result = Ok(());
                    while let Ok(command) = rx.recv() {
                        match command {
                            WriteCommand::Flush(reply) => {
                                let _ = reply.send(last_result.clone());
                            }
                            WriteCommand::Save(mut picks) => {
                                let mut flush = None;
                                while let Ok(next) = rx.try_recv() {
                                    match next {
                                        WriteCommand::Save(next) => picks = next,
                                        WriteCommand::Flush(reply) => {
                                            flush = Some(reply);
                                            break;
                                        }
                                    }
                                }
                                last_result = (|| -> Result<(), String> {
                                    use rusqlite::OptionalExtension;
                                    let json =
                                        serde_json::to_string(&picks).map_err(|e| e.to_string())?;
                                    let tx = db
                                        .transaction_with_behavior(
                                            rusqlite::TransactionBehavior::Immediate,
                                        )
                                        .map_err(|e| format!("Working Set not saved: {e}"))?;
                                    let actual: Option<String> = tx
                                        .query_row(
                                            "SELECT paths FROM working_set WHERE id=1",
                                            [],
                                            |r| r.get(0),
                                        )
                                        .optional()
                                        .map_err(|e| format!("Working Set not saved: {e}"))?;
                                    if actual != expected {
                                        return Err("Working Set not saved: another instance changed it. Keep this window open to preserve your unsaved set.".into());
                                    }
                                    let changed = tx.execute("INSERT INTO working_set(id, paths) VALUES(1, ?1) ON CONFLICT(id) DO UPDATE SET paths=excluded.paths", [&json])
                                        .map_err(|e| format!("Working Set not saved: {e}"))?;
                                    if changed != 1 {
                                        return Err("Working Set not saved: database did not update the stored set.".into());
                                    }
                                    tx.commit()
                                        .map_err(|e| format!("Working Set not saved: {e}"))?;
                                    expected = Some(json);
                                    Ok(())
                                })();
                                let _ = errors_tx.send(last_result.clone());
                                if let Some(reply) = flush {
                                    let _ = reply.send(last_result.clone());
                                }
                            }
                        }
                    }
                });
                result.writer = Some(tx);
                result.errors = Some(errors_rx);
                result.worker = Some(worker);
            }
            Err(e) => {
                result.error = Some(format!("Working Set unavailable: {e}"));
                result.load_failed = true;
            }
        }
        result
    }
    pub fn set_close_frame(&mut self, close_frame: bool) {
        self.close_frame = close_frame;
    }
    pub fn unavailable(&self) -> Option<&str> {
        if self.load_failed {
            self.error.as_deref()
        } else {
            None
        }
    }
    pub fn poll(&mut self) {
        if let Some(rx) = &self.errors {
            while let Ok(result) = rx.try_recv() {
                self.error = result.err();
            }
        }
    }
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }
    pub fn contains(&self, path: &Path) -> bool {
        self.members.contains(path)
    }
    fn rebuild(&mut self) {
        self.members.clear();
        let mut seen = HashSet::new();
        self.paths.clear();
        for pick in &self.picks {
            if pick.version.is_none() {
                self.members.insert(pick.path.clone());
            }
            if seen.insert(pick.path.clone()) {
                self.paths.push(pick.path.clone());
            }
        }
    }
    fn replace(&mut self, picks: Vec<Pick>) {
        let mut seen = HashSet::new();
        self.picks = picks
            .into_iter()
            .filter(|p| seen.insert((p.path.clone(), p.version.as_ref().map(|v| v.id.clone()))))
            .collect();
        self.rebuild();
    }
    fn save(&mut self) {
        if let Some(writer) = &self.writer {
            self.pending = true;
            if writer.send(WriteCommand::Save(self.picks.clone())).is_err() {
                self.error = Some("Working Set save worker stopped".into());
            }
        }
    }
    /// Start a close barrier without waiting for the database worker on the UI thread.
    pub fn begin_close(&mut self) -> Result<bool, String> {
        if self.load_failed || !self.pending {
            return Ok(true);
        }
        let writer = self.writer.as_ref().ok_or("Working Set save worker stopped")?;
        let (reply, result) = std::sync::mpsc::channel();
        writer.send(WriteCommand::Flush(reply))
            .map_err(|_| "Working Set save worker stopped".to_owned())?;
        self.closing = Some((result, false));
        Ok(false)
    }

    pub fn close_pending(&self) -> bool {
        self.closing.is_some()
    }

    /// Poll the barrier, retrying the latest snapshot once after a failed save.
    pub fn poll_close(&mut self) -> Option<Result<(), String>> {
        use std::sync::mpsc::TryRecvError;
        let (receiver, retried) = self.closing.as_ref()?;
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Working Set save worker stopped".to_owned()),
        };
        if result.is_err() && !*retried {
            let retry = self.writer.as_ref().ok_or("Working Set save worker stopped".to_owned())
                .and_then(|writer| {
                    writer.send(WriteCommand::Save(self.picks.clone()))
                        .map_err(|_| "Working Set save worker stopped".to_owned())?;
                    let (reply, receiver) = std::sync::mpsc::channel();
                    writer.send(WriteCommand::Flush(reply))
                        .map_err(|_| "Working Set save worker stopped".to_owned())?;
                    Ok(receiver)
                });
            match retry {
                Ok(receiver) => { self.closing = Some((receiver, true)); return None; }
                Err(error) => return Some(self.finish_close(Err(error))),
            }
        }
        Some(self.finish_close(result))
    }

    fn finish_close(&mut self, result: Result<(), String>) -> Result<(), String> {
        self.closing = None;
        self.poll();
        match &result {
            Ok(()) => { self.error = None; self.pending = false; }
            Err(error) => self.error = Some(error.clone()),
        }
        result
    }
    /// Retry the latest snapshot and wait for its actual database result before closing.
    pub fn flush(&mut self) -> Result<(), String> {
        if self.load_failed || !self.pending {
            return Ok(());
        }
        let Some(writer) = &self.writer else {
            return Ok(());
        };
        let saved = (|| {
            let wait = |writer: &std::sync::mpsc::Sender<WriteCommand>| {
                let (reply, result) = std::sync::mpsc::channel();
                writer
                    .send(WriteCommand::Flush(reply))
                    .map_err(|_| "Working Set save worker stopped".to_owned())?;
                result
                    .recv()
                    .map_err(|_| "Working Set save worker stopped".to_owned())?
            };
            match wait(writer) {
                Ok(()) => Ok(()),
                Err(_) => {
                    writer
                        .send(WriteCommand::Save(self.picks.clone()))
                        .map_err(|_| "Working Set save worker stopped".to_owned())?;
                    wait(writer)
                }
            }
        })();
        self.poll();
        match &saved {
            Ok(()) => {
                self.error = None;
                self.pending = false;
            }
            Err(error) => self.error = Some(error.clone()),
        }
        saved
    }
    fn checkpoint(&mut self) {
        if self.undo.len() == 20 {
            self.undo.remove(0);
        }
        self.undo.push(self.picks.clone());
    }
    pub fn add(&mut self, items: &[PathBuf]) -> usize {
        if self.load_failed || self.close_frame {
            return 0;
        }
        let mut seen = HashSet::new();
        let add: Vec<_> = items
            .iter()
            .filter(|p| !self.members.contains(*p) && seen.insert((*p).clone()))
            .cloned()
            .collect();
        if add.is_empty() {
            return 0;
        }
        self.checkpoint();
        let n = add.len();
        self.picks.extend(add.into_iter().map(|path| Pick {
            path,
            version: None,
        }));
        self.rebuild();
        self.save();
        n
    }
    pub fn add_picks(&mut self, picks: &[Pick]) -> Result<usize, String> {
        if self.close_frame {
            return Err("Working Set changes are disabled while closing.".into());
        }
        if let Some(error) = self.unavailable() {
            return Err(error.to_owned());
        }
        let additions = merge_additions(&self.picks, picks)?;
        if additions.is_empty() {
            return Ok(0);
        }
        self.checkpoint();
        let count = additions.len();
        self.picks.extend(additions);
        self.rebuild();
        self.save();
        Ok(count)
    }
    pub fn add_copy(&mut self, path: PathBuf, label: String, id: String, digest: u64) -> bool {
        if self.load_failed || self.close_frame {
            return false;
        }
        if self
            .picks
            .iter()
            .any(|p| p.path == path && p.version.as_ref().is_some_and(|v| v.id == id))
        {
            return false;
        }
        self.checkpoint();
        self.picks.push(Pick {
            path,
            version: Some(CopyVersion { label, id, digest }),
        });
        self.rebuild();
        self.save();
        true
    }
    pub fn toggle(&mut self, items: &[PathBuf]) -> (usize, bool) {
        if self.load_failed || self.close_frame {
            return (0, false);
        }
        if items.is_empty() {
            return (0, false);
        }
        if items.iter().all(|p| self.members.contains(p)) {
            self.checkpoint();
            let remove: HashSet<_> = items.iter().collect();
            let old = self.picks.len();
            self.picks
                .retain(|p| p.version.is_some() || !remove.contains(&p.path));
            let n = old - self.picks.len();
            self.rebuild();
            self.save();
            (n, true)
        } else {
            (self.add(items), false)
        }
    }
    pub fn clear(&mut self) -> usize {
        if self.load_failed || self.close_frame {
            return 0;
        }
        let n = self.picks.len();
        if n > 0 {
            self.checkpoint();
            self.picks.clear();
            self.rebuild();
            self.save();
        }
        n
    }
    pub fn undo(&mut self) -> bool {
        if self.load_failed || self.close_frame {
            return false;
        }
        let Some(picks) = self.undo.pop() else {
            return false;
        };
        self.replace(picks);
        self.save();
        true
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn move_to(&mut self, from: usize, to: usize) {
        if self.load_failed || self.close_frame {
            return;
        }
        if from >= self.picks.len() || to >= self.picks.len() || from == to {
            return;
        }
        self.checkpoint();
        let pick = self.picks.remove(from);
        self.picks.insert(to, pick);
        self.rebuild();
        self.save();
    }
    pub fn locate_master(&mut self, old: &Path, new: PathBuf) -> Result<(), &'static str> {
        if self.load_failed || self.close_frame {
            return Err("Working Set unavailable; changes are disabled.");
        }
        if self
            .picks
            .iter()
            .any(|p| p.path == old && p.version.is_some())
        {
            return Err(
                "This source has named copies. Relink it in the version library first to preserve their identities.",
            );
        }
        // A named copy also occupies its source path, even when its master is
        // not separately present. Relinking onto it would conflate two sources.
        if self.paths.contains(&new) {
            return Err("This file is already in the Working Set.");
        }
        let Some(index) = self
            .picks
            .iter()
            .position(|p| p.path == old && p.version.is_none())
        else {
            return Err("The source is no longer in the Working Set.");
        };
        self.checkpoint();
        self.picks[index].path = new;
        self.rebuild();
        self.save();
        Ok(())
    }
    pub fn remove_at(&mut self, index: usize) -> bool {
        if self.load_failed || self.close_frame {
            return false;
        }
        if index >= self.picks.len() {
            return false;
        }
        self.checkpoint();
        self.picks.remove(index);
        self.rebuild();
        self.save();
        true
    }
}
impl Drop for WorkingSet {
    fn drop(&mut self) {
        self.writer.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> PathBuf {
        s.into()
    }
    #[test]
    fn relink_rejects_a_source_already_present_as_a_named_copy() {
        let mut set = WorkingSet::default();
        set.add(&[p("missing.raw")]);
        set.add_copy(p("other.raw"), "edit".into(), "id".into(), 1);
        let before = set.picks().to_vec();
        assert!(
            set.locate_master(&p("missing.raw"), p("other.raw"))
                .is_err()
        );
        assert_eq!(set.picks(), before);
    }
    #[test]
    fn mixed_selection_adds_missing_then_removes_together_and_undoes() {
        let mut set = WorkingSet::default();
        assert_eq!(set.add(&[p("b"), p("a"), p("b")]), 2);
        assert_eq!(set.toggle(&[p("a"), p("c")]), (1, false));
        assert_eq!(set.paths(), &[p("b"), p("a"), p("c")]);
        assert_eq!(set.toggle(&[p("a"), p("c")]), (2, true));
        assert!(set.undo());
        assert_eq!(set.paths(), &[p("b"), p("a"), p("c")]);
        set.move_to(2, 0);
        assert_eq!(set.paths(), &[p("c"), p("b"), p("a")]);
        assert!(set.undo());
        assert_eq!(set.paths(), &[p("b"), p("a"), p("c")]);
    }
    #[test]
    fn persistence_flushes_latest_order_on_drop() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-working-set-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let mut set = WorkingSet::at(path.clone());
            assert!(set.error.is_none());
            set.add(&[p("one"), p("missing"), p("two")]);
            set.move_to(2, 0);
        }
        {
            let set = WorkingSet::at(path.clone());
            assert_eq!(set.paths(), &[p("two"), p("one"), p("missing")]);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn conflicting_persisted_copy_identities_are_not_silently_discarded() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-working-set-conflict-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pick = Pick {
            path: p("photo.raw"),
            version: Some(CopyVersion {
                label: "edit".into(),
                id: "same-id".into(),
                digest: 1,
            }),
        };
        let mut conflicting = pick.clone();
        conflicting.version.as_mut().unwrap().digest = 2;
        let original = serde_json::to_string(&vec![pick, conflicting]).unwrap();
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE working_set (id INTEGER PRIMARY KEY, paths TEXT NOT NULL)",
            )
            .unwrap();
            db.execute("INSERT INTO working_set VALUES(1, ?1)", [&original])
                .unwrap();
        }
        {
            let mut set = WorkingSet::at(path.clone());
            assert!(set.error.as_deref().unwrap().contains("changed since"));
            assert_eq!(set.add(&[p("another.raw")]), 0);
            assert!(
                set.add_picks(&[Pick {
                    path: p("another.raw"),
                    version: None
                }])
                .is_err()
            );
            assert!(!set.add_copy(p("another.raw"), "edit".into(), "id".into(), 1));
            assert_eq!(set.toggle(&[p("another.raw")]), (0, false));
            assert!(set.picks().is_empty());
        }
        let db = rusqlite::Connection::open(&path).unwrap();
        let stored: String = db
            .query_row("SELECT paths FROM working_set WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, original);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn untouched_second_instance_does_not_overwrite_newer_working_set() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-two-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut first = WorkingSet::at(path.clone());
        let mut untouched = WorkingSet::at(path.clone());
        first.add(&[p("new.raw")]);
        first.flush().unwrap();
        untouched.flush().unwrap();
        drop(first);
        drop(untouched);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("new.raw")]);
        drop(reopened);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn acknowledged_async_save_is_not_rewritten_after_another_instance_saves() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-two-edited-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut first = WorkingSet::at(path.clone());
        first.add(&[p("x.raw")]);
        // Observe the first writer completing without clearing its pending flag.
        let db = rusqlite::Connection::open(&path).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let stored: rusqlite::Result<String> =
                db.query_row("SELECT paths FROM working_set WHERE id=1", [], |r| r.get(0));
            if stored.as_deref().is_ok_and(|s| s.contains("x.raw")) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut second = WorkingSet::at(path.clone());
        second.add(&[p("y.raw")]);
        second.flush().unwrap();
        first.flush().unwrap();
        drop(first);
        drop(second);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("x.raw"), p("y.raw")]);
        drop(reopened);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_write_retry_does_not_overwrite_another_instances_newer_set() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-conflict-retry-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut first = WorkingSet::at(path.clone());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TRIGGER reject_working_set BEFORE INSERT ON working_set BEGIN SELECT RAISE(FAIL, 'test failure'); END;").unwrap();
        first.add(&[p("unsaved.raw")]);
        assert!(first.flush().is_err());
        db.execute_batch("DROP TRIGGER reject_working_set").unwrap();
        let mut second = WorkingSet::at(path.clone());
        second.add(&[p("newer.raw")]);
        second.flush().unwrap();
        assert!(
            first
                .flush()
                .unwrap_err()
                .contains("another instance changed")
        );
        assert_eq!(first.paths(), &[p("unsaved.raw")]);
        drop(first);
        drop(second);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("newer.raw")]);
        drop(reopened);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn ignored_database_write_is_not_reported_as_saved() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-ignore-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut set = WorkingSet::at(path.clone());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TRIGGER ignore_working_set BEFORE INSERT ON working_set BEGIN SELECT RAISE(IGNORE); END;").unwrap();
        set.add(&[p("unsaved.raw")]);
        assert!(set.flush().unwrap_err().contains("did not update"));
        assert_eq!(set.paths(), &[p("unsaved.raw")]);
        drop(set);
        let count: i64 = db
            .query_row("SELECT count(*) FROM working_set", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn close_flush_reports_failure_then_retries_latest_snapshot() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-close-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut set = WorkingSet::at(path.clone());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TRIGGER reject_working_set BEFORE INSERT ON working_set BEGIN SELECT RAISE(FAIL, 'test failure'); END;").unwrap();
        set.add(&[p("unsaved.raw")]);
        assert!(set.flush().is_err());
        assert_eq!(set.picks()[0].path, p("unsaved.raw"));
        assert!(set.error.is_some());
        db.execute_batch("DROP TRIGGER reject_working_set").unwrap();
        set.flush().unwrap();
        assert!(set.error.is_none());
        drop(set);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("unsaved.raw")]);
        drop(reopened);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    fn await_close(set: &mut WorkingSet) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(result) = set.poll_close() { return result; }
            assert!(std::time::Instant::now() < deadline, "close barrier timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn closing_frame_rejects_mutations_then_unblocks_after_cancellation() {
        let mut set = WorkingSet::default();
        set.add(&[p("existing.raw")]);
        set.set_close_frame(true);
        assert_eq!(set.toggle(&[p("new.raw")]), (0, false));
        assert_eq!(set.clear(), 0);
        assert!(!set.remove_at(0));
        assert!(set.add_picks(&[Pick { path: p("other.raw"), version: None }]).is_err());
        assert_eq!(set.paths(), &[p("existing.raw")]);
        set.set_close_frame(false);
        assert_eq!(set.add(&[p("new.raw")]), 1);
    }

    #[test]
    fn close_barrier_does_not_wait_for_locked_database() {
        let path = std::env::temp_dir().join(format!("fastbridge-async-close-{}-{}.sqlite3", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let mut set = WorkingSet::at(path.clone());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        set.add(&[p("locked.raw")]);
        let started = std::time::Instant::now();
        assert_eq!(set.begin_close(), Ok(false));
        assert!(set.poll_close().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        db.execute_batch("COMMIT").unwrap();
        await_close(&mut set).unwrap();
        assert!(!set.close_pending());
        drop(set);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("locked.raw")]);
        drop(reopened);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn close_barrier_failure_can_be_retried_after_repair() {
        let path = std::env::temp_dir().join(format!("fastbridge-async-retry-{}-{}.sqlite3", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let mut set = WorkingSet::at(path.clone());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TRIGGER reject_working_set BEFORE INSERT ON working_set BEGIN SELECT RAISE(FAIL, 'test failure'); END;").unwrap();
        set.add(&[p("retry.raw")]);
        assert_eq!(set.begin_close(), Ok(false));
        assert!(await_close(&mut set).is_err());
        assert_eq!(set.paths(), &[p("retry.raw")]);
        db.execute_batch("DROP TRIGGER reject_working_set").unwrap();
        assert_eq!(set.begin_close(), Ok(false));
        await_close(&mut set).unwrap();
        drop(set);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("retry.raw")]);
        drop(reopened);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn close_barrier_preserves_other_instance_and_reports_conflict() {
        let path = std::env::temp_dir().join(format!("fastbridge-async-conflict-{}-{}.sqlite3", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let mut first = WorkingSet::at(path.clone());
        let mut second = WorkingSet::at(path.clone());
        first.add(&[p("first.raw")]);
        first.flush().unwrap();
        second.add(&[p("second.raw")]);
        assert_eq!(second.begin_close(), Ok(false));
        assert!(await_close(&mut second).unwrap_err().contains("another instance"));
        assert_eq!(second.paths(), &[p("second.raw")]);
        drop(first);
        drop(second);
        let reopened = WorkingSet::at(path.clone());
        assert_eq!(reopened.paths(), &[p("first.raw")]);
        drop(reopened);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn unavailable_database_blocks_mutations() {
        let path = std::env::temp_dir();
        let mut set = WorkingSet::at(path);
        assert!(set.unavailable().is_some());
        assert_eq!(set.add(&[p("photo.raw")]), 0);
        assert!(
            set.add_picks(&[Pick {
                path: p("photo.raw"),
                version: None
            }])
            .is_err()
        );
        assert!(!set.add_copy(p("photo.raw"), "edit".into(), "id".into(), 1));
        assert!(set.picks().is_empty());
        let mut library = crate::collections::Library::default();
        library.create("existing", &[p("kept.raw")]).unwrap();
        assert!(library.create_from_working_set("new", &set).is_err());
        assert!(library.add_from_working_set("existing", &set).is_err());
        assert!(!library.items.contains_key("new"));
        assert_eq!(library.items["existing"], [p("kept.raw")]);
    }

    #[test]
    fn ordered_set_scale_smoke() {
        for count in [0, 50, 500, 5000] {
            let entries: Vec<_> = (0..count)
                .map(|i| p(&format!("offline/photo-{i:05}.raw")))
                .collect();
            let mut set = WorkingSet::default();
            let start = std::time::Instant::now();
            assert_eq!(set.add(&entries), count);
            let add = start.elapsed();
            let start = std::time::Instant::now();
            assert!(entries.iter().all(|p| set.contains(p)));
            let lookup = start.elapsed();
            assert_eq!(set.paths(), entries.as_slice());
            println!(
                "{count} entries: add {:.3} ms; all lookups {:.3} ms",
                add.as_secs_f64() * 1000.,
                lookup.as_secs_f64() * 1000.
            );
        }
    }

    #[test]
    fn copies_and_masters_are_distinct_and_undo_preserves_order() {
        let mut set = WorkingSet::default();
        let master = p("photo.raw");
        set.add(&[master.clone()]);
        assert!(set.add_copy(
            master.clone(),
            "Black and white".into(),
            "copy-id".into(),
            42
        ));
        assert!(!set.add_copy(master.clone(), "renamed".into(), "copy-id".into(), 42));
        assert_eq!(set.picks().len(), 2);
        assert_eq!(set.paths(), &[master.clone()]);
        assert_eq!(set.toggle(&[master.clone()]), (1, true));
        assert_eq!(set.picks().len(), 1);
        assert!(!set.contains(&master));
        assert_eq!(set.picks()[0].version.as_ref().unwrap().id, "copy-id");
        assert!(set.undo());
        assert_eq!(set.picks().len(), 2);
    }

    #[test]
    fn legacy_list_migrates_and_saved_copy_survives_restart() {
        let path = std::env::temp_dir().join(format!(
            "fastbridge-working-set-legacy-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE working_set (id INTEGER PRIMARY KEY, paths TEXT NOT NULL)",
            )
            .unwrap();
            db.execute(
                "INSERT INTO working_set VALUES(1, ?1)",
                [serde_json::to_string(&vec![p("old.raw")]).unwrap()],
            )
            .unwrap();
        }
        {
            let mut set = WorkingSet::at(path.clone());
            assert_eq!(set.paths(), &[p("old.raw")]);
            assert!(set.add_copy(p("old.raw"), "copy".into(), "stable-id".into(), 17));
        }
        {
            let set = WorkingSet::at(path.clone());
            assert_eq!(set.picks().len(), 2);
            let version = set.picks()[1].version.as_ref().unwrap();
            assert_eq!(
                (&*version.label, &*version.id, version.digest),
                ("copy", "stable-id", 17)
            );
        }
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn locate_refuses_copy_identity_and_undoes_master_relink() {
        let mut set = WorkingSet::default();
        set.add(&[p("old.raw")]);
        assert!(set.add_copy(p("old.raw"), "copy".into(), "id".into(), 1));
        assert!(set.locate_master(&p("old.raw"), p("new.raw")).is_err());
        assert_eq!(set.picks()[1].version.as_ref().unwrap().id, "id");
        set.remove_at(1);
        assert!(set.locate_master(&p("old.raw"), p("new.raw")).is_ok());
        assert_eq!(set.paths(), &[p("new.raw")]);
        assert!(set.undo());
        assert_eq!(set.paths(), &[p("old.raw")]);
    }
}
