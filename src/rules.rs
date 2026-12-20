use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    kind: usize,
    value: String,
    children: Vec<Rule>,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            kind: 2,
            value: String::new(),
            children: vec![],
        }
    }
}
impl Rule {
    fn group() -> Self {
        Self {
            kind: 0,
            ..Default::default()
        }
    }
    pub(crate) fn matches(&self, p: &Path, m: &catalog::Mark) -> bool {
        let contains = |s: &str| s.to_lowercase().contains(&self.value.to_lowercase());
        match self.kind {
            0 => self.children.iter().all(|c| c.matches(p, m)),
            1 => self.children.iter().any(|c| c.matches(p, m)),
            2 => contains(&name(p)),
            3 => decode::extension(p).eq_ignore_ascii_case(self.value.trim_start_matches('.')),
            4 => m.keywords.iter().any(|s| contains(s)),
            5 => m.label.eq_ignore_ascii_case(&self.value),
            6 => self.value.parse::<u8>().is_ok_and(|v| m.stars >= v),
            7 => p.parent().is_some_and(|p| contains(&p.to_string_lossy())),
            _ => false,
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, depth: usize) {
        let names = [
            "All (AND)",
            "Any (OR)",
            "Name contains",
            "Type is",
            "Keyword contains",
            "Label is",
            "At least stars",
            "Folder contains",
        ];
        let group = self.kind < 2;
        egui::ComboBox::from_id_salt("op")
            .selected_text(*names.get(self.kind).unwrap_or(&"Invalid"))
            .show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    if (i < 2) == group {
                        ui.selectable_value(&mut self.kind, i, *n);
                    }
                }
            });
        if !group {
            ui.text_edit_singleline(&mut self.value);
            return;
        }
        let mut delete = None;
        for (i, c) in self.children.iter_mut().enumerate() {
            ui.indent(i, |ui| {
                ui.horizontal_top(|ui| {
                    if ui.small_button("−").clicked() {
                        delete = Some(i);
                    }
                    ui.vertical(|ui| c.ui(ui, depth + 1));
                });
            });
        }
        if let Some(i) = delete {
            self.children.remove(i);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("+ Rule").clicked() {
                self.children.push(Self::default());
            }
            if depth < 5 && ui.button("+ Group").clicked() {
                self.children.push(Self::group());
            }
        });
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Search {
    roots: Vec<PathBuf>,
    rule: Option<Rule>,
    title: String,
}
impl Browser {
    pub(super) fn advanced_search(&mut self, ui: &mut egui::Ui) {
        let w = &mut self.extra;
        let mut run = false;
        ui.collapsing("Multi-folder rules", |ui| {
            let d = &mut w.search_draft;
            if ui.button("+ Current folder").clicked() && !d.roots.contains(&self.nav.folder) {
                d.roots.push(self.nav.folder.clone());
            }
            if ui.button("+ Choose folder").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
                && !d.roots.contains(&p)
            {
                d.roots.push(p);
            }
            d.roots.retain(|p| {
                !ui.horizontal(|ui| {
                    let remove = ui.small_button("×").clicked();
                    ui.label(p.display().to_string());
                    remove
                })
                .inner
            });
            ui.small("Includes subfolders. Match across the union of roots.");
            d.rule.get_or_insert_with(Rule::group).ui(ui, 0);
            ui.add(egui::TextEdit::singleline(&mut d.title).hint_text("Search name"));
            let mut changed = false;
            let searches = w.searches.get_or_insert_with(|| {
                desk::db()
                    .and_then(|c| desk::get(&c, "rules10"))
                    .unwrap_or_default()
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!d.roots.is_empty(), egui::Button::new("Run"))
                    .clicked()
                {
                    run = true;
                }
                if ui
                    .add_enabled(
                        !d.roots.is_empty() && !d.title.trim().is_empty(),
                        egui::Button::new(if searches.contains_key(&d.title) {
                            "Update"
                        } else {
                            "Save"
                        }),
                    )
                    .clicked()
                {
                    searches.insert(d.title.clone(), d.clone());
                    changed = true;
                }
            });
            searches.retain(|n, s| {
                let mut keep = true;
                ui.horizontal(|ui| {
                    if ui.button(n).clicked() {
                        *d = s.clone();
                        run = true;
                    }
                    if ui.button("Edit").clicked() {
                        *d = s.clone();
                    }
                    if ui.button("×").clicked() {
                        keep = false;
                        changed = true;
                    }
                });
                keep
            });
            if changed && let Err(e) = desk::db().and_then(|c| desk::put(&c, "rules10", searches)) {
                self.desk.message = e;
            }
        });
        if run {
            let d = w.search_draft.clone();
            self.run_roots(d.roots, d.rule);
        }
    }
    pub(crate) fn run_roots(&mut self, roots: Vec<PathBuf>, rule: Option<Rule>) {
        let Some(first) = roots.first() else {
            return;
        };
        self.nav.recursive = true;
        self.navigate(first.clone());
        self.org.filter.rule = rule;
        self.org.filter.roots = roots.clone();
        let first = self.nav.scan.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(2);
        self.nav.scan = Some(rx);
        let ctx = self.nav.ctx.clone();
        std::thread::spawn(move || {
            let mut result = library::Page::default();
            for source in std::iter::once(first).chain(
                roots
                    .into_iter()
                    .skip(1)
                    .map(|p| library::scan(p, ctx.clone(), true)),
            ) {
                for mut page in source {
                    result.files.append(&mut page.files);
                    result.sidecars.append(&mut page.sidecars);
                    result.stamps.extend(page.stamps);
                    result.skipped += page.skipped + usize::from(page.message.is_some());
                }
            }
            result.files.sort();
            result.files.dedup();
            result.sidecars.sort();
            result.sidecars.dedup();
            result.done = true;
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}
#[test]
fn nested_matches() {
    let mut group = Rule::group();
    group.children.push(Rule {
        value: "mountain".into(),
        ..Default::default()
    });
    group.children.push(Rule {
        kind: 1,
        children: ["nef", "arw"]
            .map(|v| Rule {
                kind: 3,
                value: v.into(),
                ..Default::default()
            })
            .to_vec(),
        ..Default::default()
    });
    assert!(group.matches(Path::new("Mountain.ARW"), &Default::default()));
    assert!(!group.matches(Path::new("Mountain.jpg"), &Default::default()));
}
