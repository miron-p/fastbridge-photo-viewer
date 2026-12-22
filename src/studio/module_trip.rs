//! Opt-in endurance test. Route through the same tab handling as interactive changes.
use super::Page;
use crate::{bench, egui};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct ModuleTrip {
    stage: Option<(Page, Instant)>,
    frames: u32,
}

impl ModuleTrip {
    pub(super) fn advance(
        &mut self,
        ctx: &egui::Context,
        current: Page,
        ready: bool,
        target: &mut Page,
    ) -> bool {
        ctx.request_repaint();
        if let Some((expected, start)) = self.stage {
            assert_eq!(current, expected);
            let elapsed = start.elapsed();
            assert!(elapsed < Duration::from_secs(60), "Stalled in {current:?}");
            self.frames += 1;
            // Allow at least one full workspace frame before measuring.
            if !ready || self.frames < 2 {
                return false;
            }
            let (label, next) = match current {
                Page::Deliver => ("deliver", Page::Workflow),
                Page::Workflow => ("workflow", Page::Browse),
                Page::Browse => ("returned", Page::Browse),
                Page::Develop => unreachable!(),
            };
            bench::sample(label, elapsed.as_secs_f64() * 1000.);
            if current == Page::Browse {
                return true;
            }
            *target = next;
        } else {
            assert_eq!(current, Page::Browse);
            *target = Page::Deliver;
        }
        self.frames = 0;
        self.stage = Some((*target, Instant::now()));
        false
    }
}
