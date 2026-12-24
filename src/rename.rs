use super::*;
use desk::{db, get, put};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
};
type Result<T> = std::result::Result<T, String>;
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub(crate) struct Step {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    pub(crate) id: (u64, u64, u64, u64),
}
fn err(e: impl ToString) -> String {
    e.to_string()
}
pub(crate) fn identity(p: &Path) -> Result<(u64, u64, u64, u64)> {
    let m = fs::symlink_metadata(p).map_err(err)?;
    if !m.is_file() {
        return Err(format!("Not a regular file · {}", name(p)));
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::*;
        let f = fs::File::open(p).map_err(err)?;
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
            return Err(err(std::io::Error::last_os_error()));
        }
        Ok((
            i.dwVolumeSerialNumber as u64,
            (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64,
            m.len(),
            m.last_write_time(),
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((m.dev(), m.ino(), m.len(), m.mtime_nsec() as u64))
    }
}
#[cfg(windows)]
pub fn mv(a: &Path, b: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    // MoveFileW needs an extended path for long names. Resolve only the
    // parent so the destination can be absent and is never followed.
    let wide = |p: &Path| -> Result<Vec<u16>> {
        let absolute;
        let p = if p.is_absolute() {
            p
        } else {
            absolute = std::path::absolute(p).map_err(err)?;
            &absolute
        };
        let extended;
        let p = if p.as_os_str().len() >= 248 {
            let parent = p.parent().ok_or("Missing parent folder")?;
            extended = parent
                .canonicalize()
                .map_err(err)?
                .join(p.file_name().ok_or("Missing filename")?);
            &extended
        } else {
            p
        };
        let mut units: Vec<_> = p.as_os_str().encode_wide().collect();
        if units.contains(&0) {
            return Err("Invalid filename".into());
        }
        units.push(0);
        Ok(units)
    };
    let from = wide(a)?;
    let to = wide(b)?;
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) }
        == 0
    {
        return Err(err(std::io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn mv(_: &Path, _: &Path) -> Result<()> {
    Err("Rename is currently available on Windows".into())
}
fn plan(files: &[PathBuf], prefix: &str, start: u32, width: usize) -> Result<Vec<Step>> {
    if prefix.trim().is_empty()
        || prefix.starts_with(' ')
        || prefix
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*.".contains(c))
    {
        return Err("Use a plain prefix without dots or reserved characters".into());
    }
    let dir = files
        .first()
        .and_then(|p| p.parent())
        .ok_or("Select files")?;
    if files.iter().any(|p| p.parent() != Some(dir)) {
        return Err("Select photos in one folder".into());
    }
    let mut by_stem = HashMap::<String, Vec<PathBuf>>::new();
    let mut occupied = HashSet::new();
    for e in fs::read_dir(dir).map_err(err)? {
        let p = e.map_err(err)?.path();
        let n = name(&p).to_lowercase();
        if decode::supported(&p) || n.ends_with(".xmp") || n.ends_with(".acr") {
            let stem = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            occupied.insert(stem.clone());
            by_stem.entry(stem).or_default().push(p);
        }
    }
    let mut steps = vec![];
    let mut seq = start;
    let mut seen = HashSet::new();
    for f in files {
        let stem = f.file_stem().unwrap().to_string_lossy().to_lowercase();
        if !seen.insert(stem.clone()) {
            continue;
        }
        let new = format!("{prefix}{seq:0width$}");
        seq = seq.checked_add(1).ok_or("Sequence too large")?;
        if occupied.contains(&new.to_lowercase())
            || ["com", "lpt"].contains(&prefix.to_lowercase().as_str()) && new.len() == 4
        {
            return Err(format!("Occupied or reserved name · {new}"));
        }
        let mut bundle = by_stem.get(&stem).cloned().ok_or("Missing source")?;
        let photos: Vec<_> = bundle
            .iter()
            .filter(|p| decode::supported(p))
            .cloned()
            .collect();
        if !photos.contains(f)
            || photos.len() > 2
            || photos.len() == 2
                && !(photos.iter().any(|p| decode::raw(p)) && photos.iter().any(|p| desk::jpeg(p)))
        {
            return Err(format!("Ambiguous or missing photo · {stem}"));
        }
        for p in photos {
            if let Some(extra) = by_stem.get(&name(&p).to_lowercase()) {
                for x in extra {
                    if !decode::supported(x) {
                        bundle.push(x.clone());
                    }
                }
            }
        }
        bundle.sort();
        for p in bundle {
            let suffix = name(&p);
            let suffix = suffix
                .get(f.file_stem().unwrap().len()..)
                .filter(|s| s.starts_with('.'))
                .ok_or("Inconsistent filename")?;
            let to = dir.join(format!("{new}{suffix}"));
            if to.try_exists().map_err(err)? || by_stem.contains_key(&name(&to).to_lowercase()) {
                return Err(format!("Destination already in use · {}", name(&to)));
            }
            let id = identity(&p)?;
            steps.push(Step { from: p, to, id });
        }
    }
    let planned: HashSet<_> = steps.iter().map(|s| &s.from).collect();
    if !files.iter().all(|f| planned.contains(f)) {
        return Err("Missing source".into());
    }
    Ok(steps)
}
fn journal(c: &Connection, steps: &[Step]) -> Result<()> {
    for s in steps {
        if c.query_row(
            "SELECT EXISTS(SELECT 1 FROM marks WHERE path=?1 UNION ALL SELECT 1 FROM recipes WHERE path=?1)",
            [catalog::key(&s.to)],
            |r| r.get::<_, bool>(0),
        )
        .map_err(err)?
        {
            return Err(format!("Existing catalog edits · {}", name(&s.to)));
        }
    }
    c.execute(
        "INSERT INTO browser04 VALUES ('journal',?)",
        [serde_json::to_string(steps).map_err(err)?],
    )
    .map_err(err)?;
    Ok(())
}
fn rollback(c: &mut Connection, steps: &[Step]) -> Result<()> {
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if get::<Vec<Step>>(&tx, "journal")? != steps {
        return Err("Journal changed. Reopen FastBridge.".into());
    }
    for s in steps.iter().rev() {
        if s.from.try_exists().map_err(err)? {
            if identity(&s.from)? == s.id {
                continue;
            }
        } else if identity(&s.to)? == s.id {
            mv(&s.to, &s.from)?;
            continue;
        }
        return Err(format!(
            "File changed · recovery paused at {}",
            name(&s.from)
        ));
    }
    tx.execute("DELETE FROM browser04 WHERE k='journal'", [])
        .map_err(err)?;
    tx.commit().map_err(err)
}
pub(crate) fn execute(c: &mut Connection, steps: &[Step]) -> Result<Vec<Vec<PathBuf>>> {
    journal(c, steps)?;
    let tx = c
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if get::<Vec<Step>>(&tx, "journal")? != steps {
        return Err("Journal changed".into());
    }
    let mut groups: Vec<Vec<PathBuf>> = get(&tx, "stacks")?;
    let mapping: HashMap<_, _> = steps.iter().map(|s| (&s.from, &s.to)).collect();
    for p in groups.iter_mut().flatten() {
        if let Some(new) = mapping.get(p) {
            *p = (*new).clone();
        }
    }
    for s in steps {
        if identity(&s.from)? != s.id {
            return Err(format!("Source changed · {}", name(&s.from)));
        }
        mv(&s.from, &s.to)?;
        if identity(&s.to)? != s.id {
            return Err("Destination identity changed. Check recovery.".into());
        }
        crate::relink::move_rows(&tx, &s.from, &s.to)?;
    }
    put(&tx, "stacks", &groups)?;
    tx.execute("DELETE FROM browser04 WHERE k='journal'", [])
        .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(groups)
}
#[derive(Default)]
pub struct Dialog {
    pub open: bool,
    files: Vec<PathBuf>,
    prefix: String,
    start: u32,
    width: usize,
    steps: Vec<Step>,
    recovery: bool,
    error: String,
}
impl Dialog {
    pub fn recover(&mut self, c: &Connection) -> Result<()> {
        let s: Vec<Step> = get(c, "journal")?;
        if !s.is_empty() {
            self.steps = s;
            self.open = true;
            self.recovery = true;
        }
        Ok(())
    }
}
impl Browser {
    pub fn start_rename(&mut self) {
        if !self.org.ready
            || self.org.pending > 0
            || self.paths.is_empty()
            || self.nav.scan.is_some()
        {
            self.desk.message = "Wait for the catalog and select a photo".into();
            return;
        }
        let mut d = Dialog {
            open: true,
            files: self.selection(),
            prefix: "Photo_".into(),
            width: 4,
            start: 1,
            ..Default::default()
        };
        if let Err(e) = db().and_then(|c| d.recover(&c)) {
            d.error = e;
        }
        self.desk.rename = d;
    }
    pub fn rename_dialog(&mut self, ctx: &egui::Context) {
        let d = &mut self.desk.rename;
        if !d.open {
            return;
        }
        let mut refresh = None;
        let window = egui::Window::new("Batch rename")
            .collapsible(false)
            .default_width(620.);
        window.show(ctx, |ui| {
            if d.recovery {
                ui.colored_label(
                    accent(),
                    "Interrupted rename · restore original names before continuing.",
                );
            } else {
                ui.label("Includes matching RAW + JPEG, XMP and ACR sidecars, even when hidden.");
                ui.small(
                    "Use one folder. Pause other file operations in that folder before renaming.",
                );
                ui.horizontal(|ui| {
                    ui.label("Prefix");
                    let a = ui.text_edit_singleline(&mut d.prefix);
                    ui.label("Start");
                    let b = ui.add(egui::DragValue::new(&mut d.start));
                    ui.label("Digits");
                    let h = ui.add(egui::DragValue::new(&mut d.width).range(1..=9));
                    if a.changed() || b.changed() || h.changed() {
                        d.steps.clear();
                        d.error.clear();
                    }
                });
                if ui.button("Preview names").clicked() {
                    d.error.clear();
                    d.steps.clear();
                    match plan(&d.files, &d.prefix, d.start, d.width) {
                        Ok(v) => d.steps = v,
                        Err(e) => d.error = e,
                    }
                }
            }
            if let Some(s) = d.steps.first() {
                ui.small(s.from.parent().unwrap().display().to_string());
            }
            egui::ScrollArea::vertical().max_height(340.).show_rows(
                ui,
                20.,
                d.steps.len(),
                |ui, range| {
                    for i in range {
                        let s = &d.steps[i];
                        ui.label(format!("{}    →    {}", name(&s.from), name(&s.to)));
                    }
                },
            );
            if !d.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &d.error);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !d.steps.is_empty(),
                        egui::Button::new(if d.recovery {
                            "Restore original names".into()
                        } else {
                            format!("Rename {} files", d.steps.len())
                        }),
                    )
                    .clicked()
                {
                    let result = db().and_then(|mut c| {
                        if d.recovery {
                            rollback(&mut c, &d.steps)?;
                            refresh = Some(d.steps[0].from.clone());
                        } else {
                            if plan(&d.files, &d.prefix, d.start, d.width)? != d.steps {
                                return Err("Files changed. Preview again.".into());
                            }
                            match execute(&mut c, &d.steps) {
                                Ok(groups) => {
                                    self.desk.manual = groups;
                                    refresh = Some(d.steps[0].to.clone());
                                }
                                Err(e) => {
                                    d.recover(&c)?;
                                    return Err(e);
                                }
                            }
                        }
                        Ok(())
                    });
                    if let Err(e) = result {
                        d.error = e;
                    }
                }
                if ui
                    .button(if d.recovery { "Later" } else { "Cancel" })
                    .clicked()
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    d.open = false;
                }
            });
        });
        if let Some(p) = refresh {
            self.refresh_edits();
            self.desk.rename = Default::default();
            self.navigate(self.nav.folder.clone());
            self.nav.target = Some(p);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn setup() -> (Scratch, Connection, Vec<Step>) {
        let root = std::env::temp_dir().join(format!(
            "grainstride-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let c = catalog::open(&root.join("test.db")).unwrap();
        for f in ["A.NEF", "A.JPG", "A.XMP", "A.NEF.xmp", "A.acr", "A.NEF.acr", "B.dng"] {
            fs::write(root.join(f), f).unwrap();
        }
        let steps = plan(
            &[root.join("A.NEF"), root.join("A.JPG"), root.join("B.dng")],
            "Shoot_",
            9,
            3,
        )
        .unwrap();
        assert_eq!(steps.len(), 7);
        (Scratch(root), c, steps)
    }
    #[test]
    fn interrupted_and_resumed_rollback() {
        let (dir, c, s) = setup();
        journal(&c, &s).unwrap();
        for x in &s[..3] {
            mv(&x.from, &x.to).unwrap();
        }
        drop(c);
        let mut c = catalog::open(&dir.0.join("test.db")).unwrap();
        let mut dialog = Dialog::default();
        dialog.recover(&c).unwrap();
        assert!(dialog.recovery);
        rollback(&mut c, &dialog.steps).unwrap();
        for x in &s {
            assert_eq!(fs::read_to_string(&x.from).unwrap(), name(&x.from));
            assert!(!x.to.exists());
        }
        assert!(get::<Vec<Step>>(&c, "journal").unwrap().is_empty());
    }
    #[test]
    fn refuses_overwrite_and_modified_recovery() {
        let (_dir, mut c, s) = setup();
        fs::write(&s[1].to, "occupied").unwrap();
        assert!(execute(&mut c, &s).is_err());
        assert_eq!(fs::read_to_string(&s[1].to).unwrap(), "occupied");
        fs::write(&s[0].to, "external replacement").unwrap();
        assert!(rollback(&mut c, &s).is_err());
        assert!(!s[0].from.exists());
    }
    #[test]
    fn keeps_marks_and_groups() {
        let (dir, mut c, s) = setup();
        let p = dir.0.join("A.NEF");
        let new = dir.0.join("Shoot_009.NEF");
        put(&c, "stacks", &vec![vec![p.clone(), dir.0.join("B.dng")]]).unwrap();
        c.execute(
            "INSERT INTO marks(path,folder,stars,reject,label,keywords,collections,mask) VALUES (?, ?, 4,0,'Red','','',1)",
            [catalog::key(&p), catalog::key(&dir.0)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO recipes VALUES(?, 'local edit')",
            [catalog::key(&p)],
        )
        .unwrap();
        let g = execute(&mut c, &s).unwrap();
        assert_eq!(
            c.query_row(
                "SELECT v FROM recipes WHERE path=?",
                [catalog::key(&new)],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "local edit"
        );
        assert_eq!(g[0][0], new);
        assert_eq!(
            c.query_row(
                "SELECT stars FROM marks WHERE path=?",
                [catalog::key(&new)],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            4
        );
        for n in [
            "Shoot_009.NEF",
            "Shoot_009.JPG",
            "Shoot_009.XMP",
            "Shoot_009.NEF.xmp",
            "Shoot_009.acr",
            "Shoot_009.NEF.acr",
            "Shoot_010.dng",
        ] {
            assert!(dir.0.join(n).exists());
        }
    }
    #[test]
    fn rejects_ambiguous_stems_and_sidecar_conflicts() {
        let (d, _c, _s) = setup();
        let f = [d.0.join("A.NEF")];
        assert!(plan(&f, "../", 1, 2).is_err());
        fs::write(d.0.join("N01.xmp"), "x").unwrap();
        assert!(plan(&f, "N", 1, 2).is_err());
        fs::write(d.0.join("A.ARW"), "x").unwrap();
        assert!(plan(&f, "Photo", 1, 2).is_err());
    }
}

#[cfg(windows)]
#[test]
fn long_shoot_path_does_not_replace_an_existing_photo() {
    let dir = std::env::temp_dir().join(format!("fb-long-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let shoot = dir.join("Clients".repeat(17)).join("Portraits".repeat(15));
    fs::create_dir_all(&shoot).unwrap();
    let source = shoot.join("edited.tmp");
    let dest = shoot.join("edited.jpg");
    fs::write(&source, b"photo").unwrap();
    mv(&source, &dest).unwrap();
    fs::write(&source, b"other").unwrap();
    assert!(mv(&source, &dest).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"photo");
    assert_eq!(fs::read(&source).unwrap(), b"other");
    fs::remove_dir_all(dir).unwrap();
}
