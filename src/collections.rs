//! Named, ordered snapshots of photo paths. Originals and catalog marks are untouched.
use crate::desk;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

const KEY: &str = "collections_v1";
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Library {
    pub(crate) items: BTreeMap<String, Vec<PathBuf>>,
    #[serde(default)]
    pub(crate) snapshots: BTreeMap<String, Vec<crate::working_set::Pick>>,
}
impl Library {
    fn matching(&self, name: &str) -> Option<String> {
        self.items
            .keys()
            .find(|k| k.to_lowercase() == name.to_lowercase())
            .cloned()
    }
    pub(crate) fn create(&mut self, name: &str, paths: &[PathBuf]) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 500 || name.chars().any(char::is_control) {
            return Err("Enter a collection name (up to 500 characters).".into());
        }
        if self.matching(name).is_some() {
            return Err("A collection with that name already exists.".into());
        }
        self.items.insert(name.to_string(), unique(paths));
        Ok(())
    }
    pub(crate) fn ordered(&self, name: &str) -> Vec<crate::working_set::Pick> {
        let Some(key) = self.matching(name) else {
            return Vec::new();
        };
        self.snapshots.get(&key).cloned().unwrap_or_else(|| {
            self.items[&key]
                .iter()
                .cloned()
                .map(|path| crate::working_set::Pick {
                    path,
                    version: None,
                })
                .collect()
        })
    }
    pub(crate) fn create_from_working_set(
        &mut self,
        name: &str,
        set: &crate::working_set::WorkingSet,
    ) -> Result<(), String> {
        if let Some(error) = set.unavailable() {
            return Err(error.to_owned());
        }
        self.create_snapshot(name, set.picks())
    }
    pub(crate) fn add_from_working_set(
        &mut self,
        name: &str,
        set: &crate::working_set::WorkingSet,
    ) -> Result<usize, String> {
        if let Some(error) = set.unavailable() {
            return Err(error.to_owned());
        }
        self.add_snapshot(name, set.picks())
    }
    pub(crate) fn create_snapshot(
        &mut self,
        name: &str,
        picks: &[crate::working_set::Pick],
    ) -> Result<(), String> {
        // Apply the same identity and digest checks used when adding to an
        // existing collection, before creating anything in the library.
        let picks = crate::working_set::merge_additions(&[], picks)?;
        let paths: Vec<_> = picks.iter().map(|p| p.path.clone()).collect();
        self.create(name, &paths)?;
        let key = self.matching(name.trim()).unwrap();
        self.snapshots.insert(key, picks);
        Ok(())
    }
    pub(crate) fn add_snapshot(
        &mut self,
        name: &str,
        picks: &[crate::working_set::Pick],
    ) -> Result<usize, String> {
        let key = self.matching(name).ok_or("Collection no longer exists.")?;
        let mut current = self.ordered(&key);
        let additions = crate::working_set::merge_additions(&current, picks)?;
        let n = additions.len();
        current.extend(additions);
        let paths: Vec<_> = current.iter().map(|p| p.path.clone()).collect();
        self.items.insert(key.clone(), unique(&paths));
        self.snapshots.insert(key, current);
        Ok(n)
    }
    pub(crate) fn add(&mut self, name: &str, paths: &[PathBuf]) -> usize {
        let Some(key) = self.matching(name) else {
            return 0;
        };
        let dest = self.items.get_mut(&key).unwrap();
        let mut seen: HashSet<_> = dest.iter().cloned().collect();
        let before = dest.len();
        dest.extend(paths.iter().filter(|p| seen.insert((*p).clone())).cloned());
        let mut n = dest.len() - before;
        if let Some(snapshot) = self.snapshots.get_mut(&key) {
            let start = snapshot.len();
            let mut existing: HashSet<_> = snapshot
                .iter()
                .filter(|p| p.version.is_none())
                .map(|p| p.path.clone())
                .collect();
            snapshot.extend(
                paths
                    .iter()
                    .filter(|p| existing.insert((*p).clone()))
                    .cloned()
                    .map(|path| crate::working_set::Pick {
                        path,
                        version: None,
                    }),
            );
            n = snapshot.len() - start;
        }
        n
    }
    pub(crate) fn remove(&mut self, name: &str, paths: &[PathBuf]) -> usize {
        let Some(key) = self.matching(name) else {
            return 0;
        };
        let dest = self.items.get_mut(&key).unwrap();
        let remove: HashSet<_> = paths.iter().collect();
        let before = dest.len();
        dest.retain(|p| !remove.contains(p));
        if let Some(snapshot) = self.snapshots.get_mut(&key) {
            snapshot.retain(|p| !remove.contains(&p.path));
        }
        before - dest.len()
    }
    pub(crate) fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if new.is_empty() || new.len() > 500 || new.chars().any(char::is_control) {
            return Err("Enter a valid collection name.".into());
        }
        let key = self.matching(old).ok_or("Collection no longer exists.")?;
        if self.matching(new).is_some_and(|existing| existing != key) {
            return Err("A collection with that name already exists.".into());
        }
        let paths = self.items.remove(&key).unwrap();
        self.items.insert(new.into(), paths);
        if let Some(snapshot) = self.snapshots.remove(&key) {
            self.snapshots.insert(new.into(), snapshot);
        }
        Ok(())
    }
    pub(crate) fn delete(&mut self, name: &str) {
        if let Some(key) = self.matching(name) {
            self.items.remove(&key);
            self.snapshots.remove(&key);
        }
    }
    pub(crate) fn save(&self) -> Result<(), String> {
        desk::db().and_then(|db| desk::put(&db, KEY, self))
    }
}
fn unique(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .iter()
        .filter(|p| seen.insert((*p).clone()))
        .cloned()
        .collect()
}
fn load_from(db: &Connection) -> Result<Library, String> {
    let value: Option<String> = db
        .query_row("SELECT v FROM browser04 WHERE k=?", [KEY], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(value) = value {
        return serde_json::from_str(&value).map_err(|e| e.to_string());
    }
    // Legacy path bytes are UTF-8 for ordinary Windows paths. Fail rather than silently
    // discard a non-Unicode path; the old assignments remain available in marks.
    let mut library = Library::default();
    let mut names_by_lower = HashMap::<String, String>::new();
    let mut q = db
        .prepare("SELECT path,collections FROM marks WHERE collections <> '' ORDER BY path")
        .map_err(|e| e.to_string())?;
    let mut rows = q.query([]).map_err(|e| e.to_string())?;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let path: Vec<u8> = row.get(0).map_err(|e| e.to_string())?;
        let path = PathBuf::from(String::from_utf8(path).map_err(|_| "A legacy collection contains a non-Unicode path. Its catalog entries were preserved.".to_string())?);
        let names: String = row.get(1).map_err(|e| e.to_string())?;
        for name in names.lines().filter(|n| !n.is_empty()) {
            let canonical = names_by_lower
                .entry(name.to_lowercase())
                .or_insert_with(|| name.to_owned());
            library
                .items
                .entry(canonical.clone())
                .or_default()
                .push(path.clone());
        }
    }
    for paths in library.items.values_mut() {
        *paths = unique(paths);
    }
    desk::put(db, KEY, &library)?;
    Ok(library)
}
pub(crate) fn load() -> Result<Library, String> {
    desk::db().and_then(|db| load_from(&db))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_folder_snapshot_is_ordered_and_independent() {
        let a = PathBuf::from("one/a.nef");
        let b = PathBuf::from("two/b.nef");
        let mut lib = Library::default();
        lib.create("Prints", &[a.clone()]).unwrap();
        assert_eq!(lib.add("prints", &[a.clone(), b.clone()]), 1);
        assert_eq!(lib.items["Prints"], [a.clone(), b.clone()]);
        assert_eq!(lib.remove("Prints", std::slice::from_ref(&a)), 1);
        assert_eq!(lib.items["Prints"], [b]);
        assert!(lib.create("prints", &[]).is_err());
        lib.rename("Prints", "Selected").unwrap();
        assert_eq!(lib.items["Selected"], [PathBuf::from("two/b.nef")]);
        lib.delete("selected");
        assert!(lib.items.is_empty());
    }
    #[test]
    fn legacy_migrates_once_and_does_not_resurrect_removals() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE marks(path BLOB,collections TEXT NOT NULL);").unwrap();
        db.execute(
            "INSERT INTO marks VALUES (?,?)",
            rusqlite::params![
                crate::catalog::key(std::path::Path::new("one/a.nef")),
                "Prints\nTravel"
            ],
        )
        .unwrap();
        let mut lib = load_from(&db).unwrap();
        assert_eq!(lib.items["Prints"], [PathBuf::from("one/a.nef")]);
        lib.remove("prints", &[PathBuf::from("one/a.nef")]);
        desk::put(&db, KEY, &lib).unwrap();
        assert!(load_from(&db).unwrap().items["Prints"].is_empty());
        assert_eq!(load_from(&db).unwrap().items["Travel"].len(), 1);
    }
    #[test]
    fn copies_roundtrip_in_order_across_folders_and_delete_independently() {
        use crate::working_set::{CopyVersion, Pick, WorkingSet};
        let master = Pick {
            path: "one/a.raw".into(),
            version: None,
        };
        let copy = Pick {
            path: master.path.clone(),
            version: Some(CopyVersion {
                label: "B&W".into(),
                id: "stable".into(),
                digest: 42,
            }),
        };
        let other = Pick {
            path: "two/b.raw".into(),
            version: None,
        };
        let original = vec![master.clone(), copy.clone(), other.clone()];
        let mut lib = Library::default();
        lib.create_snapshot("Shoot", &original).unwrap();
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE marks(path BLOB,collections TEXT NOT NULL);").unwrap();
        desk::put(&db, KEY, &lib).unwrap();
        let mut restored = load_from(&db).unwrap();
        assert_eq!(restored.ordered("shoot"), original);
        assert_eq!(
            restored.items["Shoot"],
            [master.path.clone(), other.path.clone()]
        );
        let mut working = WorkingSet::default();
        assert_eq!(working.add_picks(&restored.ordered("Shoot")).unwrap(), 3);
        restored.remove("Shoot", &[master.path.clone()]);
        assert_eq!(restored.ordered("Shoot"), [other.clone()]);
        assert_eq!(working.picks(), original);
        restored.delete("Shoot");
        assert!(restored.items.is_empty());
        assert!(restored.snapshots.is_empty());
        assert_eq!(working.picks(), original);
    }
    #[test]
    fn conflicting_copy_identity_is_rejected_without_partial_changes() {
        use crate::working_set::{CopyVersion, Pick, WorkingSet};
        let copy = Pick {
            path: "a.raw".into(),
            version: Some(CopyVersion {
                label: "one".into(),
                id: "id".into(),
                digest: 1,
            }),
        };
        let mut changed = copy.clone();
        changed.version.as_mut().unwrap().digest = 2;
        let mut lib = Library::default();
        lib.create_snapshot("A", &[copy.clone()]).unwrap();
        let extra = Pick {
            path: "b.raw".into(),
            version: None,
        };
        assert!(
            lib.add_snapshot("A", &[extra.clone(), changed.clone()])
                .is_err()
        );
        assert_eq!(lib.ordered("A"), [copy.clone()]);
        let mut set = WorkingSet::default();
        set.add_picks(&[copy.clone()]).unwrap();
        assert!(set.add_picks(&[extra, changed]).is_err());
        assert_eq!(set.picks(), &[copy]);
    }
    #[test]
    fn new_snapshot_deduplicates_and_rejects_conflicting_copies_atomically() {
        use crate::working_set::{CopyVersion, Pick};
        let copy = Pick {
            path: "shoot/portrait.CR2".into(),
            version: Some(CopyVersion {
                label: "Print".into(),
                id: "copy-1".into(),
                digest: 1,
            }),
        };
        let mut changed = copy.clone();
        changed.version.as_mut().unwrap().digest = 2;
        let mut lib = Library::default();
        assert!(
            lib.create_snapshot("Conflict", &[copy.clone(), changed])
                .is_err()
        );
        assert!(lib.items.is_empty());
        assert!(lib.snapshots.is_empty());
        lib.create_snapshot("Prints", &[copy.clone(), copy.clone()])
            .unwrap();
        assert_eq!(lib.ordered("Prints"), [copy]);
    }

    #[test]
    #[ignore = "requires FASTBRIDGE_PHOTO_FIXTURES with 000.CR2 and 001.NEF"]
    fn real_photo_paths_survive_collection_working_set_and_search() {
        use crate::working_set::WorkingSet;
        let root =
            PathBuf::from(std::env::var_os("FASTBRIDGE_PHOTO_FIXTURES").expect("fixture folder"));
        let photos = [root.join("000.CR2"), root.join("001.NEF")];
        for photo in &photos {
            assert!(photo.is_file(), "missing fixture: {}", photo.display());
            assert!(std::fs::metadata(photo).unwrap().len() > 0);
        }
        let originals: Vec<_> = photos.iter().map(|p| std::fs::read(p).unwrap()).collect();
        let mut set = WorkingSet::default();
        assert_eq!(set.add(&photos), 2);
        let mut lib = Library::default();
        lib.create_snapshot("Real RAWs", set.picks()).unwrap();
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE marks(path BLOB,collections TEXT NOT NULL);").unwrap();
        desk::put(&db, KEY, &lib).unwrap();
        let restored = load_from(&db).unwrap();
        let mut reopened = WorkingSet::default();
        assert_eq!(
            reopened.add_picks(&restored.ordered("Real RAWs")).unwrap(),
            2
        );
        assert_eq!(reopened.paths(), &photos);
        let mut filter = crate::organize::Filter::default();
        filter.text = "001.nef".into();
        let basic = crate::organize::Filter::default();
        let facts = crate::order::Facts::default();
        let mark = crate::catalog::Mark::default();
        assert!(!filter.matches_search(&basic, &photos[0], &mark, &facts, false));
        assert!(filter.matches_search(&basic, &photos[1], &mark, &facts, false));
        for (photo, original) in photos.iter().zip(originals) {
            assert_eq!(std::fs::read(photo).unwrap(), original);
        }
    }
}
