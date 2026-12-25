use super::*;

const CONTROLS: [(Key, &str); 3] = [
    (Key::E, "Exposure"),
    (Key::S, "Shadows"),
    (Key::T, "Temperature"),
];
#[derive(Default)]
pub(super) struct Quick {
    pub surround: usize,
    pub touch: Option<usize>,
    pub copy: bool,
    pub paste: bool,
    active: Option<(usize, f32)>,
}
fn field(r: &mut Recipe, i: usize) -> &mut f32 {
    match i {
        0 => &mut r.exposure,
        1 => &mut r.shadows,
        _ => &mut r.temperature,
    }
}
impl Quick {
    pub(super) fn menu(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new("View & adjust")
            .id_salt("nested-view-adjust")
            .show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("view-adjust-controls").max_height(190.).show(ui, |ui| {
            ui.strong("Surround  ·  D");
            for (i, label) in ["Normal", "Dim", "Black", "Neutral grey"]
                .iter()
                .enumerate()
            {
                if ui.selectable_value(&mut self.surround, i, *label).clicked() {
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.strong("Drag on photo");
            ui.small("Hold E, S or T and drag. Shift for fine adjustment. Tap to latch for touch.");
            ui.selectable_value(&mut self.touch, None, "Pan");
            for (i, (key, label)) in CONTROLS.iter().enumerate() {
                if ui
                    .selectable_value(&mut self.touch, Some(i), format!("{label}  ·  {key:?}"))
                    .clicked()
                {
                    ui.close_menu();
                }
            }
            });
        });
        if let Some(i) = self.touch {
            if ui.button(format!("{} ×", CONTROLS[i].1)).clicked() {
                self.touch = None;
            }
        }
    }
    pub(super) fn gesture(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        r: &mut Recipe,
        blocked: bool,
    ) -> bool {
        if !blocked {
            response.context_menu(|ui| {
                if ui.button("Copy editing settings").clicked() {
                    self.copy = true;
                    ui.close_menu();
                }
                if ui.button("Paste editing settings…").clicked() {
                    self.paste = true;
                    ui.close_menu();
                }
            });
        }
        let key = if blocked || ui.ctx().wants_keyboard_input() {
            None
        } else {
            ui.input(|s| {
                (!s.modifiers.command && !s.modifiers.alt)
                    .then(|| CONTROLS.iter().position(|(k, _)| s.key_down(*k)))
                    .flatten()
            })
            .or(self.touch)
        };
        if blocked || !response.dragged_by(egui::PointerButton::Primary) {
            self.active = None;
            return key.is_some();
        }
        if let Some(i) = key {
            let (i, _) = *self.active.get_or_insert_with(|| (i, *field(r, i)));
            let v = field(r, i);
            let scale = if i == 0 { 0.0125 } else { 0.45 };
            let limit = if i == 0 { 5. } else { 100. };
            let delta = response.drag_delta();
            *v = (*v
                + (delta.x - delta.y)
                    * scale
                    * if ui.input(|s| s.modifiers.shift) {
                        0.2
                    } else {
                        1.
                    })
            .clamp(-limit, limit);
            let p = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("Quick editing HUD"),
            ));
            let at = response.rect.center_top() + vec2(0., 36.);
            p.rect_filled(
                Rect::from_center_size(at, vec2(212., 32.)),
                6.,
                C::from_black_alpha(210),
            );
            p.text(
                at,
                egui::Align2::CENTER_CENTER,
                format!("{}  {:+.2}", CONTROLS[i].1, v),
                egui::FontId::proportional(16.),
                C::WHITE,
            );
        }
        self.active.is_some()
    }
    pub(super) fn escape(&mut self, r: &mut Recipe) -> bool {
        if let Some((i, v)) = self.active.take() {
            *field(r, i) = v;
            self.touch = None;
            return true;
        }
        if self.surround > 0 {
            self.surround = 0;
            return true;
        }
        self.touch.take().is_some()
    }
    pub(super) fn shade(&mut self, ctx: &egui::Context, photo: Rect) {
        if self.surround == 0 {
            return;
        }
        let bounds = ctx.screen_rect();
        let c = match self.surround {
            1 => C::from_black_alpha(170),
            2 => C::BLACK,
            _ => C::from_gray(119),
        };
        let mut restore = false;
        for (i, r) in [
            Rect::from_min_max(bounds.min, egui::pos2(bounds.right(), photo.top())),
            Rect::from_min_max(egui::pos2(bounds.left(), photo.bottom()), bounds.max),
            Rect::from_min_max(egui::pos2(bounds.left(), photo.top()), photo.left_bottom()),
            Rect::from_min_max(
                photo.right_top(),
                egui::pos2(bounds.right(), photo.bottom()),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !r.is_positive() {
                continue;
            }
            egui::Area::new(egui::Id::new(("surround", i)))
                .fixed_pos(r.min)
                .movable(false)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    let (rect, hit) = ui.allocate_exact_size(r.size(), Sense::click());
                    ui.painter().rect_filled(rect, 0., c);
                    restore |= hit.clicked();
                });
        }
        if restore {
            self.surround = 0;
        }
    }
}
