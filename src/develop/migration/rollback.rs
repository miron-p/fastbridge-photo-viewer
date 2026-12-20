//! Only rows created here and never edited since can be undone.
use super::*;
use rusqlite::{Connection, OptionalExtension, params};
pub(super) fn available(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='migration_undo')",
        [],
        |r| r.get(0),
    )
    .map_err(err)
}
pub(super) fn prepare(db: &Connection) -> Result<()> {
    // REPLACE may omit DELETE triggers. Invalidate the old receipt on INSERT too.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS migration_undo(
       ticket INTEGER PRIMARY KEY AUTOINCREMENT, path BLOB NOT NULL UNIQUE);
       CREATE TRIGGER IF NOT EXISTS migration_on_insert AFTER INSERT ON recipes BEGIN
       DELETE FROM migration_undo WHERE path=NEW.path; END;
       CREATE TRIGGER IF NOT EXISTS migration_on_delete AFTER DELETE ON recipes BEGIN
       DELETE FROM migration_undo WHERE path=OLD.path; END;
       CREATE TRIGGER IF NOT EXISTS migration_on_update AFTER UPDATE ON recipes BEGIN
       DELETE FROM migration_undo WHERE path=OLD.path OR path=NEW.path; END;",
    )
    .map_err(err)
}
pub(super) fn track(db: &Connection, p: &Path) -> Result<()> {
    let n = db
        .execute(
            "INSERT INTO migration_undo(path) SELECT path FROM recipes WHERE path=?",
            [catalog::key(p)],
        )
        .map_err(err)?;
    if n != 1 {
        return Err("No imported edit to track".into());
    }
    Ok(())
}
pub(super) fn ticket(db: &Connection, p: &Path) -> Result<Option<i64>> {
    db.query_row(
        "SELECT ticket FROM migration_undo JOIN recipes USING(path) WHERE path=?",
        [catalog::key(p)],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}
pub(super) fn revert(db: &mut Connection, requests: &[(PathBuf, i64)]) -> Result<usize> {
    let tx = db.transaction().map_err(err)?;
    for (p, id) in requests {
        let rec = super::super::record(&tx, p, stamp(p)?)?;
        if !rec.history.is_empty() || rec.recipe==Recipe::default() ||
            tx.execute("DELETE FROM recipes WHERE path=? AND EXISTS(SELECT 1 FROM migration_undo WHERE ticket=? AND path=recipes.path)",params![catalog::key(p),id]).map_err(err)?!=1{
            return Err(format!("{} changed after review. No edits removed.",name(p)))
        }
    }
    tx.commit().map_err(err)?;
    Ok(requests.len())
}
#[test]
fn receipt_is_invalidated_by_later_edit_and_batch_is_atomic() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        .unwrap();
    prepare(&db).unwrap();
    let mut req = vec![];
    for file in crate::decode::files(Path::new("samples"))
        .unwrap()
        .into_iter()
        .take(2)
    {
        persist(
            &db,
            &file,
            stamp(&file).unwrap(),
            Recipe {
                exposure: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        track(&db, &file).unwrap();
        let id = ticket(&db, &file).unwrap().unwrap();
        req.push((file, id));
    }
    let p = &req[1].0;
    persist(
        &db,
        p,
        stamp(p).unwrap(),
        Recipe {
            exposure: 2.,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(ticket(&db, p).unwrap().is_none());
    assert!(revert(&mut db, &req).is_err());
    assert!(existing(&db, &req[0].0).unwrap());
    assert_eq!(revert(&mut db, &req[..1]).unwrap(), 1);
    assert!(!existing(&db, &req[0].0).unwrap());
    assert!(existing(&db, p).unwrap());
    assert!(revert(&mut db, &req).is_err());
}
