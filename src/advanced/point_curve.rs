//! Horizontal positions are optional in saved recipes. Legacy ordinates stay
//! in Q8 offsets from their original evenly spaced nine-knot grid.
use super::*;
pub(super) const LINEAR: [u8; 9] = [0, 32, 64, 96, 128, 159, 191, 223, 255];
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Inputs(pub [[u8; 9]; 4]);
impl Default for Inputs {
    fn default() -> Self {
        Self([LINEAR; 4])
    }
}
impl Inputs {
    pub fn untouched(&self) -> bool {
        self.0 == [LINEAR; 4]
    }
    pub fn valid(&self) -> bool {
        self.0
            .iter()
            .all(|c| c.windows(2).all(|pair| pair[0] < pair[1]))
    }
}
#[cfg(test)]
pub(super) fn nearest(x: &[u8; 9], v: f32) -> usize {
    let t = (v.clamp(0., 1.) * 255.).round() as u8;
    (0..9).min_by_key(|&i| x[i].abs_diff(t)).unwrap()
}
// Preserve the legacy grid's exact coordinates when individual points
// remain at their original values, avoiding shifts in adjacent segments.
pub(super) fn input(xs: &[u8; 9], i: usize) -> f32 {
    if xs[i] == LINEAR[i] {
        i as f32 / 8.
    } else {
        xs[i] as f32 / 255.
    }
}
pub(super) fn output(ys: &[i16; 9], i: usize) -> f32 {
    (ys[i] as f32 + 32. * i as f32) / 256.
}
// Precompute a monotone Hermite segment for each pair of knots. Flat tails
// make moving black/white endpoints independent of resizing the graph.
const MAX: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Point {
    pub x: u16,
    pub y: u16,
    origin: u16,
}
pub(super) type Channels = [Vec<Point>; 4];
pub(super) fn valid_points(p: &[Point]) -> bool {
    p.is_empty()
        || ((2..=MAX).contains(&p.len())
            && p.iter()
                .all(|v| v.x <= 256 && v.y <= 256 && v.origin <= 256)
            && p.windows(2).all(|w| w[0].x < w[1].x))
}
fn q(v: f32) -> u16 {
    (v * 256.).round().clamp(0., 256.) as u16
}
fn f(v: u16) -> f32 {
    v as f32 / 256.
}
impl Advanced {
    fn custom(&self, i: usize) -> Option<&Vec<Point>> {
        self.free_curves
            .as_ref()
            .map(|b| &b[i])
            .filter(|p| !p.is_empty())
    }
    pub(super) fn curve_changed(&self, i: usize) -> bool {
        self.custom(i).is_some() || self.curves[i] != [0; 9] || self.curve_inputs.0[i] != LINEAR
    }
    pub(super) fn points(&self, i: usize) -> Vec<Point> {
        if let Some(p) = self.custom(i) {
            return p.clone();
        }
        (0..9)
            .filter(|&k| k == 0 || k == 8 || self.curve_changed(i))
            .map(|k| Point {
                x: q(input(&self.curve_inputs.0[i], k)),
                y: q(output(&self.curves[i], k)),
                origin: k as u16 * 32,
            })
            .collect()
    }
    pub(super) fn clear_points(&mut self, i: usize) {
        if let Some(b) = &mut self.free_curves {
            b[i].clear();
            if b.iter().all(Vec::is_empty) {
                self.free_curves = None;
            }
        }
    }
    pub(super) fn save_points(&mut self, i: usize, points: Vec<Point>) {
        if !valid_points(&points) || points.is_empty() {
            return;
        }
        let l = points[0];
        let h = points[points.len() - 1];
        self.curves[i] = [0; 9];
        self.curve_inputs.0[i] = LINEAR;
        if points.len() == 2 && (l.x, l.y, h.x, h.y) == (0, 0, 256, 256) {
            self.clear_points(i);
            return;
        }
        self.curves[i][0] = l.y as i16;
        self.curves[i][8] = h.y as i16 - 256;
        self.curve_inputs.0[i][0] = (f(l.x) * 255.).round().min(31.) as u8;
        self.curve_inputs.0[i][8] = (f(h.x) * 255.).round().max(224.) as u8;
        self.free_curves.get_or_insert_with(Default::default)[i] = points;
    }
    pub(super) fn spline(&self, i: usize) -> Spline {
        if let Some(p) = self.custom(i).filter(|p| valid_points(p)) {
            let mut xs = [0.; MAX];
            let mut ys = [0.; MAX];
            for (j, pt) in p.iter().enumerate() {
                xs[j] = f(pt.x);
                ys[j] = f(pt.y);
            }
            Spline::build(xs, ys, p.len() - 1, None)
        } else {
            Spline::new(&self.curve_inputs.0[i], &self.curves[i])
        }
    }
}
pub(super) fn insert(p: &mut Vec<Point>, x: f32, y: f32) -> usize {
    let x = q(x);
    let i = p.partition_point(|v| v.x < x);
    if i == 0 {
        return 0;
    }
    if i == p.len() {
        return i - 1;
    }
    if p[i].x == x || p.len() == MAX {
        return if x - p[i - 1].x < p[i].x - x {
            i - 1
        } else {
            i
        };
    }
    p.insert(
        i,
        Point {
            x,
            y: q(y),
            origin: x,
        },
    );
    i
}
pub(super) struct Spline {
    xs: [f32; MAX],
    ys: [f32; MAX],
    tangents: [f32; MAX],
    last: usize,
    legacy: Option<[i16; 9]>,
}
impl Spline {
    pub fn new(x: &[u8; 9], y: &[i16; 9]) -> Self {
        let mut xs = [0.; MAX];
        let mut ys = [0.; MAX];
        for i in 0..9 {
            xs[i] = input(x, i);
            ys[i] = output(y, i);
        }
        Self::build(xs, ys, 8, (*x == LINEAR).then_some(*y))
    }
    fn build(xs: [f32; MAX], ys: [f32; MAX], last: usize, legacy: Option<[i16; 9]>) -> Self {
        let width = |i: usize| xs[i + 1] - xs[i];
        let slope = |i: usize| (ys[i + 1] - ys[i]) / width(i);
        let tangents = std::array::from_fn(|i| match i {
            0 => slope(0),
            i if i == last => slope(last - 1),
            i if i > last => 0.,
            i => {
                let (l, r) = (slope(i - 1), slope(i));
                if l * r <= 0. {
                    0.
                } else {
                    let a = 2. * width(i) + width(i - 1);
                    let b = width(i) + 2. * width(i - 1);
                    (a + b) / (a / l + b / r)
                }
            }
        });
        Self {
            xs,
            ys,
            tangents,
            legacy,
            last,
        }
    }
    pub fn sample(&self, v: f32) -> f32 {
        if let Some(y) = &self.legacy {
            return curve(y, v);
        }
        if v <= self.xs[0] {
            return self.ys[0];
        }
        if v >= self.xs[self.last] {
            return self.ys[self.last];
        }
        let i = self.xs[..=self.last]
            .partition_point(|&x| x <= v)
            .saturating_sub(1)
            .min(self.last - 1);
        let w = self.xs[i + 1] - self.xs[i];
        let t = (v - self.xs[i]) / w;
        let (a, b) = (self.ys[i], self.ys[i + 1]);
        (a + (b - a) * smooth(t)
            + w * t * (1. - t) * (self.tangents[i] * (1. - t) - self.tangents[i + 1] * t))
            .clamp(0., 1.)
    }
}
fn bounds(points: &[Point], i: usize) -> std::ops::RangeInclusive<u16> {
    let lo = if i == 0 { 0 } else { points[i - 1].x + 1 };
    let hi = points.get(i + 1).map_or(256, |pt| pt.x - 1);
    lo..=hi
}
fn reset_point(points: &mut [Point], i: usize) {
    let lim = bounds(points, i);
    let x = points[i].origin.clamp(*lim.start(), *lim.end());
    points[i].x = x;
    points[i].y = x;
}
fn hover_target(rect: egui::Rect, p: egui::Pos2, points: &[Point], guides: &[egui::Pos2], spline: &Spline, radius: f32) -> Option<Point> {
    if !rect.contains(p) || rect.width() <= 0. || rect.height() <= 0. { return None; }
    let at = |pt: &Point| pos2(rect.left() + f(pt.x) * rect.width(), rect.bottom() - f(pt.y) * rect.height());
    if let Some(pt) = points.iter().min_by(|a, b| at(a).distance(p).total_cmp(&at(b).distance(p))).filter(|pt| at(pt).distance(p) <= radius) {
        return Some(*pt);
    }
    if points.len() >= MAX { return None; }
    let start = guides.iter().find(|pt| pt.distance(p) <= radius).copied().unwrap_or(p);
    let x = (start.x - rect.left()) / rect.width();
    let mut y = (rect.bottom() - start.y) / rect.height();
    let on_line = spline.sample(f(q(x)));
    if (on_line - y).abs() * rect.height() <= 5. { y = on_line; }
    let mut projected = points.to_vec();
    let i = insert(&mut projected, x, y);
    Some(projected[i])
}
pub(super) fn edit(
    ui: &mut Ui,
    a: &mut Advanced,
    s: &mut Controls,
    r: egui::Rect,
    response: egui::Response,
    accent: C,
) {
    let ch = s.channel;
    let mut points = a.points(ch);
    let pos = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    let at = |pt: &Point| pos(f(pt.x), f(pt.y));
    let mut changed = false;
    let radius = if ui.spacing().interact_size.y >= 30. {
        18.
    } else {
        10.
    };
    let mut guides = Vec::new();
    if s.curve_guides {
        let line = a.spline(ch);
        for i in 1..8 {
            let x = i as f32 / 8.;
            let p = pos(x, line.sample(x));
            if x > f(points[0].x)
                && x < f(points.last().unwrap().x)
                && points.iter().all(|v| at(v).distance(p) > radius)
            {
                guides.push(p);
            }
        }
    }
    if let Some(p) = response.interact_pointer_pos() {
        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
        let closest = points
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| at(a).distance(start).total_cmp(&at(b).distance(start)))
            .filter(|(_, pt)| at(pt).distance(start) <= radius)
            .map(|(i, _)| i);
        if closest.is_some_and(|i| {
            crate::camera::slider_reset(ui, &response, &format!("curve channel {ch} point {i}"))
        }) {
            if let Some(i) = closest {
                reset_point(&mut points, i);
                s.sampled = Some(i);
                changed = true;
            }
        } else if response.is_pointer_button_down_on()
            || response.clicked()
            || response.drag_stopped()
        {
            if s.knot.is_none() {
                s.knot = closest.or_else(|| {
                    let start = guides
                        .iter()
                        .find(|pt| pt.distance(start) <= radius)
                        .copied()
                        .unwrap_or(start);
                    if !r.contains(start) || points.len() >= MAX {
                        return None;
                    }
                    let x = (start.x - r.left()) / r.width();
                    let mut y = (r.bottom() - start.y) / r.height();
                    let on_line = a.spline(ch).sample(f(q(x)));
                    if (on_line - y).abs() * r.height() <= 5. {
                        y = on_line;
                    }
                    let old = points.len();
                    let i = insert(&mut points, x, y);
                    changed = old != points.len();
                    Some(i)
                });
            }
            if let Some(i) = s.knot.filter(|i| *i < points.len()) {
                s.sampled = Some(i);
                let edge = i == 0 || i + 1 == points.len();
                if !edge && !r.contains(p) && response.drag_stopped() {
                    points.remove(i);
                    s.sampled = None;
                    changed = true;
                } else if (response.dragged() || response.drag_stopped()) && (edge || r.contains(p))
                {
                    let lim = bounds(&points, i);
                    points[i].x = q((p.x - r.left()) / r.width()).clamp(*lim.start(), *lim.end());
                    points[i].y = q((r.bottom() - p.y) / r.height());
                    changed = true;
                }
            }
        }
    }
    if !response.is_pointer_button_down_on() {
        s.knot = None;
    }
    if changed {
        a.save_points(ch, points.clone());
    }
    let spline = a.spline(ch);
    let path = (0..=256)
        .map(|k| {
            let v = k as f32 / 256.;
            pos(v, spline.sample(v))
        })
        .collect();
    let painter = ui.painter();
    painter.add(egui::Shape::line(path, (1.6, accent)));
    for &p in &guides {
        painter.circle_stroke(p, 3.5, (1.3, accent));
    }
    let hover = response.hover_pos().filter(|p| r.contains(*p));
    let target = hover.and_then(|p| hover_target(r, p, &points, &guides, &spline, radius));
    let over = target.and_then(|pt| points.iter().position(|v| *v == pt));
    let removing = s.knot.is_some_and(|k| k > 0 && k + 1 < points.len())
        && response.dragged()
        && response
            .interact_pointer_pos()
            .is_some_and(|p| !r.contains(p));
    if let Some(pt) = target
        && over.is_none()
        && s.knot.is_none()
        && points.len() < MAX
    {
        let x = f(pt.x);
        let mark = at(&pt);
        if x > f(points[0].x) && x < f(points.last().unwrap().x) {
            painter.circle(mark, 4., crate::bg(), (1.4, accent));
        }
    }
    for (i, pt) in points.iter().enumerate() {
        painter.circle_filled(
            at(pt),
            if i == 0 || i + 1 == points.len() {
                4.5
            } else {
                3.5
            },
            accent,
        );
        if s.sampled == Some(i) || over == Some(i) {
            let color = if removing && s.knot == Some(i) {
                C::from_rgb(240, 85, 70)
            } else {
                crate::fg()
            };
            painter.circle_stroke(at(pt), 6., (1.5, color));
        }
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(if removing {
            egui::CursorIcon::NotAllowed
        } else {
            egui::CursorIcon::Grabbing
        });
    } else {
        response.on_hover_cursor(if over.is_some() {
            egui::CursorIcon::Grab
        } else {
            egui::CursorIcon::Crosshair
        });
    }
    ui.horizontal_wrapped(|ui| {
        let choices = [
            ("Linear", [0; 9]),
            ("Medium Contrast", [0, -5, -9, -6, 0, 6, 9, 5, 0]),
            ("Strong Contrast", [0, -10, -20, -14, 0, 14, 20, 10, 0]),
        ];
        let current = choices
            .iter()
            .find(|(_, values)| {
                a.custom(ch).is_none() && *values == a.curves[ch] && a.curve_inputs.0[ch] == LINEAR
            })
            .map_or("Custom", |(name, _)| *name);
        egui::ComboBox::from_id_salt("point-curve-preset")
            .selected_text(current)
            .width(119.)
            .show_ui(ui, |ui| {
                for (name, values) in choices {
                    if ui.selectable_label(current == name, name).clicked() {
                        a.clear_points(ch);
                        a.curves[ch] = values;
                        a.curve_inputs.0[ch] = LINEAR;
                        s.sampled = None;
                        ui.close_menu();
                    }
                }
            });
        ui.checkbox(&mut s.curve_guides, "Fixed points")
            .on_hover_text(
                "Show predefined handles. A handle becomes a control point when you use it.",
            );
    });
    if let Some(i) = s.sampled.filter(|&i| i < points.len()) {
        ui.horizontal_wrapped(|ui| {
            let lim = bounds(&points, i);
            let mut x = (f(points[i].x) * 255.).round() as u16;
            let mut y = (f(points[i].y) * 255.).round() as u16;
            ui.label("Input");
            let dx = ui
                .add(egui::DragValue::new(&mut x).range(0..=255))
                .changed();
            ui.label("Output");
            let dy = ui
                .add(egui::DragValue::new(&mut y).range(0..=255))
                .changed();
            if dx {
                points[i].x = q(x as f32 / 255.).clamp(*lim.start(), *lim.end());
            }
            if dy {
                points[i].y = q(y as f32 / 255.);
            }
            if dx || dy {
                a.save_points(ch, points);
            }
        });
    } else if let Some(pt) = target {
        let input = (f(pt.x) * 255.).round() as u8;
        let output = (f(pt.y) * 255.).round() as u8;
        ui.small(format!("Input {input}   Output {output}"));
    }
    // Linear resets the current channel. The panel reset clears all channels.
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curve_hover_reports_graph_coordinates_without_modifying_settings() {
        let rect = egui::Rect::from_min_size(pos2(10., 20.), vec2(200., 100.));
        let a = Advanced::default();
        let points = a.points(0);
        let spline = a.spline(0);
        let near_line = hover_target(rect, pos2(110., 72.), &points, &[], &spline, 10.).unwrap();
        assert_eq!((near_line.x, near_line.y), (128, 128));
        let guide = pos2(60., 95.);
        let snapped = hover_target(rect, pos2(63., 95.), &points, &[guide], &spline, 10.).unwrap();
        assert_eq!((snapped.x, snapped.y), (64, 64));
        assert_eq!(hover_target(rect, pos2(9., 45.), &points, &[], &spline, 10.), None);
        let mut existing = points.clone();
        let i = insert(&mut existing, 0.5, 0.5);
        let same_x = hover_target(rect, pos2(110., 25.), &existing, &[], &spline, 10.).unwrap();
        assert_eq!(same_x, existing[i]);
    }
    #[test]
    fn free_curve_saves_pastes_and_renders_each_channel() {
        for ch in 0..4 {
            let mut a = Advanced::default();
            let mut pts = a.points(ch);
            assert_eq!(pts.len(), 2);
            insert(&mut pts, 0.5, 0.5);
            insert(&mut pts, 0.25, 0.125);
            insert(&mut pts, 0.75, 0.875);
            a.save_points(ch, pts.clone());
            assert!(valid(&a));
            let json = serde_json::to_string(&a).unwrap();
            let stored: Advanced = serde_json::from_str(&json).unwrap();
            let mut b = Advanced::default();
            let mut flags = [false; 13];
            flags[4] = true;
            b.transfer(&Compact::from(stored).expand(), flags);
            assert_eq!(a, b);
            assert_eq!(b.points(ch), pts);
            let spline = b.spline(ch);
            for pt in pts {
                assert!((spline.sample(f(pt.x)) - f(pt.y)).abs() < 1e-5);
            }
            let mut image = Linear::from_fn(1, 1, |_, _| image::Rgb([16384; 3]));
            let mut r = Recipe::default();
            r.advanced = b;
            apply(&mut image, r, 1., [0, 0, 1, 1], [1, 1], [1, 1]);
            for (k, v) in image[(0, 0)].0.into_iter().enumerate() {
                assert!(v.abs_diff(if ch == 0 || k + 1 == ch { 8192 } else { 16384 }) < 5);
            }
            reset(&mut a, 0);
            assert!(neutral(&a));
        }
    }
    #[test]
    fn click_drag_reset_and_pull_off_the_graph() {
        use egui::{Event, PointerButton};
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        let mut s = Controls::default();
        let mut time = 0.;
        let mut frame = |events: Vec<Event>, elapsed: f64| {
            time += elapsed;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(512., 512.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = egui::Rect::from_min_size(pos2(40., 40.), vec2(256., 256.));
                        let response = ui.allocate_rect(r, egui::Sense::click_and_drag());
                        edit(ui, &mut a, &mut s, r, response, C::WHITE);
                    });
                },
            );
            a.points(0)
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Default::default(),
        };
        let initial = frame(vec![], 0.1);
        assert_eq!(frame(vec![Event::PointerMoved(pos2(100., 110.))], 0.1), initial);
        for x in [128., 64., 192.] {
            let p = pos2(40. + x, 296. - x);
            frame(vec![Event::PointerMoved(p), button(p, true)], 0.6);
            frame(vec![button(p, false)], 0.04);
        }
        let p = pos2(104., 232.);
        let moved = pos2(112., 256.);
        assert_eq!(
            frame(vec![Event::PointerMoved(p), button(p, true)], 0.6).len(),
            5
        );
        frame(vec![Event::PointerMoved(moved)], 0.05);
        let pts = frame(vec![button(moved, false)], 0.05);
        assert_eq!((pts[1].x, pts[1].y), (72, 40));
        for delay in [0.6, 0.08] {
            frame(vec![Event::PointerMoved(moved), button(moved, true)], delay);
            frame(vec![button(moved, false)], 0.04);
        }
        let pts = frame(vec![Event::PointerMoved(p), button(p, true)], 0.6);
        assert_eq!((pts[1].x, pts[1].y), (64, 64));
        let outside = pos2(104., 330.);
        frame(vec![Event::PointerMoved(outside)], 0.05);
        assert_eq!(frame(vec![button(outside, false)], 0.05).len(), 4);
    }
    #[test]
    fn curve_point_is_not_reset_after_another_widget_click() {
        use egui::{Event, PointerButton};
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        a.curves[0][4] = 50;
        let mut s = Controls::default();
        let p = pos2(168., 118.);
        let mut frame = |time, graph, pressed: Option<bool>| {
            let mut events = vec![Event::PointerMoved(p)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos: p,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(512., 512.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = egui::Rect::from_min_size(pos2(40., 40.), vec2(256., 256.));
                        let hit = ui.allocate_rect(r, egui::Sense::click_and_drag());
                        if graph {
                            edit(ui, &mut a, &mut s, r, hit, C::WHITE);
                        }
                    });
                },
            );
            a.points(0)[4].y
        };
        frame(0., false, None);
        frame(0.1, false, Some(true));
        frame(0.13, false, Some(false));
        frame(0.18, true, Some(true));
        assert_eq!(frame(0.21, true, Some(false)), 178);
    }
    #[test]
    fn adjacent_curve_points_do_not_share_double_click_reset() {
        use egui::{Event, PointerButton};
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        a.save_points(
            0,
            vec![
                Point {
                    x: 0,
                    y: 0,
                    origin: 0,
                },
                Point {
                    x: 128,
                    y: 178,
                    origin: 128,
                },
                Point {
                    x: 132,
                    y: 178,
                    origin: 132,
                },
                Point {
                    x: 256,
                    y: 256,
                    origin: 256,
                },
            ],
        );
        let mut s = Controls::default();
        let mut frame = |time, p, pressed: Option<bool>| {
            let mut events = vec![Event::PointerMoved(p)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos: p,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(512., 512.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = egui::Rect::from_min_size(pos2(40., 40.), vec2(256., 256.));
                        let hit = ui.allocate_rect(r, egui::Sense::click_and_drag());
                        edit(ui, &mut a, &mut s, r, hit, C::WHITE);
                    });
                },
            );
            a.points(0)[2].y
        };
        let first = pos2(168., 118.);
        let second = pos2(172., 118.);
        frame(0., first, None);
        frame(0.1, first, Some(true));
        frame(0.13, first, Some(false));
        frame(0.18, second, Some(true));
        assert_eq!(frame(0.21, second, Some(false)), 178);
        frame(1.0, second, Some(true));
        frame(1.03, second, Some(false));
        frame(1.08, second, Some(true));
        assert_eq!(frame(1.11, second, Some(false)), 132);
    }
    #[test]
    fn legacy_curves_and_flat_endpoints() {
        let mut y = [0; 9];
        y[4] = 13;
        let old = Spline::new(&LINEAR, &y);
        for k in 0..=1024 {
            let v = k as f32 / 1024.;
            assert_eq!(old.sample(v), curve(&y, v));
        }
        let mut x = LINEAR;
        x[0] = 15;
        x[4] = 152;
        x[8] = 241;
        y[8] = -30;
        let adjusted = Spline::new(&x, &y);
        assert_eq!(adjusted.sample(0.), adjusted.sample(15. / 255.));
        assert_eq!(adjusted.sample(1.), adjusted.sample(241. / 255.));
        assert_eq!(nearest(&x, 151. / 255.), 4);
        for i in 0..9 {
            assert!((adjusted.sample(input(&x, i)) - output(&y, i)).abs() < 0.00001);
        }
        let mut previous = 0.;
        for k in 0..=1024 {
            let v = adjusted.sample(k as f32 / 1024.);
            assert!(v >= previous - 1e-6);
            previous = v;
        }
    }
    #[test]
    fn horizontal_curve_survives_recipe_index_and_paste() {
        let mut a = Advanced::default();
        assert!(!serde_json::to_string(&a).unwrap().contains("curve_inputs"));
        a.curve_inputs.0[2][8] = 241;
        assert!(modified(&a, 0) && valid(&a));
        let json = serde_json::to_string(&a).unwrap();
        let recovered: Advanced = serde_json::from_str(&json).unwrap();
        assert_eq!(a, recovered);
        assert_eq!(a, Compact::from(recovered).expand());
        let mut target = Advanced::default();
        let mut flags = [false; 13];
        target.transfer(&a, flags);
        assert!(neutral(&target));
        flags[4] = true;
        target.transfer(&a, flags);
        assert_eq!(a, target);
        migration::curves(&mut target, &[None, None, Some([0; 9]), None]);
        assert!(neutral(&target));
        a.curve_inputs.0[2][8] = 223;
        assert!(!valid(&a));
        reset(&mut a, 0);
        assert!(neutral(&a));
    }
    #[test]
    fn horizontal_only_composite_and_channel_apply_to_pixels() {
        let mut r = Recipe::default();
        r.advanced.curve_inputs.0[0][0] = 12;
        r.advanced.curve_inputs.0[2][8] = 241;
        let mut pixels = Linear::from_fn(2, 1, |x, _| {
            image::Rgb([if x == 0 { 1024 } else { 62500 }; 3])
        });
        apply(&mut pixels, r, 1., [0, 0, 2, 1], [2, 1], [2, 1]);
        assert_eq!(pixels[(0, 0)].0, [0; 3]);
        assert_eq!(pixels[(1, 0)].0, [62500, 65535, 62500]);
    }
}
