//! The catalog is user data. It never lives in the disposable proxy cache.
use crate::egui;
use rusqlite::{Connection, params};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Mark {
    pub mask: u8,
    pub stars: u8,
    pub reject: bool,
    pub pick: bool,
    pub external_flag_conflict: bool,
    pub label: String,
    pub keywords: Vec<String>,
    pub collections: Vec<String>,
}
impl Mark {
    pub fn set_stars(&mut self, stars: u8) {
        self.stars = stars.min(5);
        self.reject = false;
        self.mask |= 3;
    }
    pub fn set_reject(&mut self, reject: bool) {
        if self.reject || reject { self.stars = 0; self.mask |= 1; }
        self.reject = reject;
        if reject { self.pick = false; self.mask |= 16; }
        self.mask |= 2;
    }
    pub fn rating(&self) -> i8 { if self.reject { -1 } else { self.stars as i8 } }
    pub fn set_flag(&mut self, flag: u8) {
        match flag {
            1 => { if self.reject { self.set_reject(false); } else { self.mask |= 2; } self.pick = true; }
            2 => self.set_reject(true),
            _ => { if self.reject { self.set_reject(false); } else { self.mask |= 2; } self.pick = false; }
        }
        self.mask |= 16;
    }
    pub fn edited(&mut self, old: &Self) {
        if old.stars != self.stars {
            self.mask |= 1;
        }
        if old.reject != self.reject {
            self.mask |= 2;
        }
        if old.pick != self.pick {
            self.mask |= 16;
        }
        if old.label != self.label {
            self.mask |= 4;
        }
        if old.keywords != self.keywords {
            self.mask |= 8;
        }
    }
    pub fn inherit(&mut self, source: &Self) {
        self.external_flag_conflict = source.external_flag_conflict;
        if self.mask & 1 == 0 {
            self.stars = source.stars;
        }
        if self.mask & 2 == 0 {
            self.reject = source.reject;
        }
        if self.mask & 16 == 0 {
            self.pick = source.pick;
        }
        if self.mask & 4 == 0 {
            self.label.clone_from(&source.label);
        }
        if self.mask & 8 == 0 {
            self.keywords.clone_from(&source.keywords);
        }
        // Legacy rows could store stars and rejection independently. A local
        // rating edit wins over an inherited rejection; otherwise rejection
        // displays as the single rating -1 without resurrecting old stars.
        if self.reject && self.mask & 3 == 1 {
            self.reject = false;
        } else if self.reject {
            self.stars = 0;
            self.pick = false;
        }
    }
}
pub type Rows = HashMap<Vec<u8>, Mark>;
#[test]
fn rating_actions_keep_rejection_and_stars_exclusive() {
    let mut m = Mark::default();
    m.set_flag(1);
    m.set_stars(4);
    assert_eq!((m.stars, m.reject, m.pick), (4, false, true));
    m.set_reject(true);
    assert_eq!((m.stars, m.reject, m.pick), (0, true, false));
    m.set_stars(3);
    assert_eq!((m.stars, m.reject), (3, false));
    assert_eq!(m.mask & 3, 3);
    m.set_reject(true);
    m.set_stars(0);
    assert_eq!((m.stars, m.reject), (0, false));
    m.set_flag(1);
    m.set_stars(5);
    m.set_flag(0);
    assert_eq!((m.stars, m.reject, m.pick), (5, false, false));
    let mut legacy = Mark { stars: 4, reject: true, ..Default::default() };
    legacy.set_flag(1);
    assert_eq!((legacy.stars, legacy.reject, legacy.pick), (0, false, true));
    let mut pending = Mark::default();
    pending.set_reject(false);
    pending.inherit(&Mark { stars: 4, ..Default::default() });
    assert_eq!((pending.stars, pending.reject), (4, false));
}
pub fn key(p: &Path) -> &[u8] {
    p.as_os_str().as_encoded_bytes()
}

