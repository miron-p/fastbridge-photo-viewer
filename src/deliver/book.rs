//! Deliver book preview. Page indices follow the project's single-page PDF order.
use super::*;
use egui::{Color32, Rect, Ui, vec2};

/// The cover stands alone. Page 2 starts the first facing spread.
fn spread(index: usize, count: usize) -> std::ops::Range<usize> {
    if index == 0 {
        return 0..count.min(1);
    }
    let start = (index - 1) / 2 * 2 + 1;
    start.min(count)..(start + 2).min(count)
}

fn page_bounds(area: Rect, prefs: views::Settings, single: bool, right: bool) -> (Rect, Rect) {
    // Points in the PDF, including the sheet renderer's fixed 10-pixel
    // horizontal and bottom padding at 144 ppi.
    let mut size = if prefs.letter {
        vec2(612., 792.)
    } else {
        vec2(595., 842.)
    };
    if prefs.landscape {
        size = vec2(size.y, size.x);
    }
    let gap = 5.;
    let width = if single {
        area.width()
    } else {
        (area.width() - gap) / 2.
    };
    let scale = (width / size.x).min(area.height() / size.y);
    let dx = if single {
        0.
    } else {
        (size.x * scale + gap) * if right { 0.5 } else { -0.5 }
    };
    let page = Rect::from_center_size(area.center() + vec2(dx, 0.), size * scale);
    let mut cell = page.shrink(prefs.margin as f32 * scale);
    cell.min.x += 2.5 * scale;
    cell.max.x -= 2.5 * scale;
    cell.max.y -= 5. * scale;
    (page, cell)
}

