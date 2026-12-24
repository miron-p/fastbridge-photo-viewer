//! A disposable XMP index, separate from user edits. A miss always reads the source.
use crate::catalog::{Mark, key};
use rusqlite::{Connection, params};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
pub type Stamps = HashMap<PathBuf, (u64, i64)>;
pub fn stamp(m: std::fs::Metadata) -> Option<(u64, i64)> {
    Some((
        m.len(),
        m.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos()
            .try_into()
            .ok()?,
    ))
}
pub struct Index {
    db: Option<Connection>,
    stamps: Stamps,
    writes: usize,
    pub hits: usize,
    pub force: bool,
}
fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA cache_size=-2048; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=100; PRAGMA max_page_count=16384;
 CREATE TABLE IF NOT EXISTS metadata (path BLOB PRIMARY KEY,size INTEGER,mtime INTEGER,present INTEGER,stars INTEGER,rejected INTEGER,label TEXT,keywords TEXT) WITHOUT ROWID;")?;
    // Parser semantics changed: nested snapshot metadata is no longer photo metadata.
    // This index is disposable; preserve the separate catalog with user edits.
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 | 1 => db.execute_batch("BEGIN IMMEDIATE; DROP TABLE metadata; CREATE TABLE metadata (path BLOB PRIMARY KEY,size INTEGER,mtime INTEGER,present INTEGER,stars INTEGER,rejected INTEGER,label TEXT,keywords TEXT,picked INTEGER NOT NULL DEFAULT 0,flag_conflict INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID; PRAGMA user_version=2; COMMIT;")?,
        2 => (),
        _ => return Err(rusqlite::Error::InvalidQuery),
    }
    let pages: i64 = db.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    if pages > 15500 {
        db.execute_batch("DELETE FROM metadata; VACUUM;")?;
    }
    Ok(db)
}
impl Index {
    pub fn new(path: Option<PathBuf>, stamps: Stamps) -> Self {
        Self {
            db: path.and_then(|p| open(&p).ok()),
            stamps,
            writes: 0,
            hits: 0,
            force: false,
        }
    }
    pub fn get(&mut self, p: &Path, read: impl FnOnce(&Path) -> Option<Mark>) -> Option<Mark> {
        let Some(db) = &self.db else { return read(p) };
        let Some(&(size, mtime)) = self.stamps.get(p) else {
            return read(p);
        };
        if !self.force && let Ok(mut q)=db.prepare_cached("SELECT present,stars,rejected,label,keywords,picked,flag_conflict FROM metadata WHERE path=? AND size=? AND mtime=?")
 && let Ok(hit)=q.query_row(params![key(p),size,mtime],|r|{
 if !r.get::<_,bool>(0)?{return Ok(None);}
 Ok(Some(Mark{stars:r.get(1)?,reject:r.get(2)?,label:r.get(3)?,keywords:r.get::<_,String>(4)?.lines().map(String::from).collect(),pick:r.get(5)?,external_flag_conflict:r.get(6)?,..Default::default()}))
 }){
 self.hits+=1;return hit;
 }
        let result = read(p);
        if result.is_none() && crate::decode::extension(p) == "xmp" {
            return result;
        }
        let empty = Mark::default();
        let m = result.as_ref().unwrap_or(&empty);
        if self.writes == 0 && db.execute_batch("BEGIN IMMEDIATE").is_err() {
            return result;
        }
        if let Ok(mut stmt) =
            db.prepare_cached("INSERT OR REPLACE INTO metadata VALUES(?,?,?,?,?,?,?,?,?,?)")
        {
            let _ = stmt.execute(params![
                key(p),
                size,
                mtime,
                result.is_some(),
                m.stars,
                m.reject,
                m.label,
                m.keywords.join("\n"),
                m.pick,
                m.external_flag_conflict
            ]);
        }
        self.writes += 1;
        if self.writes == 128 {
            self.commit();
        }
        result
    }
    fn commit(&mut self) {
        if self.writes > 0
            && let Some(db) = &self.db
        {
            let _ = db.execute_batch("COMMIT");
            self.writes = 0;
        }
    }
}
impl Drop for Index {
    fn drop(&mut self) {
        self.commit();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalidates_metadata_from_legacy_parser() {
        let path = std::env::temp_dir().join(format!(
            "gs-xmp-legacy-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db = open(&path).unwrap();
        db.execute(
            "INSERT INTO metadata VALUES(?,1,1,1,5,0,'Red','Snapshot',0,0)",
            params![b"photo.xmp".as_slice()],
        )
        .unwrap();
        drop(db);
        let db = open(&path).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM metadata", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        db.execute_batch("PRAGMA user_version=0").unwrap();
        drop(db);
        let db = open(&path).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM metadata", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        db.execute(
            "INSERT INTO metadata VALUES(?,1,1,1,5,0,'Red','Future',0,0)",
            params![b"photo.xmp".as_slice()],
        )
        .unwrap();
        db.execute_batch("PRAGMA user_version=3").unwrap();
        drop(db);
        assert!(open(&path).is_err());
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            3
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM metadata", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn refreshes_changed_source() {
        let dir = std::env::temp_dir().join(format!(
            "gs-xmp-index-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let p = dir.join("a.xmp");
        let db = dir.join("test.sqlite");
        let idx = |time| Index::new(Some(db.clone()), Stamps::from([(p.clone(), (122, time))]));
        let mut first = idx(1);
        first.get(&p, |_| {
            Some(Mark {
                stars: 3,
                pick: true,
                external_flag_conflict: true,
                ..Default::default()
            })
        });
        drop(first);
        let mut second = idx(1);
        let mark = second.get(&p, |_| panic!()).unwrap();
        assert_eq!(mark.stars, 3);
        assert!(mark.pick && mark.external_flag_conflict);
        assert_eq!(second.hits, 1);
        drop(second);
        let mut third = idx(2);
        assert_eq!(
            third
                .get(&p, |_| Some(Mark {
                    stars: 5,
                    ..Default::default()
                }))
                .unwrap()
                .stars,
            5
        );
        drop(third);
        std::fs::remove_file(db).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