pub fn add(list: &mut Vec<String>, input: &str) {
    for entry in input.split([',', '\n', '\r']) {
        let value = entry.trim();
        if !value.is_empty()
            && !list
                .iter()
                .any(|a| a.to_lowercase() == value.to_lowercase())
        {
            list.push(value.to_owned());
        }
    }
}
pub fn set_xmp(db: &Path, enabled: bool) -> std::io::Result<()> {
    let path = db.with_file_name("xmp.disabled");
    if enabled {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    } else {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(|_| ())
    }
}
pub fn location() -> Option<PathBuf> {
    let home = std::env::var_os("GRAINSTRIDE_DATA_HOME")
        .or_else(crate::portable::data)
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h).join(if cfg!(target_os = "macos") {
                    "Library/Application Support"
                } else {
                    ".local/share"
                })
            })
        })?;
    Some(home.join("Grainstride").join("catalog.sqlite3"))
}
pub(crate) fn connect(path: &Path, flags: rusqlite::OpenFlags) -> rusqlite::Result<Connection> {
    // Leave room for SQLite journal suffixes as well as the database itself.
    #[cfg(windows)]
    if path.as_os_str().len() >= 240 {
        let extended = path
            .parent()
            .and_then(|parent| parent.canonicalize().ok())
            .zip(path.file_name())
            .map(|(dir, name)| dir.join(name))
            .ok_or_else(|| rusqlite::Error::InvalidPath(path.to_owned()))?;
        return Connection::open_with_flags_and_vfs(extended, flags, "win32-longpath");
    }
    Connection::open_with_flags(path, flags)
}