impl Workspace {
    pub(super) fn book(&mut self, ui: &mut Ui) {
        let count = self.project.items.len();
        if count == 0 {
            return;
        }
        let mut current = self.page.unwrap_or(0).min(count - 1);
        let mut pages = spread(current, count);
        let step = |key| !ui.ctx().wants_keyboard_input() && ui.input(|s| s.key_pressed(key));
        let back = step(egui::Key::ArrowLeft);
        let forward = step(egui::Key::ArrowRight);
        ui.horizontal_wrapped(|ui| {
            if (ui
                .add_enabled(pages.start > 0, egui::Button::new("Previous"))
                .clicked()
                || back)
                && pages.start > 0
            {
                pages = spread(pages.start - 1, count);
                current = pages.start;
            }
            if (ui
                .add_enabled(pages.end < count, egui::Button::new("Next"))
                .clicked()
                || forward)
                && pages.end < count
            {
                pages = spread(pages.end, count);
                current = pages.start;
            }
            if pages.start == 0 {
                ui.label(format!("Cover · 1 of {count}"));
            } else if pages.len() == 1 {
                ui.label(format!("Page {count} of {count}"));
            } else {
                ui.label(format!(
                    "Pages {}–{} of {count}",
                    pages.start + 1,
                    pages.end
                ));
            }
            if pages.start != 0 && ui.small_button("Cover").clicked() {
                pages = spread(0, count);
                current = 0;
            }
        });
        let area = ui.available_rect_before_wrap().shrink(6.);
        if area.width() < 48. || area.height() < 48. {
            return;
        }
        let proxies = self.proxies.get_or_insert_with(Default::default);
        let selected = ui.visuals().selection.stroke.color;
        let cover = pages.start == 0;
        for (seat, i) in pages.enumerate() {
            let item = &self.project.items[i];
            let (paper, cell) = page_bounds(area, self.view.prefs, cover, seat == 1);
            let hit = ui
                .interact(
                    paper,
                    ui.id().with(("book-page", item.id)),
                    egui::Sense::click(),
                )
                .on_hover_text(format!(
                    "Page {} · Click to select · Double-click to inspect",
                    i + 1
                ));
            if hit.clicked() || hit.double_clicked() {
                current = i;
            }
            if hit.double_clicked() {
                self.view.prefs.pages = false;
            }
            let p = ui.painter();
            p.rect_filled(
                paper.translate(vec2(1., 2.)),
                0.,
                Color32::from_black_alpha(100),
            );
            p.rect_filled(paper, 0., Color32::WHITE);
            if current == i || hit.hovered() {
                p.rect_stroke(
                    paper.expand(1.),
                    0.,
                    (1.5, selected),
                    egui::StrokeKind::Outside,
                );
            }
            if self.view.prefs.panels.guides {
                p.rect_stroke(
                    cell,
                    0.,
                    (1., Color32::LIGHT_GRAY),
                    egui::StrokeKind::Outside,
                );
            }
            match proxies.get(ui.ctx(), item, 1024) {
                Some(Ok(texture)) => {
                    let dim = texture.size_vec2();
                    let fit = (cell.width() / dim.x).min(cell.height() / dim.y);
                    p.image(
                        texture.id(),
                        Rect::from_center_size(cell.center(), dim * fit),
                        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                state => {
                    ui.painter_at(cell).text(
                        cell.center(),
                        egui::Align2::CENTER_CENTER,
                        if state.is_none() {
                            "Loading…"
                        } else {
                            "Preview unavailable"
                        },
                        egui::FontId::proportional(12.),
                        Color32::DARK_GRAY,
                    );
                }
            }
        }
        if self.page != Some(current) {
            self.page = Some(current);
            self.reveal = self.page;
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_and_spreads_visit_each_pdf_page_once() {
        for n in 1..=16 {
            let mut list = Vec::new();
            while list.len() < n {
                let pages = spread(list.len(), n);
                assert_eq!(pages.start, list.len());
                if !list.is_empty() {
                    assert_eq!(pages.start % 2, 1);
                }
                for i in pages.clone() {
                    assert_eq!(spread(i, n), pages);
                }
                assert!(!pages.is_empty());
                list.extend(pages);
            }
            assert_eq!(list, (0..n).collect::<Vec<_>>());
        }
        assert_eq!(spread(0, 0), 0..0);
    }
    #[test]
    fn book_geometry_and_custom_view_hold_at_laptop_and_desktop_widths() {
        let mut w = Workspace::default();
        views::apply(&mut w, views::BOOK, "");
        assert!(w.view.prefs.pages);
        assert_eq!(w.view.shape(), (1, 1));
        for letter in [true, false] {
            for landscape in [true, false] {
                w.view.prefs.letter = letter;
                w.view.prefs.landscape = landscape;
                w.view.prefs.margin = 43;
                let data = views::capture(&w);
                views::apply(&mut w, views::BOOK, &data);
                let prefs = w.view.prefs;
                assert_eq!(
                    (prefs.margin, prefs.letter, prefs.landscape),
                    (43, letter, landscape)
                );
                for size in [vec2(340., 230.), vec2(1270., 720.)] {
                    let area = Rect::from_min_size(egui::Pos2::ZERO, size);
                    let (left, cell) = page_bounds(area, prefs, false, false);
                    let (right, _) = page_bounds(area, prefs, false, true);
                    let (cover, _) = page_bounds(area, prefs, true, false);
                    assert!(
                        area.expand(0.01)
                            .contains_rect(left.union(right).union(cover))
                    );
                    assert!(left.right() < right.left() && left.contains_rect(cell));
                    assert_eq!(left.width() > left.height(), landscape);
                    assert!((cover.center().x - area.center().x).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn book_pdf_preserves_order_paper_and_privacy() {
        let lab = super::super::tests::Lab::new();
        let mut w = Workspace::default();
        views::apply(&mut w, views::BOOK, "");
        let s = &mut w.view.prefs;
        s.rows = 5;
        s.cols = 3;
        s.numbers = true;
        s.letter = true;
        s.landscape = true;
        let prefs = w.view.output(&Default::default()).unwrap();
        let options = serde_json::to_value(&prefs).unwrap();
        assert_eq!(options["sheet"]["captions"], false);
        assert_eq!(options["sheet"]["rows"], 1);
        assert_eq!(options["sheet"]["cols"], 1);
        for i in 0..3 {
            let path = lab.0.join(format!("confidential-source-{i}.png"));
            let mut rgb = [0u8; 3];
            rgb[i] = 240;
            image::RgbImage::from_pixel(32, 32, image::Rgb(rgb))
                .save(&path)
                .unwrap();
            w.project.include(vec![path], false);
            w.project.items[i].caption = "private client caption".into();
        }
        w.move_frame(2, 0);
        let files = w
            .project
            .items
            .iter()
            .map(|p| p.path.clone())
            .collect::<Vec<_>>();
        let output = lab.0.join("book.pdf");
        let mut visited = vec![];
        web::render_pdf(
            &prefs,
            &output,
            &files,
            &w.project.workflow_versions(),
            &w.project.copy_checks(),
            &Default::default(),
            |i| {
                visited.push(i);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(visited, [0, 1, 2]);
        let bytes = std::fs::read(&output).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("/MediaBox [0 0 792 612]").count(), 3);
        assert!(text.contains("/Count 3 "));
        assert!(!text.contains("confidential-source") && !text.contains("private client caption"));
        let mut tail = bytes.as_slice();
        for channel in [2, 0, 1] {
            let start = tail.windows(3).position(|s| s == [255, 216, 255]).unwrap();
            tail = &tail[start..];
            let end = tail.windows(2).position(|s| s == [255, 217]).unwrap() + 2;
            let image = image::load_from_memory(&tail[..end]).unwrap().into_rgb8();
            let center = image.get_pixel(image.width() / 2, image.height() / 2).0;
            assert!(center[channel] > center[(channel + 1) % 3] + 60);
            tail = &tail[end..];
        }
        w.project.items[0].version = Some("missing".into());
        let target = lab.0.join("missing.pdf");
        assert!(
            web::render_pdf(
                &prefs,
                &target,
                &files,
                &w.project.workflow_versions(),
                &w.project.copy_checks(),
                &Default::default(),
                |_| Ok(())
            )
            .is_err()
        );
        assert!(!target.exists());
    }
}
