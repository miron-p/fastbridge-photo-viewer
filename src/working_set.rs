use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// One ordered list of references; membership never owns or changes source files.
#[derive(Default)]
pub(crate) struct WorkingSet {
    picks: Vec<Pick>,
    paths: Vec<PathBuf>,
    members: HashSet<PathBuf>,
    undo: Vec<Vec<Pick>>,
    writer: Option<std::sync::mpsc::Sender<Vec<Pick>>>,
    errors: Option<std::sync::mpsc::Receiver<String>>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub error: Option<String>,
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
                        Ok(picks) => result.replace(picks),
                        Err(e) => {
                            result.error = Some(format!("Working Set could not be read: {e}"))
                        }
                    },
                    Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(e) => result.error = Some(format!("Working Set could not be read: {e}")),
                }
                if result.error.is_some() {
                    return result;
                }
                let (tx, rx) = std::sync::mpsc::channel::<Vec<Pick>>();
                let (errors_tx, errors_rx) = std::sync::mpsc::channel();
                let worker = std::thread::spawn(move || {
                    while let Ok(mut paths) = rx.recv() {
                        while let Ok(next) = rx.try_recv() {
                            paths = next;
                        }
                        let saved = serde_json::to_string(&paths).map_err(|e| e.to_string()).and_then(|json|
                            db.execute("INSERT INTO working_set(id, paths) VALUES(1, ?1) ON CONFLICT(id) DO UPDATE SET paths=excluded.paths", [&json]).map(|_| ()).map_err(|e| e.to_string()));
                        if let Err(e) = saved {
                            let _ = errors_tx.send(format!("Working Set not saved: {e}"));
                        }
                    }
                });
                result.writer = Some(tx);
                result.errors = Some(errors_rx);
                result.worker = Some(worker);
            }
            Err(e) => result.error = Some(format!("Working Set unavailable: {e}")),
        }
        result
    }
    pub fn poll(&mut self) {
        if let Some(rx) = &self.errors {
            while let Ok(e) = rx.try_recv() {
                self.error = Some(e);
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
            if writer.send(self.picks.clone()).is_err() {
                self.error = Some("Working Set save worker stopped".into());
            }
        }
    }
    fn checkpoint(&mut self) {
        if self.undo.len() == 20 {
            self.undo.remove(0);
        }
        self.undo.push(self.picks.clone());
    }
    pub fn add(&mut self, items: &[PathBuf]) -> usize {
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
        if self
            .picks
            .iter()
            .any(|p| p.path == old && p.version.is_some())
        {
            return Err(
                "This source has named copies. Relink it in the version library first to preserve their identities.",
            );
        }
        if self.members.contains(&new) {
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
