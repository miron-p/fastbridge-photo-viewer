use super::*;
use egui::{Ui, vec2};
use std::collections::{HashMap, HashSet};
mod favorites;
use favorites::FolderDrag;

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
        // Match the root listing from library::scan, including OneDrive directories.
        // Only recursive scans need to skip reparse points to avoid loops.
        if entry.file_type().is_ok_and(|t| t.is_dir()) && library::visible_folder(&entry) {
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

impl Row {
    fn button(&self, ui: &mut Ui, current: bool, height: f32, width: f32) -> egui::Response {
        let text = ui.painter().layout_no_wrap(
            self.label.clone(),
            egui::TextStyle::Button.resolve(ui.style()),
            fg(),
        );
        let (r, response) = ui.allocate_exact_size(
            vec2(width.max(text.size().x + 29.), height),
            egui::Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                current,
                &self.label,
            )
        });
        let paint = ui.painter();
        if current || response.hovered() || response.has_focus() {
            let fill = if current {
                ui.visuals().selection.bg_fill
            } else {
                raised()
            };
            paint.rect_filled(r, 3., fill);
            if current { paint.vline(r.left() + 1., (r.top() + 3.)..=(r.bottom() - 3.), (2., accent())); }
            if response.has_focus() {
                paint.rect_stroke(r, 3., (1., accent()), egui::StrokeKind::Inside);
            }
        }
        let origin = r.left_center() + vec2(3., -6.);
        if self.depth == 0 {
            let drive = egui::Rect::from_min_size(origin, vec2(16., 12.));
            paint.rect_stroke(drive, 2., (1.5, muted()), egui::StrokeKind::Inside);
            paint.hline(drive.x_range(), origin.y + 5., (1., muted()));
            paint.circle_filled(origin + vec2(12., 8.), 1.2, accent());
        } else {
            let color = if ui.visuals().dark_mode {
                egui::Color32::from_rgb(235, 190, 105)
            } else {
                egui::Color32::from_rgb(161, 100, 19)
            };
            paint.rect_filled(egui::Rect::from_min_size(origin, vec2(7., 4.)), 1., color);
            paint.rect_filled(
                egui::Rect::from_min_size(origin + vec2(0., 2.), vec2(16., 10.)),
                1.5,
                color,
            );
        }
        paint.galley(r.left_center() + vec2(24., -text.size().y / 2.), text, fg());
        response.on_hover_text(format!("{}\nRight-click for Favorites; drag to rearrange Favorites", self.path.display()))
    }
}
#[derive(Default)]
pub struct Tree {
    pub(crate) favorites: favorites::Favorites,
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
        self.favorites.reload();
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
        for p in self
            .active
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty())
        {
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
                // Only synthesize a row for an unreadable ancestor. Never restore
                // a hidden entry omitted by a successful directory listing.
                if matches!(self.cache.get(&path), Some(Err(_)))
                    && let Some(next) = chain.get(&path)
                    && !next
                        .file_name()
                        .is_some_and(|s| s.as_encoded_bytes().starts_with(b"."))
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
        if self.roots.is_empty() || self.active != folder {
            self.change_folder(folder);
        }
        self.poll();
        let mut go = None;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.label(egui::RichText::new("Drives").weak());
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
                .on_hover_text("Refresh drives and folders. Hidden and system folders are omitted from the tree; open one directly by path if needed.")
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
        let height = (ui.text_style_height(&egui::TextStyle::Button) + 8.)
            .max(26.)
            .max(ui.spacing().interact_size.y);
        let indent = 16.;
        if self.reveal {
            self.reveal = false;
            if let Some(i) = self.rows.iter().position(|r| r.path == folder) {
                let y = (i as f32 * (height + 1.) - ui.available_height() * 0.43).max(0.);
                let x = (self.rows[i].depth as f32 * indent + 150. - width).max(0.);
                area = area.scroll_offset(vec2(x, y));
            }
        }
        area.show_rows(ui, height, self.rows.len(), |ui, range| {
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
                        ui.set_height(height);
                        let start = ui.cursor().min;
                        if row.depth > 0 {
                            let x = start.x + (row.depth - 1) as f32 * indent + 10.;
                            let guide = (1., muted().gamma_multiply(0.55));
                            ui.painter()
                                .vline(x, start.y - 1. ..=start.y + height, guide);
                            ui.painter().hline(x..=x + 6., start.y + height / 2., guide);
                        }
                        ui.add_space(row.depth as f32 * indent);
                        let icon =
                            ui.add_sized([20., height], egui::Button::new(arrow).frame(false));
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
                        let remaining = width - (ui.cursor().min.x - start.x) - 8.;
                        let response = row.button(ui, p == folder, height, remaining);
                        if response.drag_started() {
                            response.dnd_set_drag_payload(FolderDrag(p.clone()));
                        }
                        response.context_menu(|ui| self.favorites.context(ui, p));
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
    fn blank_browser_starts_with_drives_and_no_empty_folder() {
        let ctx = egui::Context::default();
        let mut tree = Tree::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                tree.ui(ui, Path::new(""), &[]);
            });
        });
        assert!(!tree.rows.is_empty());
        assert!(
            tree.rows
                .iter()
                .all(|row| row.depth == 0 && !row.path.as_os_str().is_empty())
        );
    }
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
        for name in [
            ".dotfolder",
            #[cfg(windows)]
            "hidden",
            #[cfg(windows)]
            "system",
        ] {
            let dir = root.join(name);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("private.jpg"), []).unwrap();
            #[cfg(windows)]
            if name != ".dotfolder" {
                assert!(
                    std::process::Command::new("attrib.exe")
                        .arg(if name == "hidden" { "+H" } else { "+S" })
                        .arg(&dir)
                        .status()
                        .unwrap()
                        .success()
                );
            }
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
    fn active_path_does_not_restore_hidden_branches() {
        let parent = std::env::current_dir().unwrap();
        for (name, listing) in [(".private", Err("Denied".into())), ("Hidden", Ok(vec![]))] {
            let hidden = parent.join(name);
            let active = hidden.join("Photos");
            let mut tree = Tree::default();
            tree.change_folder(&active);
            for p in active.ancestors() {
                tree.cache.insert(p.to_owned(), Err("Denied".into()));
            }
            tree.cache.insert(parent.clone(), listing);
            tree.rebuild(&egui::Context::default(), &[]);
            assert!(tree.rows.iter().any(|r| r.path == parent));
            assert!(!tree.rows.iter().any(|r| r.path.starts_with(&hidden)));
        }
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
