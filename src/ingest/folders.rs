//! Read-only projection of selected source files. No directory enumeration or writes.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Preview {
    selection: Vec<bool>,
    cursor: usize,
    pending: BTreeMap<PathBuf, Counts>,
    rows: Vec<(PathBuf, Counts)>,
    error: Option<String>,
    focus: usize,
}

#[test]
fn groups_selected_files_by_copy_path_and_restarts_incomplete_work() {
    let mut settings = Settings {
        root: "card".into(),
        by_date: true,
        ..Default::default()
    };
    let mut files: Vec<_> = (0..1200)
        .map(|i| Entry {
            src: settings.root.join("DCIM").join(format!("{i}.NEF")),
            selected: true,
            day: Some(i % 2),
            capture: Default::default(),
            id: (0, 0, 0, 0),
            existing: None,
        })
        .collect();
    let mut tree = Preview::default();
    assert!(!tree.advance(&settings, &files));
    files[0].selected = false;
    assert!(!tree.advance(&settings, &files));
    assert!(!tree.advance(&settings, &files));
    assert!(tree.advance(&settings, &files));
    assert_eq!(tree.rows.len(), 5);
    assert_eq!(tree.rows[0].1.files, 1199);
    assert_eq!(tree.rows[2].0, Path::new("1970-01-01").join("DCIM"));
    assert_eq!(tree.rows[2].1.files, 599);
    assert_eq!(tree.rows[2].1.example, 2);
    assert_eq!(tree.rows[4].1.files, 600);
    settings.prefix = "../".into();
    let mut invalid = Preview::default();
    assert!(invalid.advance(&settings, &files));
    assert!(invalid.error.is_some() && invalid.rows.is_empty());
}

struct Counts {
    files: usize,
    example: usize,
}

impl Preview {
    // Settings cannot change on this tab. The owner drops the projection
    // on exit, layout fallback, rescan, date enrichment or preflight.
    fn advance(&mut self, settings: &Settings, files: &[Entry]) -> bool {
        if self.selection.len() != files.len()
            || self
                .selection
                .iter()
                .zip(files)
                .any(|(&s, f)| s != f.selected)
        {
            *self = Self {
                selection: files.iter().map(|f| f.selected).collect(),
                ..Default::default()
            };
        }
        if self.error.is_some() || self.cursor == files.len() {
            return true;
        }
        let end = (self.cursor + 512).min(files.len());
        for index in self.cursor..end {
            let file = &files[index];
            if !file.selected {
                continue;
            }
            let mut path = match relative(settings, file) {
                Ok(path) => path,
                Err(e) => {
                    self.error = Some(format!("{} — {e}", crate::name(&file.src)));
                    return true;
                }
            };
            while path.pop() {
                if let Some(count) = self.pending.get_mut(&path) {
                    count.files += 1;
                } else {
                    self.pending.insert(
                        path.clone(),
                        Counts {
                            files: 1,
                            example: index,
                        },
                    );
                }
            }
        }
        self.cursor = end;
        if end != files.len() {
            return false;
        }
        self.rows = std::mem::take(&mut self.pending).into_iter().collect();
        true
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, settings: &Settings, files: &[Entry]) {
        if !self.advance(settings, files) {
            ui.label(format!("Planning {} of {}", self.cursor, files.len()));
            ui.ctx().request_repaint();
            return;
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
            return;
        }
        if self.rows.is_empty() {
            ui.label("Select files in Preview to see their folders.");
            return;
        }
        ui.small("Selected files including subfolders. Choose a folder for an example.");
        let reserve = if settings.backup.as_os_str().is_empty() {
            48.
        } else {
            80.
        };
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - reserve).clamp(48., 540.);
        egui::ScrollArea::vertical()
            .id_salt("planned_tree")
            .min_scrolled_height(48.)
            .max_height(height)
            .show_rows(ui, 21., self.rows.len(), |ui, range| {
                for i in range {
                    let (folder, count) = &self.rows[i];
                    let name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or("Destination".into());
                    let indent = (folder.components().count().min(7) * 10) as f32;
                    ui.horizontal(|ui| {
                        ui.add_space(indent);
                        let label = format!("{}   {name}", count.files);
                        let row = egui::Button::new(label)
                            .selected(self.focus == i)
                            .truncate();
                        if ui
                            .add_sized([ui.available_width(), 21.], row)
                            .on_hover_text(settings.destination.join(folder).display().to_string())
                            .clicked()
                        {
                            self.focus = i;
                        }
                    });
                }
            });
        ui.separator();
        let sample = self.rows[self.focus].1.example;
        if let Ok(rel) = relative(settings, &files[sample]) {
            for (label, root) in [
                ("First copy", &settings.destination),
                ("Second copy", &settings.backup),
            ] {
                if !root.as_os_str().is_empty() {
                    let name = root
                        .file_name()
                        .unwrap_or(root.as_os_str())
                        .to_string_lossy();
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{label}  ·  {name}"))
                                .small()
                                .strong(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(root.display().to_string());
                    path_preview(ui, "", &root.join(&rel), true);
                }
            }
        }
    }
}
