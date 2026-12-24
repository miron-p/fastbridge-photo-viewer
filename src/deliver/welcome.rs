use super::*;
use std::collections::BTreeSet;

pub(super) struct Selection<'a> {
    pub paths: &'a [PathBuf],
    pub selected: &'a BTreeSet<PathBuf>,
    pub active: usize,
    pub working_set: &'a [crate::working_set::Pick],
}
impl Selection<'_> {
    pub fn len(&self) -> usize {
        if self.selected.is_empty() {
            usize::from(self.active < self.paths.len())
        } else {
            self.selected.len()
        }
    }
    pub fn ordered(&self) -> Vec<PathBuf> {
        if self.selected.is_empty() {
            return self.paths.get(self.active).cloned().into_iter().collect();
        }
        let mut list = self
            .paths
            .iter()
            .filter(|p| self.selected.contains(*p))
            .cloned()
            .collect::<Vec<_>>();
        if list.len() < self.selected.len() {
            let visible: HashSet<_> = list.iter().cloned().collect();
            list.extend(
                self.selected
                    .iter()
                    .filter(|p| !visible.contains(*p))
                    .cloned(),
            );
        }
        list
    }
    // A small sample from the selection avoids walking an entire folder on every frame.
    fn sample(&self, n: usize) -> Vec<&PathBuf> {
        if self.selected.is_empty() {
            self.paths.get(self.active).into_iter().take(n).collect()
        } else {
            self.selected.iter().take(n).collect()
        }
    }
    fn preview(&self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let w = ui.available_width();
        let size = (w / 4.).clamp(54., 100.);
        let paths = self.sample(((w / size) as usize).clamp(1, 5));
        let (strip, _) = ui.allocate_exact_size(
            egui::vec2(size * paths.len() as f32, size * 0.78),
            egui::Sense::hover(),
        );
        let mut pending = None;
        for (i, path) in paths.into_iter().enumerate() {
            let rect = egui::Rect::from_min_size(
                strip.min + egui::vec2(i as f32 * size, 0.),
                egui::vec2(size, strip.height()),
            )
            .shrink(3.);
            ui.painter()
                .rect_filled(rect, 4., ui.visuals().faint_bg_color);
            ui.interact(rect, ui.id().with(("sample", i)), egui::Sense::hover())
                .on_hover_text(name(path));
            match tiles.get(path) {
                Some(Ok(tile)) => {
                    let dim = tile.size_vec2();
                    let fit = (rect.width() / dim.x).min(rect.height() / dim.y);
                    ui.painter().image(
                        tile.id(),
                        egui::Rect::from_center_size(rect.center(), dim * fit),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                }
                None if pending.is_none() => pending = Some(path.clone()),
                _ => {}
            }
        }
        if let Some(path) = pending {
            tiles.request(ui.ctx(), path, None);
        }
    }
}
impl Workspace {
    pub(super) fn welcome(
        &mut self,
        ui: &mut egui::Ui,
        selection: &Selection<'_>,
        tiles: &mut crate::library::Thumbs,
    ) -> Option<Action> {
        let count = selection.len();
        let base = self.view.base;
        let method = views::NAMES[base];
        let (verb, detail) = match base {
            0 => (
                "Open export options",
                "Review the format, image size and destination before saving.",
            ),
            1 => (
                "Arrange contact sheet",
                "Arrange the photos, choose a page layout and save a PDF.",
            ),
            2 => (
                "Prepare web gallery",
                "Arrange a local portfolio and choose a gallery folder.",
            ),
            3 => (
                "Prepare client proof",
                "Prepare a local gallery and import the client’s favourites later.",
            ),
            4 => (
                "Prepare print layout",
                "Set paper size and margins, then save a PDF for printing.",
            ),
            5 => (
                "Preview slideshow",
                "Preview the selection and press Space to begin playback.",
            ),
            views::BOOK => (
                "Arrange photo book",
                "The first photo is the cover. Review facing pages, then save a PDF with one photo per page.",
            ),
            _ => (
                "Prepare local publishing",
                "Check for changed edits before publishing JPEGs to a local folder.",
            ),
        };
        let mut action = None;
        let top = ((ui.available_height() - 305.) * 0.42).max(0.);
        egui::ScrollArea::vertical().id_salt("deliver-welcome").show(ui,|ui|{
            ui.vertical_centered(|ui|{
                ui.add_space(top);
                ui.heading(method);
                ui.add_space(10.);
                if count>0 {
                    selection.preview(ui,tiles);
                    ui.add_space(6.);
                    if count==1 {
                        if let Some(path)=selection.sample(1).first() {
                            ui.add(egui::Label::new(egui::RichText::new(name(path)).strong()).truncate());
                        }
                    } else {
                        ui.strong(format!("{count} photos selected in Browse"));
                    }
                    ui.label(detail);
                    ui.add_space(12.);
                    let button = egui::Button::new(egui::RichText::new(verb).strong().color(ui.visuals().selection.stroke.color))
                        .fill(ui.visuals().selection.bg_fill).min_size(egui::vec2(226.,40.));
                    if ui.add(button).clicked() {
                        self.include(selection.ordered(),false);
                        if base == 0 { action = Some(Action::Export); }
                        if base == 5 { self.page=Some(0); }
                    }
                    if base == 0 && ui.button("Arrange photos first").clicked() {
                        self.include(selection.ordered(),false);
                    }
                } else {
                    ui.label("Select photos in Browse or open an existing delivery project.");
                    if ui.button("Open delivery project…").clicked(){
                        if self.dirty {self.confirm=Some(Confirm::Open)} else {self.open()}
                    }
                }
                if !selection.working_set.is_empty() {
                    ui.add_space(10.);
                    if ui.button(format!("Use Working Set ({})", selection.working_set.len())).clicked() {
                        self.include_working_set(selection.working_set.to_vec(), false);
                        if base == 0 && !self.project.items.is_empty() {
                            action = Some(if self.project.items.iter().any(|item| item.version.is_some()) { Action::Workflow } else { Action::Export });
                        }
                        if base == 5 { self.page = Some(0); }
                    }
                }
                ui.add_space(14.);
                ui.weak("Your originals stay untouched. Selecting other photos won’t change this project.");
                if self.web_mode {ui.weak("Keep the private project file outside your gallery folder.");}
            });
        });
        action
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_is_bounded_and_delivery_uses_browse_order() {
        let paths = ["c.jpg", "a.jpg", "b.jpg"].map(PathBuf::from);
        let selected = ["a.jpg", "c.jpg", "outside.jpg"]
            .map(PathBuf::from)
            .into_iter()
            .collect();
        let selection = Selection {
            paths: &paths,
            selected: &selected,
            active: 1,
            working_set: &[],
        };
        assert_eq!(selection.sample(2).len(), 2);
        assert_eq!(
            selection.ordered(),
            ["c.jpg", "a.jpg", "outside.jpg"].map(PathBuf::from)
        );
        let empty = BTreeSet::new();
        let mut single = Selection {
            selected: &empty,
            ..selection
        };
        assert_eq!(single.ordered(), vec![paths[1].clone()]);
        single.active = 3;
        assert!(single.sample(5).is_empty());
        assert_eq!(single.len(), 0);
    }
}
