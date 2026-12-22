//! Opt-in release qualification. No saving or catalog edits.
use crate::{Browser, bench, egui};
use std::time::{Duration, Instant};
#[derive(Clone, Copy)]
enum Idle {
    First(Instant),
    Late(Instant),
}
const FOLLOW_VISITS: usize = 160;
struct Follow {
    start: Instant,
    selected: Instant,
    index: usize,
    visits: usize,
    frames: u8,
}
pub(crate) struct Endurance {
    start: Instant,
    next: Instant,
    elapsed_limit: Duration,
    editor_goal: usize,
    editor_every: usize,
    visits: usize,
    edits: usize,
    editing: bool,
    changed: bool,
    check_undo: bool,
    original: Option<Box<crate::develop::Recipe>>,
    last_report: Instant,
    finished: bool,
    modules: bool,
    idle: Option<Idle>,
    follow: Option<Follow>,
    last_source: Option<std::sync::Weak<crate::develop::Linear>>,
    pub(crate) trip: Option<crate::studio::ModuleTrip>,
}
fn number(key: &str) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_default()
}
fn bounce(step: usize, n: usize) -> usize {
    let edge = n.saturating_sub(1);
    let at = step % (2 * edge.max(1));
    edge - edge.abs_diff(at.min(2 * edge))
}
impl Endurance {
    pub fn from_env() -> Option<Self> {
        let seconds = number("GRAINSTRIDE_ENDURANCE_SECONDS");
        let editor_goal = number("GRAINSTRIDE_EDITOR_CYCLES");
        if seconds == 0 && editor_goal == 0 {
            return None;
        }
        assert!(
            std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some()
                && std::env::var_os("GRAINSTRIDE_CACHE_HOME").is_some()
        );
        let start = Instant::now();
        Some(Self {
            start,
            next: start,
            elapsed_limit: Duration::from_secs(seconds.min(86400) as u64),
            editor_goal: editor_goal.min(500),
            editor_every: number("GRAINSTRIDE_EDITOR_INTERVAL").max(1),
            visits: 0,
            edits: 0,
            editing: false,
            changed: false,
            check_undo: number("GRAINSTRIDE_EDITOR_UNDO") == 1,
            original: None,
            last_report: start,
            finished: false,
            idle: None,
            follow: None,
            last_source: None,
            modules: number("GRAINSTRIDE_EDITOR_MODULES") == 1,
            trip: None,
        })
    }
    pub fn editor_tick(&mut self, e: &mut crate::develop::Editor, ctx: &egui::Context) -> bool {
        if !self.editing {
            return false;
        }
        assert!(
            self.next.elapsed().as_secs() < 120,
            "Editor timeout {}",
            e.status
        );
        ctx.request_repaint_after(Duration::from_millis(25));
        if !e.settled_for_test() {
            return false;
        }
        if !self.changed {
            if self.check_undo {
                self.original = Some(Box::new(e.recipe.clone()));
                e.state.record(e.recipe.clone(), false);
            }
            e.recipe.exposure = 0.45;
            e.recipe.vibrance = 35.;
            e.recipe.blacks = 18.;
            self.changed = true;
            return false;
        }
        if let Some(original) = self.original.take() {
            assert!(e.recipe != *original, "Cycle did not change the recipe");
            e.state.step(&mut e.recipe, false);
            assert!(
                e.recipe == *original,
                "Undo did not restore the full recipe"
            );
            println!("ENDURANCE_UNDO,{}", self.edits + 1);
            // Wait for the restored preview before closing the editor.
            return false;
        }
        self.edits += 1;
        if self.modules {
            self.last_source = e.original.as_ref().map(std::sync::Arc::downgrade);
            self.trip = Some(Default::default());
        }
        bench::sample("cycle", self.next.elapsed().as_secs_f64() * 1000.);
        self.editing = false;
        self.next = Instant::now() + Duration::from_millis(200);
        true
    }
}
impl Browser {
    // Use the ordinary Browse selection path and the same two ready frames
    // as the folder benchmark. Exclude the pacing delay from preview latency.
    fn follow_step(&mut self, r: &mut Endurance, ctx: &egui::Context) -> bool {
        let now = Instant::now();
        let follow = r.follow.get_or_insert_with(|| Follow {
            start: now,
            selected: now,
            index: self.selected,
            visits: 0,
            frames: 2,
        });
        if follow.frames < 2 {
            assert_eq!(follow.index, self.selected, "Unexpected selection change");
            follow.frames += 1;
            if follow.frames == 1 {
                ctx.request_repaint();
                return true;
            }
            println!(
                "FOLLOW,{},{},{:.3},{},{}",
                follow.visits,
                self.selected,
                now.duration_since(follow.start).as_secs_f64() * 1000.,
                self.pressure as u8,
                self.throttle as u8
            );
            bench::sample(
                "follow",
                now.duration_since(follow.selected).as_secs_f64() * 1000.,
            );
            if follow.visits == FOLLOW_VISITS {
                return false;
            }
            r.next = follow.selected + Duration::from_millis(100);
            if r.next > now {
                ctx.request_repaint_after(r.next - now);
                return true;
            }
        }
        let next = (self.selected + 1) % self.paths.len();
        assert_ne!(next, self.selected);
        follow.index = next;
        follow.visits += 1;
        follow.frames = 0;
        follow.selected = Instant::now();
        self.select(next);
        ctx.request_repaint();
        true
    }
    pub(super) fn endurance_step(&mut self, r: &mut Endurance, ctx: &egui::Context) {
        if r.finished || r.trip.is_some() {
            return;
        }
        let now = Instant::now();
        if now < r.next {
            ctx.request_repaint_after(r.next - now);
            return;
        }
        assert!(self.photo.is_some(), "No preview {}", self.info);
        let done = if r.elapsed_limit.is_zero() {
            r.edits >= r.editor_goal
        } else {
            r.start.elapsed() >= r.elapsed_limit
        };
        if done
            && r.modules
            && r.idle.is_none()
            && (r.follow.is_some() || number("GRAINSTRIDE_FOLLOW_BROWSE") == 1)
            && self.follow_step(r, ctx)
        {
            return;
        }
        // Preserve the original seven-second measurement. A second reading
        // distinguishes delayed driver retirement from a persistent allocation.
        if let Some(Idle::Late(start)) = r.idle {
            bench::sample("idle_late", start.elapsed().as_secs_f64() * 1000.);
            r.finished = true;
            println!("ENDURANCE_DONE,{},{}", r.visits, r.edits);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if r.last_report.elapsed().as_secs() >= 15
            || done
            || r.visits == 0
            || r.editor_goal > 0 && r.elapsed_limit.is_zero()
        {
            println!(
                "ENDURANCE,{:.2},{},{}",
                r.start.elapsed().as_secs_f64(),
                r.visits,
                r.edits
            );
            if let Some(Idle::First(start)) = r.idle {
                bench::sample("idle", start.elapsed().as_secs_f64() * 1000.);
            } else {
                bench::sample("settled", 0.);
            }
            if let Some(report) = self
                .engine
                .as_ref()
                .and_then(|g| g.rs.device.generate_allocator_report())
            {
                let sensors = report
                    .allocations
                    .iter()
                    .filter(|a| a.name.contains("Linear RGB16"))
                    .count();
                println!(
                    "{},{},{},{sensors}",
                    if r.idle.is_some() {
                        "IDLE_GPU"
                    } else {
                        "ENDURANCE_GPU"
                    },
                    report.total_allocated_bytes,
                    report.total_reserved_bytes
                );
            }
            r.last_report = now;
        }
        if done && r.modules && r.idle.is_none() {
            let start = Instant::now();
            r.idle = Some(Idle::First(start));
            let delay = Duration::from_secs(7);
            r.next = start + delay;
            ctx.request_repaint_after(delay);
            return;
        }
        if let Some(Idle::First(start)) = r.idle {
            let source = r.last_source.as_ref().expect("No decoded source observed");
            assert!(source.upgrade().is_none(), "Decoded source still retained");
            println!("ENDURANCE_SOURCE_RELEASED");
            r.idle = Some(Idle::Late(start));
            r.next = start + Duration::from_secs(15);
            ctx.request_repaint_after(r.next.saturating_duration_since(Instant::now()));
            return;
        }
        if done {
            r.finished = true;
            println!("ENDURANCE_DONE,{},{}", r.visits, r.edits);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if r.edits < r.editor_goal && r.visits > r.edits * r.editor_every {
            self.raw_editor(ctx);
            assert!(self.editor.is_some(), "{}", self.desk.message);
            r.editing = true;
            r.changed = false;
            r.next = now;
        } else {
            self.select(bounce(r.visits, self.paths.len()));
            r.visits += 1;
            // Rate limit long sessions so no busy loop is needed.
            r.next = now + Duration::from_millis(if r.editor_every > 1 { 500 } else { 55 });
        }
        ctx.request_repaint();
    }
}
#[test]
fn traversal_reverses_without_repeating_the_endpoints() {
    assert_eq!(
        (0..10).map(|i| bounce(i, 4)).collect::<Vec<_>>(),
        [0, 1, 2, 3, 2, 1, 0, 1, 2, 3]
    );
    assert_eq!(bounce(1, 1), 0);
}