pub fn open(path: &Path) -> Result<Connection, String> {
    std::fs::create_dir_all(path.parent().ok_or("Missing catalog directory")?)
        .map_err(|e| e.to_string())?;
    let db = connect(path, rusqlite::OpenFlags::default()).map_err(|e| e.to_string())?;
    db.execute_batch("PRAGMA cache_size=-2048; PRAGMA synchronous=FULL; PRAGMA busy_timeout=2000;
 CREATE TABLE IF NOT EXISTS marks(path BLOB PRIMARY KEY,folder BLOB NOT NULL,stars INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),reject INTEGER NOT NULL,label TEXT NOT NULL,keywords TEXT NOT NULL,collections TEXT NOT NULL,mask INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE IF NOT EXISTS browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL); CREATE INDEX IF NOT EXISTS by_folder ON marks(folder);").map_err(|e|e.to_string())?;
    db.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let migration = (|| -> Result<(), String> {
    let has_pick = {
        let mut columns = db.prepare("PRAGMA table_info(marks)").map_err(|e| e.to_string())?;
        let names = columns.query_map([], |row| row.get::<_, String>(1)).map_err(|e| e.to_string())?;
        let mut found = false;
        for name in names { if name.map_err(|e| e.to_string())? == "pick" { found = true; } }
        found
    };
    if !has_pick {
        db.execute("ALTER TABLE marks ADD COLUMN pick INTEGER NOT NULL DEFAULT 0", []).map_err(|e| e.to_string())?;
    }
    Ok(())
    })();
    match migration {
        Ok(()) => db.execute_batch("COMMIT").map_err(|e| e.to_string())?,
        Err(e) => { let _ = db.execute_batch("ROLLBACK"); return Err(e); }
    }
    Ok(db)
}
fn save(db: &Connection, p: &Path, m: Option<&Mark>) -> rusqlite::Result<()> {
    if let Some(m) = m {
        let mut m = m.clone();
        m.inherit(&Mark::default());
        db.execute("INSERT OR REPLACE INTO marks(path,folder,stars,reject,label,keywords,collections,mask,pick) VALUES(?,?,?,?,?,?,?,?,?)",params![key(p),key(p.parent().unwrap_or(Path::new(""))),m.stars,m.reject,m.label,m.keywords.join("\n"),m.collections.join("\n"),m.mask,m.pick])?;
    } else {
        db.execute("DELETE FROM marks WHERE path=?", [key(p)])?;
    }
    Ok(())
}
fn load(db: &Connection, dirs: Vec<PathBuf>) -> rusqlite::Result<Rows> {
    let mut rows = Rows::new();
    let mut q = db.prepare(
        "SELECT path,stars,reject,label,keywords,collections,mask,pick FROM marks WHERE folder=?",
    )?;
    for dir in dirs {
        let mut result = q.query([key(&dir)])?;
        while let Some(r) = result.next()? {
            rows.insert(
                r.get(0)?,
                Mark {
                    mask: r.get(6)?,
                    stars: r.get(1)?,
                    reject: r.get(2)?,
                    pick: r.get(7)?,
                    external_flag_conflict: false,
                    label: r.get(3)?,
                    keywords: r.get::<_, String>(4)?.lines().map(String::from).collect(),
                    collections: r.get::<_, String>(5)?.lines().map(String::from).collect(),
                },
            );
        }
    }
    Ok(rows)
}
pub enum Task {
    Load(u64, Vec<PathBuf>),
    Save(PathBuf, Option<Mark>),
    Stop,
}
pub enum Event {
    Loaded(u64, Result<Rows, String>),
    Saved(Result<(), String>),
}
pub struct Catalog {
    pub tx: mpsc::Sender<Task>,
    pub rx: mpsc::Receiver<Event>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Catalog {
    pub fn start(ctx: egui::Context, path: Option<PathBuf>) -> Self {
        let (tx, jobs) = mpsc::channel();
        let (result, rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut db = None;
            for job in jobs {
                if matches!(job, Task::Stop) {
                    break;
                }
                let con = if let Some(c) = &db {
                    Ok(c)
                } else {
                    path.as_ref()
                        .ok_or_else(|| "No local data directory".to_string())
                        .and_then(|p| open(p))
                        .map(|c| &*db.insert(c))
                };
                let event = match job {
                    Task::Load(id, dirs) => Event::Loaded(
                        id,
                        con.and_then(|c| load(c, dirs).map_err(|e| e.to_string())),
                    ),
                    Task::Save(p, m) => Event::Saved(
                        con.and_then(|c| save(c, &p, m.as_ref()).map_err(|e| e.to_string())),
                    ),
                    Task::Stop => break,
                };
                if result.send(event).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            thread: Some(thread),
        }
    }
}
impl Drop for Catalog {
    fn drop(&mut self) {
        let _ = self.tx.send(Task::Stop);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_existing_marks_and_persists_pick() {
        let root = std::env::temp_dir().join(format!("fb-pick-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("catalog.sqlite");
        let photo = Path::new("one/photo.jpg");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE marks(path BLOB PRIMARY KEY,folder BLOB NOT NULL,stars INTEGER NOT NULL,reject INTEGER NOT NULL,label TEXT NOT NULL,keywords TEXT NOT NULL,collections TEXT NOT NULL,mask INTEGER NOT NULL);").unwrap();
        db.execute("INSERT INTO marks VALUES(?,?,3,1,'Red','','',7)", params![key(photo),key(Path::new("one"))]).unwrap();
        drop(db);
        let db = open(&path).unwrap();
        let mut mark = load(&db, vec![PathBuf::from("one")]).unwrap().remove(key(photo)).unwrap();
        assert_eq!((mark.stars, mark.reject, mark.pick, mark.label.as_str()), (3, true, false, "Red"));
        let old = mark.clone();
        mark.reject = false;
        mark.pick = true;
        mark.edited(&old);
        save(&db, photo, Some(&mark)).unwrap();
        drop(db);
        let db = open(&path).unwrap();
        assert_eq!(load(&db, vec![PathBuf::from("one")]).unwrap().get(key(photo)), Some(&mark));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restart_folder_isolation_revert_and_validation() {
        let root = std::env::temp_dir().join(format!(
            "gs-marks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = root.join("test.sqlite");
        let p = Path::new("one/été.nef");
        let mut m = Mark {
            mask: 15,
            stars: 4,
            reject: false,
            label: "Red".into(),
            ..Default::default()
        };
        add(&mut m.keywords, " Sea,sea, ÉTÉ, été,,");
        add(&mut m.collections, "Prints");
        assert_eq!(m.keywords, ["Sea", "ÉTÉ"]);
        {
            let db = open(&path).unwrap();
            save(&db, p, Some(&m)).unwrap();
            save(&db, Path::new("two/été.nef"), Some(&m)).unwrap();
        }
        let db = open(&path).unwrap();
        let dirs = || vec![PathBuf::from("one")];
        let found = load(&db, dirs()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found.get(key(p)), Some(&m));
        m.stars = 6;
        assert!(save(&db, p, Some(&m)).is_err());
        assert_eq!(load(&db, dirs()).unwrap()[key(p)].stars, 4);
        save(&db, p, None).unwrap();
        assert!(load(&db, dirs()).unwrap().is_empty());
        drop(db);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

#[cfg(windows)]
#[test]
fn nested_profile_commits_and_reopens() {
    let dir = std::env::temp_dir().join(format!("fb-db-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir
        .join("Profiles".repeat(16))
        .join("Desktop".repeat(18))
        .join("catalog.sqlite3");
    let db = open(&path).unwrap();
    db.execute("INSERT INTO browser04 VALUES ('test', 'saved')", [])
        .unwrap();
    drop(db);
    let db = connect(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let value: String = db
        .query_row("SELECT v FROM browser04 WHERE k='test'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(value, "saved");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
