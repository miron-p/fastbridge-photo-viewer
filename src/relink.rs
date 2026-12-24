//! Offline catalog maintenance. Back up with SQLite itself so committed data
//! in a live journal is included. Relink changes database keys, never files.
mod recovery;
use crate::{catalog, desk, egui, library, rename};
use rusqlite::{Connection, params};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    thread,
};
fn err(e: impl ToString) -> String {
    e.to_string()
}
type Result<T> = std::result::Result<T, String>;
fn has_iptc(c: &Connection) -> Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='iptc09' AND type='table')",
        [],
        |row| row.get(0),
    )
    .map_err(err)
}
pub(crate) fn move_rows(c: &Connection, from: &Path, to: &Path) -> Result<()> {
    let old = catalog::key(from);
    let new = catalog::key(to);
    let folder = catalog::key(to.parent().ok_or("Missing destination folder")?);
    c.execute(
        "UPDATE marks SET path=?,folder=? WHERE path=?",
        params![new, folder, old],
    )
    .map_err(err)?;
    c.execute("UPDATE recipes SET path=? WHERE path=?", [new, old])
        .map_err(err)?;
    if has_iptc(c)? {
        c.execute("UPDATE iptc09 SET path=? WHERE path=?", [new, old])
            .map_err(err)?;
    }
    for prefix in ["snapshot08", "proof19/snapshot08", "copy20/snapshot08"] {
        let start = format!("{prefix}/{old:?}/");
        c.execute(
            "UPDATE browser04 SET k=?1 || substr(k,length(?2)+1) WHERE k>=?2 AND k<?3",
            params![format!("{prefix}/{new:?}/"), start, format!("{start}~")],
        )
        .map_err(err)?;
    }
    Ok(())
}
fn ready(c: &Connection) -> Result<()> {
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM browser04 WHERE k='journal')",
        [],
        |r| r.get::<_, bool>(0),
    )
    .map_err(err)?
    {
        return Err("Finish batch rename recovery first.".into());
    }
    Ok(())
}
fn backup(c: &Connection, dir: &Path) -> Result<PathBuf> {
    ready(c)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(err)?
        .as_nanos();
    let path = dir.join(format!("FastBridge-{stamp}.sqlite3"));
    if path.try_exists().map_err(err)? {
        return Err("Backup already exists".into());
    }
    let file = path.to_str().ok_or("Choose a Unicode path")?;
    c.execute("VACUUM INTO ?", [file]).map_err(err)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .map_err(err)?
        .sync_all()
        .map_err(err)?;
    let copy = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(err)?;
    let status: String = copy
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(err)?;
    if status != "ok" {
        return Err(status);
    }
    ready(&copy)?;
    Ok(path)
}
#[derive(Clone, PartialEq, Debug)]
struct Candidate {
    old: PathBuf,
    new: PathBuf,
    id: Option<(u64, u64, u64, u64)>,
    status: &'static str,
    selected: bool,
}
type Stamp = (u64, u128);
#[derive(serde::Deserialize)]
struct Stored {
    stamp: Stamp,
}
fn paths(c: &Connection) -> Result<BTreeMap<PathBuf, Option<Stamp>>> {
    let mut files = BTreeMap::new();
    let mut read = |sql: &str, recipe: bool| -> Result<()> {
        let mut q = c.prepare(sql).map_err(err)?;
        let mut rows = q.query([]).map_err(err)?;
        while let Some(row) = rows.next().map_err(err)? {
            let path = row.get::<_, Vec<u8>>(0).map_err(err)?;
            let Ok(path) = String::from_utf8(path) else {
                continue;
            };
            let stamp = if recipe {
                Some(
                    serde_json::from_str::<Stored>(&row.get::<_, String>(1).map_err(err)?)
                        .map_err(err)?
                        .stamp,
                )
            } else {
                None
            };
            files.insert(PathBuf::from(path), stamp);
        }
        Ok(())
    };
    read("SELECT path FROM marks", false)?;
    if has_iptc(c)? {
        read("SELECT path FROM iptc09", false)?
    }
    read("SELECT path,v FROM recipes", true)?;
    let stacks: Vec<Vec<PathBuf>> = desk::get(c, "stacks")?;
    for p in stacks.into_iter().flatten() {
        files.entry(p).or_default();
    }
    let mut q = c
        .prepare("SELECT k FROM browser04 WHERE k LIKE 'snapshot08/%'")
        .map_err(err)?;
    let mut rows = q.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let key = row.get::<_, String>(0).map_err(err)?;
        if let Some((bytes, stamp)) = key
            .strip_prefix("snapshot08/")
            .and_then(|k| k.split_once('/'))
            && let Ok(bytes) = serde_json::from_str::<Vec<u8>>(bytes)
            && let Ok(path) = String::from_utf8(bytes)
            && let Some((size, time)) = stamp.trim_matches(['(', ')']).split_once(", ")
            && let (Ok(size), Ok(time)) = (size.parse::<u64>(), time.parse::<u128>())
        {
            files
                .entry(PathBuf::from(path))
                .or_insert(Some((size, time)));
        }
    }
    Ok(files)
}
fn preview(c: &Connection, from: &Path, to: &Path) -> Result<Vec<Candidate>> {
    ready(c)?;
    if !from.is_absolute() || !to.is_absolute() || !to.is_dir() || from == to {
        return Err(
            "Enter the former absolute folder path and choose a different, mounted destination."
                .into(),
        );
    }
    let all = paths(c)?;
    let mut out = vec![];
    for (old, stamp) in &all {
        let Ok(relative) = old.strip_prefix(from) else {
            continue;
        };
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        let new = to.join(relative);
        let mut id = None;
        let mut selected = false;
        let status = if all.contains_key(&new) {
            "Destination already catalogued"
        } else if old.try_exists().unwrap_or(true) {
            "Old path still present or inaccessible"
        } else if new.ancestors().any(library::is_link) {
            "Missing or linked path"
        } else if let Ok(found) = rename::identity(&new) {
            if let Some(stamp) = stamp {
                let actual = new
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|t| (found.2, t.as_nanos()));
                if actual == Some(*stamp) {
                    id = Some(found);
                    selected = true;
                    "Size and time match"
                } else {
                    "Size or time mismatch"
                }
            } else {
                id = Some(found);
                "Manual check • no saved size or time"
            }
        } else {
            "Missing or unreadable"
        };
        out.push(Candidate {
            old: old.clone(),
            new,
            id,
            status,
            selected,
        });
    }
    Ok(out)
}
fn apply(
    c: &mut Connection,
    from: &Path,
    to: &Path,
    list: Vec<Candidate>,
    backups: &Path,
) -> Result<String> {
    let version = |c: &Connection| {
        c.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .map_err(err)
    };
    let before = version(c)?;
    let fresh = preview(c, from, to)?;
    if fresh.len() != list.len()
        || fresh
            .iter()
            .zip(&list)
            .any(|(a, b)| a.old != b.old || a.new != b.new || a.id != b.id || a.status != b.status)
    {
        return Err("Catalog or files changed. Run Preview again.".into());
    }
    let mapping: HashMap<PathBuf, PathBuf> = list
        .into_iter()
        .filter(|v| v.selected && v.id.is_some())
        .map(|v| (v.old, v.new))
        .collect();
    if mapping.is_empty() {
        return Err("No matches selected".into());
    }
    let file = backup(c, backups)?;
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if before != version(&tx)? {
        return Err("Catalog changed during backup. Preview again.".into());
    }
    ready(&tx)?;
    let mut stacks: Vec<Vec<PathBuf>> = desk::get(&tx, "stacks")?;
    for p in stacks.iter_mut().flatten() {
        if let Some(new) = mapping.get(p) {
            p.clone_from(new)
        }
    }
    for (old, new) in &mapping {
        move_rows(&tx, old, new)?;
    }
    desk::put(&tx, "stacks", &stacks)?;
    tx.commit().map_err(err)?;
    Ok(format!(
        "{} paths relinked. Reopen FastBridge to refresh stacks and edits. Backup • {}",
        mapping.len(),
        file.display()
    ))
}
enum Outcome {
    Preview(Vec<Candidate>),
    Done(String),
}
#[derive(Default)]
pub struct Dialog {
    visible: bool,
    from: String,
    to: PathBuf,
    list: Vec<Candidate>,
    job: Option<thread::JoinHandle<Result<Outcome>>>,
    status: String,
    confirm: bool,
}
impl Dialog {
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn open(&mut self) {
        self.visible = true
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Catalog task interrupted".into()))
            {
                Ok(Outcome::Preview(list)) => {
                    self.status = format!("{} catalog paths found", list.len());
                    self.list = list
                }
                Ok(Outcome::Done(msg)) => self.status = msg,
                Err(e) => self.status = e,
            }
        }
        let modal=egui::Modal::new("catalog_maintenance".into()).show(ctx,|ui|{
  ui.set_width((ctx.screen_rect().width()-60.).clamp(240.,690.));
  ui.heading("Catalog maintenance");
  if self.job.is_some(){
    ui.horizontal(|ui|{ui.spinner();ui.label("Checking catalog and files…");});
    ctx.request_repaint_after(std::time::Duration::from_millis(120));
    if ctx.input(|i|i.viewport().close_requested()){ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose)}
    return;
  }
  egui::ScrollArea::vertical().id_salt("catalog_tools").max_height((ctx.screen_rect().height()-170.).max(200.)).show(ui,|ui|{
   ui.small("Finish pending edits and close other FastBridge windows first. Backups include the catalog, not originals or sidecars.");
   if ui.button("Save verified catalog backup…").clicked()&&let Some(dir)=rfd::FileDialog::new().pick_folder(){
    self.job=Some(thread::spawn(move||backup(&desk::db()?,&dir).map(|p|Outcome::Done(format!("Verified • {}",p.display())))));
    return
   }
   ui.small("Restore a trusted backup to a separate profile. Choose an empty local folder. Your current catalog stays open and unchanged.");
   if ui.button("Restore backup to new profile…").clicked()
      && let Some(src)=rfd::FileDialog::new().set_title("Choose your verified FastBridge backup").add_filter("Catalog backup",&["sqlite3"]).pick_file()
      && let Some(home)=rfd::FileDialog::new().set_title("Choose an empty folder for the restored profile").pick_folder() {
      self.job=Some(thread::spawn(move||{
          let path=recovery::restore(&src,&home)?;
          Ok(Outcome::Done(format!("Verified • {}. To open this profile, set GRAINSTRIDE_DATA_HOME to {} before starting FastBridge. See RECOVERY.md.",path.display(),home.display())))
      }));
      return
   }
   ui.separator();
   ui.strong("Relink moved folders");
   ui.small("Enter the original folder path including its former drive letter. Select the corresponding folder on the new drive. Only missing paths are eligible. No photos will be moved.");
   if ui.add(egui::TextEdit::singleline(&mut self.from).hint_text("Original folder path").desired_width(f32::INFINITY)).changed(){self.list.clear();self.confirm=false}
   if ui.button("Choose new folder…").clicked()&&let Some(path)=rfd::FileDialog::new().pick_folder(){self.to=path;self.list.clear();self.confirm=false}
   ui.label(self.to.display().to_string());
   if ui.button("Preview matches").clicked(){
    let from=PathBuf::from(&self.from);let to=self.to.clone();self.confirm=false;self.list.clear();
    self.job=Some(thread::spawn(move||preview(&desk::db()?,&from,&to).map(Outcome::Preview)));
   }
   if !self.list.is_empty(){
    ui.small("Matches use relative path, file size and modification time. Check file contents yourself before selecting entries without saved size or time.");
    egui::ScrollArea::vertical().id_salt("relink_candidates").max_height(280.).show_rows(ui,23.,self.list.len(),|ui,range|{
     for i in range{
      let row=&mut self.list[i];
      ui.horizontal(|ui|{
       if ui.add_enabled(row.id.is_some(),egui::Checkbox::without_text(&mut row.selected)).changed(){self.confirm=false}
       ui.label(row.status);
       ui.add(egui::Label::new(row.new.display().to_string()).truncate()).on_hover_text(format!("{} → {}",row.old.display(),row.new.display()));
      });
     }
    });
    let count=self.list.iter().filter(|v|v.selected).count();
    ui.checkbox(&mut self.confirm,format!("I checked the {count} selected matches"));
    if ui.add_enabled(self.confirm&&count>0,egui::Button::new("Choose backup folder and relink…")).clicked()&&let Some(dir)=rfd::FileDialog::new().pick_folder(){
      let from=PathBuf::from(&self.from);let to=self.to.clone();let list=std::mem::take(&mut self.list);self.confirm=false;
      self.job=Some(thread::spawn(move||apply(&mut desk::db()?,&from,&to,list,&dir).map(Outcome::Done)))
    }
   }
   ui.label(&self.status);
  });
  if ui.button("Close").clicked(){self.visible=false}
 });
        if self.job.is_none() && (modal.should_close() || !self.visible) {
            *self = Default::default()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relink_and_restore_backup() {
        let root = std::env::temp_dir().join(format!(
            "grainstride_relink_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let from = root.join("old");
        let to = root.join("new");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&to).unwrap();
        let old = from.join("a.jpg");
        let new = to.join("a.jpg");
        std::fs::write(&new, b"photo").unwrap();
        let stamp = (
            5u64,
            new.metadata()
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        );
        let db = root.join("catalog.db");
        let mut c = catalog::open(&db).unwrap();
        c.execute_batch("CREATE TABLE iptc09(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        c.execute(
            "INSERT INTO iptc09 VALUES(?,'caption')",
            [catalog::key(&old)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO recipes VALUES(?,?)",
            params![
                catalog::key(&old),
                serde_json::json!({"stamp":stamp}).to_string()
            ],
        )
        .unwrap();
        c.execute(
            "INSERT INTO marks(path,folder,stars,reject,label,keywords,collections,mask) VALUES(?,?,3,0,'','','',1)",
            [catalog::key(&old), catalog::key(&from)],
        )
        .unwrap();
        let k = |p: &Path| format!("snapshot08/{:?}/{stamp:?}", catalog::key(p));
        desk::put(&c, &k(&old), &"snapshot").unwrap();
        let ids = |p: &Path| format!("copy20/{}", k(p));
        desk::put(&c, &ids(&old), &"identity").unwrap();
        desk::put(&c, "stacks", &vec![vec![old.clone()]]).unwrap();
        let list = preview(&c, &from, &to).unwrap();
        assert!(list[0].selected);
        apply(&mut c, &from, &to, list, &root).unwrap();
        assert_eq!(desk::get::<String>(&c, &k(&new)).unwrap(), "snapshot");
        assert_eq!(desk::get::<String>(&c, &ids(&new)).unwrap(), "identity");
        assert!(desk::get::<String>(&c, &ids(&old)).unwrap().is_empty());
        assert!(paths(&c).unwrap().contains_key(&new));
        assert!(!paths(&c).unwrap().contains_key(&old));
        let copy = root
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|x| x == "sqlite3"))
            .unwrap();
        let restored = Connection::open(&copy).unwrap();
        assert!(paths(&restored).unwrap().contains_key(&old));
        drop(restored);
        drop(c);
        for p in [new, db, copy] {
            std::fs::remove_file(p).unwrap()
        }
        std::fs::remove_dir(to).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
