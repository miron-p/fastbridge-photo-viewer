//! Use rendered controls and the real Deliver panel bar, without writing a profile.
use super::*;
use egui::{Event, FullOutput, Pos2};

struct Laptop {
    ctx: Context,
    workspace: crate::deliver::Workspace,
    screen: Rect,
    scale: f32,
}

impl Laptop {
    fn new(scale: f32, base: usize) -> Self {
        let ctx = Context::default();
        let mut workspace = crate::deliver::Workspace::default();
        crate::deliver::views::apply(&mut workspace, base, "");
        ctx.data_mut(|d| d.get_temp_mut_or_default::<State>(id()).loaded = true);
        Self {
            ctx,
            workspace,
            screen: Rect::from_min_size(Pos2::ZERO, vec2(1366., 768.) / scale),
            scale,
        }
    }

    fn state(&self) -> State {
        self.ctx.data(|d| d.get_temp::<State>(id()).unwrap())
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(self.screen),
            events,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.scale);
        self.ctx.run(input, |ctx| {
            begin(ctx);
            active(ctx, "Deliver");
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(64.);
                self.workspace.panel_bar(ui, self.screen.width());
            });
            let mut s = ctx.data_mut(|d| d.remove_temp::<State>(id()).unwrap());
            draw(ctx, &mut s);
            ctx.data_mut(|d| d.insert_temp(id(), s));
        })
    }

    fn click(&mut self, label: &str) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
        let out = self.frame(vec![]);
        assert_eq!(out.pixels_per_point, self.scale);
        let c = self.state().card.unwrap();
        let (target, title, _) = c.tour.steps()[c.step];
        let find = |name: &str| {
            out.shapes
                .iter()
                .find_map(|s| {
                    let egui::Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    if t.galley.text() != name {
                        return None;
                    }
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        self.screen.contains_rect(rect) && s.clip_rect.contains_rect(rect),
                        "Clipped {name} at {rect:?}"
                    );
                    Some(rect.center())
                })
                .unwrap_or_else(|| panic!("Missing {name} on step {title}"))
        };
        find(title);
        find("Turn off first-use tips");
        let pos = find(label);
        let highlight = self.state().step_target(c.tour, target).unwrap();
        let panel = self
            .ctx
            .memory(|m| m.area_rect(Id::new("fastbridge-tour-card")))
            .unwrap();
        assert!(!panel.intersects(highlight), "Hidden target {target}");
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            }]);
        }
    }
}

#[test]
fn web_and_proof_tour_buttons_work_at_laptop_scaling() {
    for scale in [1.25, 1.5] {
        for (base, tour) in [(2, Tour::Web), (3, Tour::Proof)] {
            let mut laptop = Laptop::new(scale, base);
            laptop.click("Show me");
            assert!(!laptop.state().card.unwrap().invitation);
            laptop.click("Next");
            assert_eq!(laptop.state().card.unwrap().step, 1);
            laptop.click("Back");
            for step in 0..tour.steps().len() {
                let card = laptop.state().card.unwrap();
                assert!(card.tour == tour && card.step == step);
                laptop.click(if step + 1 == tour.steps().len() {
                    "Done"
                } else {
                    "Next"
                });
            }
            laptop.frame(vec![]);
            assert!(laptop.state().card.is_none());
            assert_eq!(laptop.state().prefs.seen, vec![tour.key()]);
            crate::deliver::views::apply(&mut laptop.workspace, 5 - base, "");
            laptop.click("Dismiss");
            laptop.frame(vec![]);
            assert!(laptop.state().card.is_none());
            assert_eq!(laptop.state().prefs.seen.len(), 2);
            assert!(laptop.state().prefs.tips);
        }
    }
}
