//! File handling is initiated only by an explicit confirmation of the frozen plan.
use crate::{
    decode, desk, egui, library,
    rename::{self, Step},
};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    thread,
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
#[derive(Clone, Copy, PartialEq, Default)]
enum Action {
    #[default]
    Copy,
    Move,
    Recycle,
}
fn linked(path: &Path) -> bool {
    path.ancestors().any(library::is_link)
}
fn plan(files: &[PathBuf], target: &Path, mode: Action) -> Result<Vec<Step>> {
    let root = files
        .first()
        .and_then(|p| p.parent())
        .ok_or("Select photos in a single folder")?;
    if linked(root)
        || files
            .iter()
            .any(|f| f.parent() != Some(root) || !decode::supported(f))
    {
        return Err("Use photos from one regular folder.".into());
    }
    if mode != Action::Recycle {
        if !target.is_dir() || linked(target) {
            return Err("Choose a destination without links".into());
        }
        if mode == Action::Move
            && (!cfg!(windows) || target.components().next() != root.components().next())
        {
            return Err(
                "Moves must stay on the same Windows drive. Use Copy for other volumes.".into(),
            );
        }
    }
    let entries = fs::read_dir(root)
        .map_err(err)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(err)?;
    let selected: HashSet<_> = files.iter().collect();
    let mut share = std::collections::HashMap::new();
    for p in &entries {
        if decode::supported(p) {
            let stem = p.with_extension("");
            let overlap = share.entry(stem).or_insert((false, false));
            if selected.contains(p) {
                overlap.0 = true
            } else {
                overlap.1 = true
            }
        }
    }
    let mut paths: BTreeSet<_> = files.iter().cloned().collect();
    for p in &entries {
        if decode::extension(p) != "xmp" {
            continue;
        }
        let stem = p.with_extension("");
        if selected.contains(&stem) {
            paths.insert(p.clone());
            continue;
        }
        if let Some((true, other)) = share.get(&stem) {
            if *other {
                return Err(format!("Select all photos sharing {}", p.display()));
            }
            paths.insert(p.clone());
        }
    }
    let mut steps = vec![];
    let mut reserved = HashSet::new();
    if mode != Action::Recycle {
        for entry in fs::read_dir(target).map_err(err)? {
            let path = entry.map_err(err)?.path();
            if decode::supported(&path) || decode::extension(&path) == "xmp" {
                let stem = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                reserved.insert(stem);
            }
        }
    }
    for from in paths {
        if linked(&from) {
            return Err("Links are not supported.".into());
        }
        let to = target.join(from.file_name().ok_or("Missing name")?);
        if mode != Action::Recycle
            && (to.try_exists().map_err(err)?
                || reserved.contains(
                    &from
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                )
                || reserved.contains(
                    &from
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                ))
        {
            return Err(format!(
                "Occupied destination or related sidecar • {}",
                to.display()
            ));
        }
        let id = rename::identity(&from)?;
        steps.push(Step { from, to, id });
    }
    Ok(steps)
}
fn copy(step: &Step) -> Result<()> {
    if rename::identity(&step.from)? != step.id {
        return Err("Source changed.".into());
    }
    let mut src = fs::File::open(&step.from).map_err(err)?;
    let mut dest = fs::File::create_new(&step.to).map_err(err)?;
    std::io::copy(&mut src, &mut dest).map_err(err)?;
    dest.flush().map_err(err)?;
    dest.sync_all().map_err(err)?;
    drop(dest);
    let mut src = fs::File::open(&step.from).map_err(err)?;
    let mut dest = fs::File::open(&step.to).map_err(err)?;
    let mut left = vec![0; 128 * 1024];
    let mut right = vec![0; left.len()];
    loop {
        let n = src.read(&mut left).map_err(err)?;
        if n == 0 {
            break;
        }
        dest.read_exact(&mut right[..n]).map_err(err)?;
        if left[..n] != right[..n] {
            return Err("The copy differs from its source.".into());
        }
    }
    if dest.read(&mut right).map_err(err)? != 0 || rename::identity(&step.from)? != step.id {
        return Err("Source or destination changed.".into());
    }
    Ok(())
}
#[cfg(windows)]
fn shell(paths: &[PathBuf], recycle: bool) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{System::Com::*, UI::Shell::*},
        core::PCWSTR,
    };
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let first = paths.first().ok_or("Select a photo")?;
    // A dedicated STA owns the shell objects and presents the system dialogs.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(err)?;
        let result = (|| -> Result<()> {
            if !recycle {
                let file = wide(first);
                let info = OPENASINFO {
                    pcszFile: PCWSTR(file.as_ptr()),
                    pcszClass: PCWSTR::null(),
                    oaifInFlags: OAIF_EXEC,
                };
                return SHOpenWithDialog(None, &info).map_err(err);
            }
            let op: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            op.SetOperationFlags(
                FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_WANTNUKEWARNING | FOF_ALLOWUNDO,
            )
            .map_err(err)?;
            for path in paths {
                let root = path.ancestors().last().ok_or("No drive")?;
                if windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(wide(root).as_ptr()) != 3
                {
                    return Err("Recycle Bin is limited to fixed local drives.".into());
                }
                let path = wide(path);
                let item: IShellItem =
                    SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).map_err(err)?;
                op.DeleteItem(&item, None).map_err(err)?;
            }
            op.PerformOperations().map_err(err)?;
            if op.GetAnyOperationsAborted().map_err(err)?.as_bool() {
                return Err("Canceled. Refresh the folder before retrying.".into());
            }
            Ok(())
        })();
        CoUninitialize();
        result
    }
}
#[cfg(not(windows))]
fn shell(_: &[PathBuf], _: bool) -> Result<()> {
    Err("Windows shell integration only".into())
}
fn execute(files: Vec<PathBuf>, target: PathBuf, mode: Action, steps: Vec<Step>) -> Result<String> {
    if steps.is_empty() || plan(&files, &target, mode)? != steps {
        return Err("Selection or destination changed. Review again.".into());
    }
    match mode {
        Action::Copy => {
            for (i, step) in steps.iter().enumerate() {
                copy(step).map_err(|why| {
                    format!("{i} verified copies. Check {} • {why}", step.to.display())
                })?
            }
        }
        Action::Move => {
            rename::execute(&mut desk::db()?, &steps).map_err(|e| {
                format!("{e} • If interrupted, use Batch Rename recovery before continuing.")
            })?;
        }
        Action::Recycle => shell(
            &steps.iter().map(|s| s.from.clone()).collect::<Vec<_>>(),
            true,
        )?,
    }
    Ok(format!("Finished • {} files", steps.len()))
}
fn folder(root: &Path, name: &str) -> Result<PathBuf> {
    if !root.is_dir()
        || linked(root)
        || name.trim().is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return Err("Choose a single ordinary folder name".into());
    }
    let dest = root.join(name);
    fs::create_dir(&dest).map_err(err)?;
    Ok(dest)
}
#[derive(Default)]
pub struct Dialog {
    visible: bool,
    copy_only: bool,
    files: Vec<PathBuf>,
    root: PathBuf,
    dest: PathBuf,
    mode: Action,
    steps: Vec<Step>,
    folder: String,
    status: String,
    confirm: bool,
    job: Option<thread::JoinHandle<Result<String>>>,
    refresh: bool,
}
impl Dialog {
    /// Stage a cross-pane copy. Opening this dialog never touches files.
    pub(crate) fn open_copy(&mut self, files: Vec<PathBuf>, root: PathBuf, dest: PathBuf) {
        if self.job.is_none() && !self.visible {
            self.open(files, root);
            self.dest = dest;
            self.mode = Action::Copy;
            self.copy_only = true;
        }
    }
    pub fn open(&mut self, files: Vec<PathBuf>, root: PathBuf) {
        if self.job.is_none() {
            *self = Self {
                visible: true,
                files,
                root,
                ..Default::default()
            }
        }
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            let result = self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("File operation interrupted".into()));
            self.status = result.unwrap_or_else(|e| e);
            self.refresh = true;
            self.files.clear();
        }
        let modal = egui::Modal::new("grainstride_files".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 60.).clamp(240., 690.));
            ui.heading("Manage files");
            if self.job.is_some() {
                if ctx.input(|i| i.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose)
                }
                ui.spinner();
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            egui::ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 190.).max(200.))
                .show(ui, |ui| self.options(ui));
            ui.label(&self.status);
            if ui.button("Close").clicked() {
                self.visible = false
            }
        });
        if self.job.is_none() && (modal.should_close() || !self.visible) {
            let refresh = self.refresh;
            *self = Self::default();
            return refresh;
        }
        false
    }
    fn options(&mut self, ui: &mut egui::Ui) {
        ui.label(self.root.display().to_string());
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.folder).hint_text("New folder name"));
            if ui.button("Create folder").clicked() {
                match folder(&self.root, &self.folder) {
                    Ok(p) => {
                        self.refresh = true;
                        self.steps.clear();
                        self.dest = p;
                        self.status = "New folder created".into();
                        self.folder.clear()
                    }
                    Err(e) => self.status = e,
                }
            }
        });
        if self.files.is_empty() {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} photos", self.files.len()));
            if ui
                .add_enabled(
                    self.files.len() == 1 && cfg!(windows),
                    egui::Button::new("Open with…"),
                )
                .clicked()
            {
                let files = self.files.clone();
                self.job = Some(thread::spawn(move || {
                    shell(&files, false).map(|()| "Opened system dialog.".into())
                }));
            }
        });
        let old = self.mode;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Action::Copy, "Copy");
            ui.add_enabled_ui(cfg!(windows) && !self.copy_only, |ui| {
                ui.selectable_value(&mut self.mode, Action::Move, "Move");
                ui.selectable_value(&mut self.mode, Action::Recycle, "Recycle Bin");
            });
        });
        if old != self.mode {
            self.steps.clear();
            self.confirm = false
        }
        ui.small("Includes matching XMP sidecars. Other related files stay behind. Pause other file operations first.");
        if self.mode == Action::Recycle {
            ui.colored_label(ui.visuals().warn_fg_color,"Fixed Windows drives only. Cancel if Windows offers permanent deletion. Catalog data stays at the old paths.");
        } else {
            ui.small(if self.mode == Action::Move {
                "Move on the same drive, including catalog edits."
            } else {
                "Verify every file after copying. Catalog edits remain at the source."
            });
            if ui.button("Choose destination…").clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.dest = dir;
                self.steps.clear();
                self.confirm = false;
            }
            ui.label(self.dest.display().to_string());
        }
        if ui.button("Preview files").clicked() {
            self.confirm = false;
            self.status.clear();
            self.steps.clear();
            match plan(&self.files, &self.dest, self.mode) {
                Ok(s) => self.steps = s,
                Err(e) => self.status = e,
            }
        }
        if self.steps.is_empty() {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("file_list")
            .max_height(240.)
            .show_rows(ui, 22., self.steps.len(), |ui, range| {
                for i in range {
                    let s = &self.steps[i];
                    let text = if self.mode == Action::Recycle {
                        s.from.display().to_string()
                    } else {
                        format!("{} → {}", s.from.display(), s.to.display())
                    };
                    ui.add(egui::Label::new(&text).truncate())
                        .on_hover_text(text);
                }
            });
        ui.checkbox(
            &mut self.confirm,
            format!("I checked the {} files above", self.steps.len()),
        );
        let label = match self.mode {
            Action::Copy => "Copy and verify",
            Action::Move => "Move files",
            Action::Recycle => "Send to Windows Recycle Bin",
        };
        if ui
            .add_enabled(self.confirm, egui::Button::new(label))
            .clicked()
        {
            let files = self.files.clone();
            let to = self.dest.clone();
            let mode = self.mode;
            let steps = std::mem::take(&mut self.steps);
            self.job = Some(thread::spawn(move || execute(files, to, mode, steps)))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pane_transfer_is_a_preview_only() {
        let mut d = Dialog::default();
        let files = vec![PathBuf::from("first/a.nef")];
        d.open_copy(files.clone(), "first".into(), "second".into());
        assert!(d.visible && d.copy_only && d.mode == Action::Copy);
        assert!(d.steps.is_empty() && d.job.is_none() && !d.confirm);
        d.open_copy(Vec::new(), "other".into(), "somewhere".into());
        assert_eq!(d.files, files);
        assert_eq!(d.dest, PathBuf::from("second"));
    }
    #[test]
    fn shared_sidecars_and_conflicts() {
        let root = std::env::temp_dir().join(format!(
            "grainstride-files-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let dest = folder(&root, "copy").unwrap();
        assert!(folder(&root, "..").is_err());
        let files = ["photo.nef", "photo.jpg", "photo.xmp", "photo.nef.xmp"].map(|s| root.join(s));
        for p in &files {
            fs::write(p, b"placeholder").unwrap()
        }
        assert!(plan(&files[..1], &dest, Action::Copy).is_err());
        let steps = plan(&files[..2], &dest, Action::Copy).unwrap();
        assert_eq!(steps.len(), 4);
        copy(&steps[0]).unwrap();
        assert!(plan(&files[..2], &dest, Action::Copy).is_err());
        fs::remove_file(&steps[0].to).unwrap();
        for p in files {
            fs::remove_file(p).unwrap()
        }
        fs::remove_dir(dest).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
