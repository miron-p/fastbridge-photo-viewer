//! Review the staged output without reading any files on the UI thread.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Choice {
    Publish,
    Cancel,
}

pub(super) fn show(
    ctx: &egui::Context,
    staged: &Staged,
    changed_only: &mut bool,
) -> Option<Choice> {
    Review {
        dir: &staged.dir,
        proof: staged.proof,
        title: &staged.title,
        rows: &staged.rows,
        update: staged.previous.is_some(),
        index_changed: staged.index_changed,
        files: staged.pending.entries.len(),
        bytes: staged
            .pending
            .entries
            .iter()
            .map(|(_, len, _)| *len as u64)
            .sum(),
    }
    .dialog(ctx, changed_only)
}

struct Review<'a> {
    dir: &'a Path,
    proof: bool,
    title: &'a str,
    rows: &'a [(String, String, Change)],
    update: bool,
    index_changed: bool,
    files: usize,
    bytes: u64,
}

fn category(change: Change) -> usize {
    match change {
        Change::Added => 0,
        Change::Changed => 1,
        Change::Repaired => 2,
        Change::Reused => 3,
    }
}

const LABELS: [&str; 4] = ["Added", "Changed", "Repaired", "Reused"];

impl Review<'_> {
    fn dialog(&self, ctx: &egui::Context, changed_only: &mut bool) -> Option<Choice> {
        let screen = ctx.screen_rect();
        let mut totals = [0usize; 4];
        for (_, _, change) in self.rows {
            totals[category(*change)] += 1;
        }
        let changed = self.rows.len() - totals[3];
        let publish = self.index_changed || changed > 0 || self.files > 0;
        let mut choice = None;
        let modal = egui::Modal::new("local-site-review".into()).show(ctx, |ui| {
            ui.set_width((screen.width() - 52.).clamp(270., 640.));
            let top = ui.cursor().top();
            let heading = if self.proof {
                "Client proof"
            } else {
                "Web gallery"
            };
            ui.heading(format!("{heading}  ·  Review local changes"));
            let title = self.title.trim();
            let title = if title.is_empty() {
                "Your photographs"
            } else {
                title
            };
            ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate())
                .on_hover_text(title);
            let folder = self.dir.display().to_string();
            ui.add(egui::Label::new(&folder).truncate())
                .on_hover_text(folder);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for (label, total) in LABELS.iter().zip(totals) {
                    ui.strong(total.to_string());
                    ui.label(*label);
                    ui.add_space(6.);
                }
            });
            let index = match (self.update, self.index_changed) {
                (false, _) => "New index.html",
                (true, true) => "Replace index.html",
                (true, false) => "Keep index.html",
            };
            ui.label(format!(
                "{index}    ·    {} new JPEGs ({:.2} MB)",
                self.files,
                self.bytes as f64 / 1e6
            ));
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(changed_only, "Changes only");
                ui.weak(format!("{} photos in total", self.rows.len()));
            });
            let height = (screen.height() - (ui.cursor().top() - top) - 154.).clamp(50., 310.);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                let count = if *changed_only {
                    changed
                } else {
                    self.rows.len()
                };
                if count == 0 {
                    ui.set_height(height);
                    ui.label(if self.index_changed {
                        "Only the page changes. All photo previews will be reused."
                    } else {
                        "Up to date. All photo previews match."
                    });
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(("web-change-list", *changed_only))
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show_rows(ui, 22., count, |ui, range| {
                        let rows = self
                            .rows
                            .iter()
                            .filter(|row| !*changed_only || row.2 != Change::Reused);
                        for (id, file, change) in rows.skip(range.start).take(range.len()) {
                            ui.horizontal(|ui| {
                                ui.set_height(22.);
                                ui.add_sized([68., 22.], egui::Label::new(id.as_str()));
                                ui.add_sized(
                                    [74., 22.],
                                    egui::Label::new(LABELS[category(*change)]),
                                );
                                ui.add(egui::Label::new(file.as_str()).truncate())
                                    .on_hover_text(file);
                            });
                        }
                    });
            });
            ui.small(
                "Local folder only. Source filenames stay private. Previews have no watermark.",
            );
            if self.update {
                ui.small(
                    "Previous image files stay in the folder. Use a new folder for a clean copy.",
                );
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let back = if publish { "Cancel" } else { "Close" };
                if ui.button(back).clicked() {
                    choice = Some(Choice::Cancel);
                }
                if publish {
                    let label = if self.proof {
                        "Publish local proof"
                    } else {
                        "Publish local gallery"
                    };
                    let style = ui.visuals().selection;
                    let button = egui::Button::new(
                        egui::RichText::new(label)
                            .strong()
                            .color(style.stroke.color),
                    )
                    .fill(style.bg_fill)
                    .min_size(egui::vec2(0., 28.));
                    if ui.add(button).clicked() {
                        choice = Some(Choice::Publish);
                    }
                }
            });
        });
        if modal.should_close() {
            Some(Choice::Cancel)
        } else {
            choice
        }
    }
}

#[test]
fn compact_review_keeps_actions_visible_and_only_renders_visible_changes() {
    let rows: Vec<_> = (0..800)
        .map(|i| {
            (
                format!("P{i:04}"),
                format!("private-{i}.nef"),
                if i < 788 {
                    Change::Reused
                } else {
                    Change::Changed
                },
            )
        })
        .collect();
    let long = "long folder ".repeat(40);
    let mut review = Review {
        dir: Path::new(&long),
        title: &long,
        proof: true,
        rows: &rows,
        index_changed: true,
        update: true,
        files: 24,
        bytes: 42_000_000,
    };
    for proof in [true, false] {
        review.proof = proof;
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 460.));
        let mut changed_only = true;
        let mut frame = |key: Option<egui::Key>| {
            let mut choice = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: key
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        })
                        .collect(),
                    ..Default::default()
                },
                |ctx| choice = review.dialog(ctx, &mut changed_only),
            );
            (output, choice)
        };
        frame(None);
        frame(None);
        let (output, choice) = frame(Some(egui::Key::Enter));
        assert_eq!(choice, None);
        let mut labels = Vec::new();
        for shape in &output.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                let text = t.galley.text();
                if text == "Cancel" || text.starts_with("Publish local") {
                    let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(screen.contains_rect(r) && shape.clip_rect.contains_rect(r));
                }
                labels.push(text);
            }
        }
        assert!(labels.contains(&"Cancel"));
        assert!(labels.contains(&if proof {
            "Publish local proof"
        } else {
            "Publish local gallery"
        }));
        assert!(labels.contains(&"P0788"));
        assert!(!labels.contains(&"P0000") && !labels.contains(&"P0799"));
        assert_eq!(frame(Some(egui::Key::Escape)).1, Some(Choice::Cancel));
    }
}
