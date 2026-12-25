//! Profile-level folder shortcuts. These never operate on the target directory.
use super::*;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

const KEY: &str = "folder-favorites";

#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::{
        Foundation::HANDLE,
        System::Com::CoTaskMemFree,
        UI::Shell::{KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath},
    };
    // Resolve OneDrive and other redirected locations without checking network media.
    // SAFETY: the shell returns a null-terminated string owned by the caller.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, HANDLE::default()).ok()?;
        if raw.is_null() {
            return None;
        }
        let path = PathBuf::from(std::ffi::OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0.cast()));
        Some(path)
    }
}

fn system_places() -> &'static [(&'static str, PathBuf)] {
    static PLACES: std::sync::OnceLock<Vec<(&str, PathBuf)>> = std::sync::OnceLock::new();
    PLACES.get_or_init(|| {
        #[cfg(windows)]
        let (home, pictures, desktop) = {
            use windows::Win32::UI::Shell::{
                FOLDERID_Desktop, FOLDERID_Pictures, FOLDERID_Profile,
            };
            (
                known_folder(&FOLDERID_Profile),
                known_folder(&FOLDERID_Pictures),
                known_folder(&FOLDERID_Desktop),
            )
        };
        #[cfg(not(windows))]
        let (home, pictures, desktop): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) =
            (None, None, None);
        let home = home.or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
        });
        [
            (
                "Pictures",
                pictures.or_else(|| home.as_ref().map(|p| p.join("Pictures"))),
            ),
            (
                "Desktop",
                desktop.or_else(|| home.as_ref().map(|p| p.join("Desktop"))),
            ),
            ("Home", home),
        ]
        .into_iter()
        .filter_map(|(name, path)| Some((name, path?)))
        .collect()
    })
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Pin {
    path: PathBuf,
    label: String,
}
pub(crate) struct FolderDrag(pub(crate) PathBuf);
enum Edit {
    Place(Option<PathBuf>),
    Move(isize),
    Rename(String),
    Remove,
}
fn update(list: &mut Vec<Pin>, path: &Path, change: Edit) {
    let pos = list.iter().position(|p| p.path == path);
    match change {
        Edit::Place(before) => {
            if path.as_os_str().is_empty() || before.as_deref() == Some(path) {
                return;
            }
            let pin = if let Some(i) = pos {
                list.remove(i)
            } else {
                let folder = name(path);
                Pin {
                    path: path.to_owned(),
                    label: if folder.is_empty() {
                        path.display().to_string()
                    } else {
                        folder
                    },
                }
            };
            let index = list
                .iter()
                .position(|p| Some(&p.path) == before.as_ref())
                .unwrap_or(list.len());
            list.insert(index, pin);
        }
        Edit::Move(delta) => {
            if let Some(i) = pos
                && let Some(j) = i.checked_add_signed(delta)
                && j < list.len()
            {
                list.swap(i, j)
            }
        }
        Edit::Rename(label) => {
            if let Some(i) = pos
                && !label.trim().is_empty()
            {
                list[i].label = label.trim().into()
            }
        }
        Edit::Remove => {
            if let Some(i) = pos {
                list.remove(i);
            }
        }
    }
}
fn store(db: &mut Connection, path: &Path, change: Edit) -> Result<Vec<Pin>, String> {
    // Merge against the latest state, including shortcuts edited in another window.
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let mut list = desk::get::<Vec<Pin>>(&tx, KEY)?;
    update(&mut list, path, change);
    desk::put(&tx, KEY, &list)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(list)
}
#[derive(Default)]
pub(crate) struct Favorites {
    pins: Vec<Pin>,
    loaded: bool,
    error: Option<String>,
    rename: Option<(PathBuf, String)>,
}
impl Favorites {
    pub(crate) fn reload(&mut self) {
        self.loaded = false;
    }
    fn load(&mut self) {
        if !self.loaded {
            self.loaded = true;
            match desk::db().and_then(|db| desk::get(&db, KEY)) {
                Ok(list) => {
                    self.pins = list;
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
        }
    }
    fn change(&mut self, path: &Path, edit: Edit) {
        match desk::db().and_then(|mut db| store(&mut db, path, edit)) {
            Ok(list) => {
                self.pins = list;
                self.error = None;
                self.loaded = true;
            }
            Err(e) => self.error = Some(e),
        }
    }
    pub(crate) fn context(&mut self, ui: &mut Ui, path: &Path) {
        self.load();
        if let Some(i) = self.pins.iter().position(|p| p.path == path) {
            if self.rename.as_ref().is_some_and(|(p, _)| p == path) {
                let (_, label) = self.rename.as_mut().unwrap();
                let input = ui.add(
                    egui::TextEdit::singleline(label)
                        .char_limit(64)
                        .desired_width(165.),
                );
                let valid = !label.trim().is_empty();
                if ui
                    .add_enabled(valid, egui::Button::new("Save name"))
                    .clicked()
                    || (valid
                        && input.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    let (_, text) = self.rename.take().unwrap();
                    self.change(path, Edit::Rename(text));
                    ui.close_menu();
                }
                if ui.button("Cancel").clicked() {
                    self.rename = None;
                    ui.close_menu();
                }
                return;
            }
            if ui.button("Rename shortcut…").clicked() {
                self.rename = Some((path.to_owned(), self.pins[i].label.clone()));
            }
            for (name, delta, enabled) in [
                ("Move up", -1, i > 0),
                ("Move down", 1, i + 1 < self.pins.len()),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                    self.change(path, Edit::Move(delta));
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui.button("Remove from Favorites").clicked() {
                self.change(path, Edit::Remove);
                ui.close_menu();
            }
        } else if ui.button("Add to Favorites").clicked() {
            self.change(path, Edit::Place(None));
            ui.close_menu();
        }
        if let Some(e) = &self.error {
            ui.label(e);
        }
    }
    pub(crate) fn drop_target(&mut self, ui: &Ui, r: &egui::Response, before: Option<&Path>) {
        if r.dnd_hover_payload::<FolderDrag>().is_some() {
            ui.painter()
                .hline(r.rect.x_range(), r.rect.top(), (2., accent()));
        }
        if let Some(item) = r.dnd_release_payload::<FolderDrag>() {
            self.change(&item.0, Edit::Place(before.map(Path::to_owned)));
            ui.ctx().request_repaint();
        }
    }
    fn toggle(&mut self, ui: &mut Ui, folder: &Path) {
        let pinned = self.pins.iter().any(|p| p.path == folder);
        let label = if pinned {
            "★  Remove favorite"
        } else {
            "+  Add favorite"
        };
        let button = ui
            .add_enabled(
                !folder.as_os_str().is_empty(),
                egui::Button::new(label).truncate(),
            )
            .on_hover_text(if pinned {
                "Remove current folder from Favorites"
            } else {
                "Add current folder to Favorites"
            });
        if button.clicked() {
            self.change(
                folder,
                if pinned {
                    Edit::Remove
                } else {
                    Edit::Place(None)
                },
            );
        }
        self.drop_target(ui, &button, None);
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, "Favorites unavailable")
                .on_hover_text(e);
        }
    }
    fn list(&mut self, ui: &mut Ui, folder: &Path) -> Option<PathBuf> {
        let mut go = None;
        for i in 0..self.pins.len() {
            let Some(pin) = self.pins.get(i) else { break };
            let path = pin.path.clone();
            let button = ui
                .push_id(&path, |ui| {
                    ui.add(
                        egui::Button::new(format!("★  {}", pin.label))
                            .selected(path == folder)
                            .frame(path == folder)
                            .truncate()
                            .min_size(vec2(0., 25.))
                            .sense(egui::Sense::click_and_drag()),
                    )
                    .on_hover_text(path.display().to_string())
                })
                .inner;
            if button.clicked() {
                go = Some(path.clone());
            }
            if button.drag_started() {
                button.dnd_set_drag_payload(FolderDrag(path.clone()));
            }
            self.drop_target(ui, &button, Some(&path));
            button.context_menu(|ui| self.context(ui, &path));
        }
        go
    }
    pub(crate) fn strip(&mut self, ui: &mut Ui, folder: &Path) -> Option<PathBuf> {
        // Keep the drive selector and tree usable even with a very short top dock.
        let available = ui.available_height();
        if available < 173. {
            return None;
        }
        self.load();
        let mut go = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            self.toggle(ui, folder);
            if !self.pins.is_empty() && available >= 212. {
                egui::ScrollArea::vertical()
                    .id_salt("pins")
                    .max_height((available * 0.23).min(110.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| go = self.list(ui, folder));
            }
            ui.separator();
        });
        go
    }
    pub(crate) fn panel(
        &mut self,
        ui: &mut Ui,
        folder: &Path,
        recent: &[PathBuf],
    ) -> Option<PathBuf> {
        self.load();
        self.toggle(ui, folder);
        let mut go = self.list(ui, folder);
        if self.pins.is_empty() {
            ui.label("Drag folders here or pin the current folder.");
        }
        ui.separator();
        ui.strong("Places");
        let mut places = Vec::new();
        if let Some(samples) = crate::portable::samples() {
            places.push(("Sample photos", samples.to_owned()));
        }
        places.extend(system_places().iter().cloned());
        for (label, path) in places {
            let r = ui
                .selectable_label(folder == path, label)
                .on_hover_text(path.display().to_string());
            r.context_menu(|ui| self.context(ui, &path));
            if r.clicked() {
                go = Some(path);
            }
        }
        if !recent.is_empty() {
            ui.separator();
            ui.strong("Recent folders");
            for path in recent {
                let r = ui
                    .add(
                        egui::Button::new(path.display().to_string())
                            .truncate()
                            .frame(false),
                    )
                    .on_hover_text(path.display().to_string());
                r.context_menu(|ui| self.context(ui, path));
                if r.clicked() {
                    go = Some(path.clone());
                }
            }
        }
        go
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn places_follow_windows_shell_redirection() {
        use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Pictures};
        for (name, id) in [
            ("Desktop", FOLDERID_Desktop),
            ("Pictures", FOLDERID_Pictures),
        ] {
            if let Some(path) = known_folder(&id) {
                assert!(path.is_absolute());
                assert!(system_places().contains(&(name, path)));
            }
        }
    }
    #[test]
    fn favorites_merge_without_touching_missing_directories() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT)", [])
            .unwrap();
        let a = Path::new("remote/album");
        let b = Path::new("other/album");
        store(&mut db, a, Edit::Place(None)).unwrap();
        store(&mut db, a, Edit::Rename(" First ".into())).unwrap();
        store(&mut db, b, Edit::Place(Some(a.to_owned()))).unwrap();
        let pins = store(&mut db, b, Edit::Place(None)).unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].label, "First");
        assert_eq!(pins[1].path, b);
        store(&mut db, b, Edit::Move(-1)).unwrap();
        assert_eq!(desk::get::<Vec<Pin>>(&db, KEY).unwrap()[0].path, b);
        assert_eq!(store(&mut db, b, Edit::Remove).unwrap(), &pins[..1]);
    }
}
