//! On-demand capture-time grouping. Keep the candidate list out of the browsing loop.
use crate::{Browser, desk, egui, metadata, places};
use std::{collections::HashSet, path::PathBuf, sync::mpsc};

#[derive(Default)]
pub struct Dialog {
    job: Option<mpsc::Receiver<Vec<Shot>>>,
    rows: Vec<Shot>,
    groups: Vec<(bool, std::ops::Range<usize>)>,
    gap: u32,
    total: usize,
    cancel: crate::speed::Cancel,
}
type Shot = (PathBuf, String, i64, PathBuf);

fn millis(stamp: &str) -> Option<i64> {
    let seconds = places::epoch(stamp, 0)?;
    let fraction = stamp[19..].strip_prefix('.').unwrap_or("");
    let ms = fraction
        .bytes()
        .take(3)
        .take_while(u8::is_ascii_digit)
        .zip([100, 10, 1])
        .map(|(b, m)| i64::from(b - b'0') * m)
        .sum::<i64>();
    Some(seconds * 1000 + ms)
}
impl Drop for Dialog {
    fn drop(&mut self) {
        crate::speed::stop(&self.cancel);
    }
}
impl Dialog {
    fn regroup(&mut self) {
        self.groups.clear();
        let mut start = 0;
        for i in 1..=self.rows.len() {
            let prev = &self.rows[i - 1];
            if i == self.rows.len() || {
                let next = &self.rows[i];
                next.0 != prev.0 || next.1 != prev.1 || next.2 - prev.2 > i64::from(self.gap)
            } {
                if i - start >= 2 {
                    self.groups.push((true, start..i));
                }
                start = i;
            }
        }
    }
}
impl Browser {
    pub fn begin_sequences(&mut self) {
        if self.nav.scan.is_some() {
            self.desk.message = "Wait for the folder scan to finish.".into();
            return;
        }
        let manual: HashSet<_> = self.desk.manual.iter().flatten().collect();
        let mut paths = if self.desk.multi.len() > 1 {
            self.selection()
        } else {
            self.paths.clone()
        };
        paths.retain(|p| {
            !manual.contains(p) && self.desk.groups.get(p).is_none_or(|g| g.first() == Some(p))
        });
        if paths.len() < 2 {
            self.desk.message = "Choose at least two photos outside existing manual stacks.".into();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.desk.sequences = Dialog::default();
        let dialog = &mut self.desk.sequences;
        dialog.job = Some(rx);
        dialog.gap = 1000;
        dialog.total = paths.len();
        let cancel = dialog.cancel.clone();
        let ctx = self.nav.ctx.clone();
        let pairs = self.store.pairs.clone();
        std::thread::spawn(move || {
            let mut rows = Vec::new();
            crate::speed::background_io();
            for p in paths {
                if crate::speed::cancelled(&cancel) {
                    return;
                }
                if let Some((stamp, camera)) = metadata::time::capture(&p)
                    .or_else(|| pairs.get(&p).and_then(|j| metadata::time::capture(j)))
                    && let Some(ms) = millis(&stamp)
                    && let Some(dir) = p.parent()
                {
                    rows.push((dir.to_owned(), camera, ms, p));
                }
            }
            rows.sort_unstable();
            let _ = tx.send(rows);
            ctx.request_repaint();
        });
    }
    pub fn sequence_dialog(&mut self, ctx: &egui::Context) {
        let d = &mut self.desk.sequences;
        if d.total == 0 {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Auto-stack by capture time").open(&mut open).default_width(454.).show(ctx,|ui|{
        if let Some(job)=&d.job{
            match job.try_recv(){
                Ok(rows)=>{d.rows=rows;d.job=None;d.regroup();}
                Err(mpsc::TryRecvError::Empty)=>{ui.spinner();ui.label(format!("Reading capture times for {} photos…",d.total));return;}
                Err(_)=>{ui.label("Could not read capture times.");return;}
            }
        }
        ui.label("Groups consecutive photos by folder and camera. Check that panorama segments belong together before applying.");
        let old=d.gap;
        ui.horizontal(|ui|{
            ui.selectable_value(&mut d.gap,1000,"Burst · 1 s");
            ui.selectable_value(&mut d.gap,10000,"Panorama · 10 s");
        });
        ui.add(egui::Slider::new(&mut d.gap,100..=60000).logarithmic(true).suffix(" ms").text("Maximum gap"));
        if old!=d.gap{d.regroup();}
        ui.label(format!("{} photos   ·   {} without capture time   ·   {} possible stacks",d.total,d.total-d.rows.len(),d.groups.len()));
        egui::ScrollArea::vertical().max_height(280.).show_rows(ui,24.,d.groups.len(),|ui,range|{
            for i in range{
                let (checked,r)=&mut d.groups[i];
                let shots=&d.rows[r.clone()];
                ui.checkbox(checked,format!("{}   –   {}    ({} photos)",crate::name(&shots[0].3),crate::name(&shots[shots.len()-1].3),shots.len()))
                .on_hover_ui(|ui|{for row in shots.iter().take(12){ui.label(row.3.display().to_string());}});
            }
        });
        ui.horizontal(|ui|{
            let n=d.groups.iter().filter(|g|g.0).count();
            apply=ui.add_enabled(n>0,egui::Button::new(format!("Create stacks ({n})"))).clicked();
            cancel=ui.button("Cancel").clicked();
        });
    });
        if apply {
            let mut next = self.desk.manual.clone();
            let used: HashSet<_> = self.desk.manual.iter().flatten().collect();
            for (_, r) in d.groups.iter().filter(|g| g.0) {
                let rows = &d.rows[r.clone()];
                if rows.iter().any(|row| used.contains(&row.3)) {
                    self.desk.message = "Stacks changed. Run auto-stack again.".into();
                    *d = Default::default();
                    return;
                }
                next.push(rows.iter().map(|row| row.3.clone()).collect());
            }
            match desk::db().and_then(|c| desk::put(&c, "stacks", &next)) {
                Ok(()) => {
                    self.desk.manual = next;
                    self.desk.expanded.clear();
                    self.org.dirty = true;
                }
                Err(e) => self.desk.message = e,
            }
        }
        if apply || cancel || !open {
            *d = Default::default();
        }
    }
}
#[test]
fn sequences_respect_camera_folder_and_fractional_gap() {
    assert_eq!(
        millis("2026:01:02 00:00:00.01+01:00").unwrap()
            - millis("2026:01:01 22:59:59.999Z").unwrap(),
        11
    );
    let mut d = Dialog::default();
    d.gap = 1000;
    for (folder, cam, ms) in [
        ("a", "A", 0),
        ("a", "A", 1000),
        ("a", "A", 2001),
        ("a", "B", 2001),
        ("b", "B", 2001),
        ("b", "B", 5010),
    ] {
        d.rows
            .push((folder.into(), cam.into(), ms, "test.jpg".into()));
    }
    d.regroup();
    assert_eq!(d.groups, [(true, 0..2)]);
    d.gap = 10000;
    d.regroup();
    assert_eq!(d.groups, [(true, 0..3), (true, 4..6)]);
}
