use super::*;
use egui::{Ui, vec2};
use std::collections::{HashMap, HashSet};

#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    // This bitmask includes mapped drives and does not probe their media.
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0u8..26)
        .filter(|&i| mask & (1u32 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i) as char)))
        .collect()
}
#[cfg(not(windows))]
fn drives() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}

type Listing = Result<Vec<PathBuf>, String>;
fn list(path: &Path) -> Listing {
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && library::visible_folder(&entry)
            && !library::is_link(&entry.path())
        {
            dirs.push(entry.path());
        }
    }
    dirs.sort_by_cached_key(|p| name(p).to_lowercase());
    Ok(dirs)
}
struct Row {
    path: PathBuf,
    depth: usize,
    label: String,
}
#[derive(Default)]
pub struct Tree {
    roots: Vec<PathBuf>,
    active: PathBuf,
    opened: HashSet<PathBuf>,
    manual: HashSet<PathBuf>,
    cache: HashMap<PathBuf, Listing>,
    jobs: Vec<(PathBuf, mpsc::Receiver<Listing>)>,
    rows: Vec<Row>,
    count: usize,
    reveal: bool,
    dirty: bool,
}
impl Tree {
    pub(crate) fn cached_children(&self, p: &Path) -> &[PathBuf] {
        self.cache
            .get(p)
            .and_then(|r| r.as_ref().ok())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn refresh(&mut self) {
        self.roots = drives();
        self.opened.clear();
        self.manual.clear();
        self.cache.clear();
        self.active.clear();
        self.dirty = true;
    }
    fn change_folder(&mut self, p: &Path) {
        if self.roots.is_empty() {
            self.roots = drives();
        }
        // Keep explicit expansions but don't accumulate every visited path.
        self.opened
            .retain(|q| p.starts_with(q) || self.manual.contains(q));
        self.cache.retain(|q, _| self.opened.contains(q));
        self.active = p.to_owned();
        self.opened.extend(p.ancestors().map(Path::to_owned));
        self.cache.remove(p);
        self.dirty = true;
        self.reveal = true;
    }
    fn poll(&mut self) {
        let mut i = 0;
        while i < self.jobs.len() {
            let result = match self.jobs[i].1.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(_) => Err("Folder worker stopped".into()),
                Ok(v) => v,
            };
            let (p, _) = self.jobs.swap_remove(i);
            if p != self.active && self.opened.contains(&p) {
                if self.active.starts_with(&p) {
                    self.reveal = true;
                }
                self.cache.insert(p, result);
            }
            self.dirty = true;
        }
    }
    fn request(&mut self, p: &Path, ctx: &egui::Context) {
        if self.jobs.len() >= 2 || self.jobs.iter().any(|(q, _)| q == p) {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.jobs.push((p.to_owned(), rx));
        let dir = p.to_owned();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(list(&dir));
            ctx.request_repaint();
        });
    }
    fn toggle(&mut self, p: &Path) {
        if !self.opened.insert(p.to_owned()) {
            self.opened.retain(|q| !q.starts_with(p));
            self.manual.retain(|q| !q.starts_with(p));
            self.cache.retain(|q, _| !q.starts_with(p));
        } else {
            self.manual.extend(p.ancestors().map(Path::to_owned));
        }
        self.dirty = true;
    }
    fn rebuild(&mut self, ctx: &egui::Context, children: &[PathBuf]) {
        self.rows.clear();
        let mut roots = self.roots.clone();
        let mut chain = HashMap::new();
        for p in self.active.ancestors() {
            if let Some(parent) = p.parent() {
                chain.insert(parent.to_owned(), p.to_owned());
            } else if !roots.iter().any(|r| r == p) {
                roots.push(p.to_owned());
            }
        }
        let mut stack: Vec<_> = roots.into_iter().rev().map(|p| (p, 0usize)).collect();
        while let Some((path, depth)) = stack.pop() {
            if self.opened.contains(&path) {
                let items = if path == self.active {
                    children
                } else if let Some(listing) = self.cache.get(&path) {
                    listing.as_deref().unwrap_or_default()
                } else {
                    self.request(&path, ctx);
                    &[]
                };
                // Reveal the current branch immediately while siblings arrive.
                if let Some(next) = chain.get(&path)
                    && !items.contains(next)
                {
                    stack.push((next.clone(), depth + 1));
                }
                stack.extend(items.iter().rev().map(|p| (p.clone(), depth + 1)));
            }
            let label = if depth == 0 {
                path.display().to_string()
            } else {
                name(&path)
            };
            self.rows.push(Row { path, depth, label });
        }
        self.count = children.len();
        self.dirty = false;
    }
    pub fn ui(&mut self, ui: &mut Ui, folder: &Path, children: &[PathBuf]) -> Option<PathBuf> {
        if self.active != folder {
            self.change_folder(folder);
        }
        self.poll();
        let mut go = None;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for root in &self.roots {
                if ui
                    .selectable_label(folder.starts_with(root), root.display().to_string())
                    .on_hover_text("Open drive")
                    .clicked()
                {
                    go = Some(root.clone());
                }
            }
            refresh = ui
                .small_button("↻")
                .on_hover_text("Refresh drives and folders")
                .clicked();
        });
        if refresh {
            self.refresh();
            self.change_folder(folder);
        }
        if self.dirty || self.count != children.len() {
            self.rebuild(ui.ctx(), children);
        }
        let mut toggle = None;
        let mut area = egui::ScrollArea::both()
            .id_salt("folder_tree")
            .auto_shrink([false, false]);
        ui.spacing_mut().item_spacing = vec2(2., 1.);
        let width = ui.available_width();
        if self.reveal {
            self.reveal = false;
            if let Some(i) = self.rows.iter().position(|r| r.path == folder) {
                let y = (i as f32 * 23. - ui.available_height() * 0.43).max(0.);
                let x = (self.rows[i].depth as f32 * 15. + 140. - width).max(0.);
                area = area.scroll_offset(vec2(x, y));
            }
        }
        area.show_rows(ui, 22., self.rows.len(), |ui, range| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            for idx in range {
                let row = &self.rows[idx];
                let p = &row.path;
                let open = self.opened.contains(p);
                let error = self.cache.get(p).and_then(|r| r.as_ref().err());
                let loading = open && p != folder && !self.cache.contains_key(p);
                let arrow = if error.is_some() {
                    "!"
                } else if loading {
                    "…"
                } else {
                    ""
                };
                ui.push_id(p, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(22.);
                        ui.add_space(row.depth as f32 * 15.);
                        let icon = ui.add_sized([18., 20.], egui::Button::new(arrow).frame(false));
                        if arrow.is_empty() {
                            let c = icon.rect.center();
                            let (a, b) = if open {
                                (vec2(4., 0.), vec2(0., 3.))
                            } else {
                                (vec2(0., 4.), vec2(3., 0.))
                            };
                            ui.painter().add(egui::Shape::convex_polygon(
                                vec![c - a - b, c + a - b, c + b],
                                if icon.hovered() { accent() } else { muted() },
                                egui::Stroke::NONE,
                            ));
                        }
                        if icon
                            .on_hover_text(
                                error.map_or(
                                    if open { "Collapse" } else { "Expand" },
                                    String::as_str,
                                ),
                            )
                            .clicked()
                        {
                            toggle = Some(p.clone());
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(15., 14.), egui::Sense::hover());
                        let color = if p == folder { accent() } else { muted() };
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(r.min, vec2(7., 4.)),
                            1.,
                            color,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(r.min + vec2(0., 2.), vec2(14., 10.)),
                            1.,
                            color,
                        );
                        let response = ui
                            .selectable_label(
                                p == folder,
                                egui::RichText::new(&row.label).size(13.),
                            )
                            .on_hover_text(p.display().to_string());
                        if response.clicked() {
                            go = Some(p.clone());
                        }
                    });
                });
            }
        });
        if let Some(p) = toggle {
            self.toggle(&p);
            ui.ctx().request_repaint();
        }
        go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deep_branch_and_collapse() {
        let root = std::env::current_dir().unwrap();
        let p = root.join("one/two/three/four/five/six/seven/eight");
        let mut t = Tree::default();
        t.change_folder(&p);
        // Simulate unreadable parents. The active branch must still be reachable.
        for a in p.ancestors() {
            t.cache.insert(a.to_owned(), Err("Access denied".into()));
        }
        let ctx = egui::Context::default();
        t.rebuild(&ctx, &[p.join("sub")]);
        let row = t.rows.iter().find(|r| r.path == p).unwrap();
        assert_eq!(row.depth, p.ancestors().count() - 1);
        assert_eq!(
            t.rows
                .iter()
                .find(|r| r.path == p.join("sub"))
                .unwrap()
                .depth,
            row.depth + 1
        );
        t.toggle(&root);
        t.rebuild(&ctx, &[]);
        assert!(!t.rows.iter().any(|r| r.path == p));
    }
    #[test]
    fn hidden_folders_are_excluded_from_tree_and_recursive_scan() {
        let root = std::env::temp_dir().join(format!("fastbridge-hidden-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let photos = root.join("Photos");
        std::fs::create_dir(&photos).unwrap();
        for name in [".hidden", ".system"] {
            let dir = root.join(name);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("private.jpg"), []).unwrap();
            #[cfg(windows)]
            assert!(
                std::process::Command::new("attrib.exe")
                    .arg(if name == ".hidden" { "+H" } else { "+S" })
                    .arg(&dir)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let listing = list(&root).unwrap();
        let pages: Vec<_> = library::scan(root.clone(), Default::default(), true)
            .iter()
            .collect();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(listing, [photos]);
        assert!(pages.iter().all(|p| p.files.is_empty()));
        assert!(pages.into_iter().flat_map(|p| p.folders).eq(listing));
    }

    #[test]
    fn missing_folder_is_reported() {
        assert!(
            list(&std::env::temp_dir().join(format!("absent-grainstride-{}", std::process::id())))
                .is_err()
        );
    }
    #[cfg(windows)]
    #[test]
    fn includes_all_windows_drives() {
        let roots = drives();
        assert!(!roots.is_empty());
        let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        assert_eq!(roots.len(), mask.count_ones() as usize);
    }
}
