//! Native Develop smoke test. Time injected movement through screenshot delivery.
use super::*;
use std::time::Instant;

mod recovery;

const N: usize = 100;

pub(crate) fn prepare(s: &mut Controls, a: &mut Advanced) {
    s.full_brush_smoke(a);
    s.choose_overlay(0);
    s.pen_pressure = std::env::var_os("FASTBRIDGE_BRUSH_PRESSURE").is_some();
    let m = a.mask_mut(0);
    *m = Mask {
        kind: Kind::Brush,
        locked: true,
        radius: 5,
        exposure: if std::env::var_os("FASTBRIDGE_BRUSH_EXPOSURE").is_some() {
            25
        } else {
            0
        },
        ..Default::default()
    };
    for i in 0..8 {
        let start = vec2(0.1 + 0.1 * i as f32, 0.15);
        assert!(m.begin(pack(start), i % 3 == 2));
        for j in 1..8 {
            m.append_point(pack(start + vec2(0.006, 0.01) * j as f32), 0);
        }
    }
}

#[derive(Default)]
pub(crate) struct Trial {
    area: Option<egui::Rect>,
    scale: f32,
    waiting: bool,
    index: usize,
    start: Option<Instant>,
    reference: Vec<f32>,
    times: Vec<f64>,
    hits: usize,
    previous: Option<std::sync::Weak<egui::ColorImage>>,
    updates: usize,
    pressure: bool,
    recovery: Option<recovery::Check>,
}

impl Trial {
    pub(crate) fn verify_done(&self, file: &std::path::Path, photo: &crate::Photo) {
        self.recovery
            .as_ref()
            .expect("Unexpected editor close")
            .done(file, photo);
    }

    fn point(&self, i: usize) -> egui::Pos2 {
        let r = self.area.unwrap();
        r.min + r.size() * vec2(0.1 + 0.008 * i as f32, 0.62 + 0.1 * (i as f32 * 0.12).sin())
    }

    fn red(&self, img: &egui::ColorImage, i: usize) -> f32 {
        // Offset the patch from the white crosshair at the centre of the tip.
        // A compact preview can have a tip radius of only 5 pixels.
        // Sample all four inner quadrants there to avoid the outer ring.
        let small = self.pressure && self.area.unwrap().size().min_elem() < 220.;
        let offsets: &[f32] = if small {
            &[-3., -2., 2., 3.]
        } else {
            &[1.5, 2.5, 3.5, 4.5, 5.5]
        };
        let p = self.point(i) * self.scale;
        let mut sum = 0.;
        for &y in offsets {
            for &x in offsets {
                let v = img[(
                    (p.x + x * self.scale) as usize,
                    (p.y + y * self.scale) as usize,
                )];
                sum += v.r() as f32 - (v.g() as f32 + v.b() as f32) * 0.5;
            }
        }
        sum / (offsets.len() * offsets.len()) as f32
    }

    pub(crate) fn input(&mut self, input: &mut egui::RawInput) {
        // The native smoke window can be behind the user's active window.
        // Simulate focused input without taking Windows keyboard focus.
        input.focused = true;
        if let Some(check) = &mut self.recovery {
            check.input(input);
            return;
        }
        if !self.waiting {
            return;
        }
        let Some(img) = input.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image),
            _ => None,
        }) else {
            return;
        };
        self.waiting = false;
        if let Some(t) = self.start.take() {
            let ms = t.elapsed().as_secs_f64() * 1000.;
            if self.index > N {
                let covered = (1..=N)
                    .filter(|&i| self.red(img, i) > self.reference[i] + 12.)
                    .count();
                assert!(
                    covered >= 90 && self.hits >= 90,
                    "overlay live={} released={covered}",
                    self.hits
                );
                self.times.sort_by(f64::total_cmp);
                println!(
                    "BRUSH,{N},{:.3},{:.3},{ms:.3},{},{covered}",
                    self.times[49], self.times[94], self.hits
                );
                crate::bench::sample("brush", ms);
                self.index += 1;
                return;
            }
            self.times.push(ms);
            self.hits += usize::from(self.red(img, self.index) > self.reference[self.index] + 12.);
        } else {
            self.reference = (0..=N).map(|i| self.red(img, i)).collect();
        }
        self.index += 1;
        let pos = self.point(self.index.min(N));
        self.start = Some(Instant::now());
        if self.pressure {
            let phase = match self.index {
                1 => egui::TouchPhase::Start,
                i if i > N => egui::TouchPhase::End,
                _ => egui::TouchPhase::Move,
            };
            input.events.push(egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(1),
                pos,
                phase,
                force: Some(if self.index > N {
                    0.
                } else {
                    0.8 + 0.2 * (self.index as f32 * 0.15).sin()
                }),
            });
        }
        input.events.push(egui::Event::PointerMoved(pos));
        if self.index == 1 || self.index > N {
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: self.index == 1,
                modifiers: Default::default(),
            });
        }
    }

    pub(crate) fn draw(&mut self, editor: &crate::develop::Editor, ctx: &egui::Context) {
        if let Some(check) = &mut self.recovery {
            check.frame(editor);
            ctx.request_repaint();
            return;
        }
        let area = editor.state.sample_rect.expect("Missing Develop preview");
        assert_eq!(*self.area.get_or_insert(area), area, "Preview moved");
        self.scale = ctx.pixels_per_point();
        if self.index == 0 {
            self.pressure = editor.state.advanced_ui.pen_pressure;
        }
        let current = std::sync::Arc::downgrade(&editor.mirror_source().unwrap());
        if (1..=N).contains(&self.index)
            && self.previous.as_ref().is_some_and(|p| !p.ptr_eq(&current))
        {
            self.updates += 1;
        }
        self.previous = Some(current);
        if (1..=N).contains(&self.index) {
            assert!(
                editor.state.advanced_ui.painting,
                "lost stroke at {}",
                self.index
            );
        }
        if self.index > N + 1 {
            if !editor.settled_for_test() {
                ctx.request_repaint();
                return;
            }
            println!("BRUSH_UPDATES,{}", self.updates);
            assert_eq!(editor.recipe.advanced.mask_at(0).strokes(), 9);
            assert!(!editor.state.advanced_ui.painting);
            let widths = editor.recipe.advanced.mask_at(0).starts;
            if self.pressure {
                assert!(
                    widths.contains(&54) && widths.contains(&56),
                    "Missing pen widths"
                );
            } else {
                assert!(widths.iter().all(|v| *v <= 50));
            }
            if std::env::var_os("FASTBRIDGE_BRUSH_RECOVERY").is_some() {
                self.recovery = Some(recovery::Check::new(editor, area));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if !self.waiting {
            self.waiting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    }
}
