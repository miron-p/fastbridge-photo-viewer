use super::*;
use std::collections::VecDeque;
const STEPS: usize = 32;
const LIMIT: usize = 100_000;
pub(super) struct Change {
    row: usize,
    before: Option<Point>,
    after: Option<Point>,
}
#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Vec<Change>>,
    count: usize,
    pub pending: Option<Vec<Change>>,
}
impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}
impl Dialog {
    pub(super) fn drop_at(&mut self, index: usize, pos: Point) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let group = self.drop_checked && row.checked;
        self.propose(|i, r| (i == index || (group && r.checked)).then_some(Some(pos)));
    }
    pub(super) fn match_track(&mut self) {
        let track = std::mem::take(&mut self.track);
        let (offset, delta, gap) = (self.offset, self.delta, self.gap);
        self.propose(|_, r| {
            if !r.checked {
                return None;
            }
            let t = track::epoch(r.stamp.as_deref()?, offset)?;
            Some(Some(track.interpolate(t + i64::from(delta), gap)?))
        });
        self.track = track;
    }
    // Outer None leaves an unmatched photo untouched. Inner None clears a pin.
    pub(super) fn propose(&mut self, proposed: impl Fn(usize, &Row) -> Option<Option<Point>>) {
        let mut changes = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            let Some(after) = proposed(i, row) else {
                continue;
            };
            if after == row.point {
                continue;
            }
            if changes.len() >= LIMIT || after.is_some_and(|p| !valid(&p)) {
                self.status =
                    "Use valid coordinates and change up to 100,000 photos at a time.".into();
                return;
            }
            changes.push(Change {
                row: i,
                before: row.point,
                after,
            });
        }
        if changes.is_empty() {
            self.status = "No matching locations to change.".into();
            return;
        }
        self.status.clear();
        let direct = changes.len() == 1 && changes[0].before.is_none();
        self.drafts.pending = Some(changes);
        if direct {
            self.apply_draft();
        }
    }
    fn apply_draft(&mut self) {
        let Some(changes) = self.drafts.pending.take() else {
            return;
        };
        if changes
            .iter()
            .any(|c| self.rows.get(c.row).is_none_or(|r| r.point != c.before))
        {
            self.status = "Locations changed. Review the selection again.".into();
            return;
        }
        for c in &changes {
            self.rows[c.row].point = c.after;
        }
        let h = &mut self.drafts;
        while h.undo.len() >= STEPS || h.count + changes.len() > LIMIT {
            let Some(old) = h.undo.pop_front() else { break };
            h.count -= old.len();
        }
        self.status = format!(
            "{} draft locations changed. Other photos unchanged.",
            changes.len()
        );
        h.count += changes.len();
        h.undo.push_back(changes);
        self.strip_private = false;
    }
    pub(super) fn undo_draft(&mut self) {
        let Some(changes) = self.drafts.undo.pop_back() else {
            return;
        };
        self.drafts.count -= changes.len();
        self.status = format!("Undid {} draft location changes.", changes.len());
        for c in changes {
            self.rows[c.row].point = c.before;
        }
        self.strip_private = false;
    }
    pub(super) fn review_drafts(&mut self, ui: &mut egui::Ui, height: f32) {
        let Some(changes) = &self.drafts.pending else {
            return;
        };
        let new = changes.iter().filter(|c| c.before.is_none()).count();
        let cleared = changes.iter().filter(|c| c.after.is_none()).count();
        let replaced = changes.len() - new - cleared;
        ui.strong(format!("Review GPS drafts   •   {new} new   •   {replaced} replacements   •   {cleared} removals"));
        ui.small("Only changed photos are listed. Applying creates a draft. Save locally after checking the result.");
        let point = |p: Option<Point>| match p {
            Some(pos) if private(pos, &self.spots) => "Private".to_owned(),
            Some((lat, lon)) => format!("{lat:.7}, {lon:.7}"),
            None => "No location".to_owned(),
        };
        egui::ScrollArea::vertical()
            .id_salt("gps_draft_diff")
            .max_height((height - 190.).max(60.))
            .show_rows(ui, 23., changes.len(), |ui, range| {
                for c in &changes[range] {
                    let path = &self.rows[c.row].path;
                    let label = format!(
                        "{}   {}  →  {}",
                        crate::name(path),
                        point(c.before),
                        point(c.after)
                    );
                    ui.add(egui::Label::new(&label).truncate())
                        .on_hover_text(format!("{}\n{label}", path.display()));
                }
            });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Apply GPS drafts").clicked() {
                self.apply_draft();
            }
            if ui.button("Back without applying").clicked() {
                self.drafts.pending = None;
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn row(checked: bool, point: Option<Point>) -> Row {
        Row {
            identity: Default::default(),
            path: PathBuf::new(),
            old: point,
            initial: None,
            point,
            stamp: Some("1970-01-01T00:00:30Z".into()),
            checked,
        }
    }
    #[test]
    fn drag_preserves_single_default_and_reviews_group_before_replacing() {
        let mut d = Dialog {
            rows: vec![row(true, None), row(true, Some((1., 1.))), row(false, None)],
            ..Default::default()
        };
        d.drop_at(0, (2., 2.));
        assert_eq!(d.rows[0].point, Some((2., 2.)));
        assert_eq!(d.rows[1].point, Some((1., 1.)));
        d.drop_checked = true;
        d.drop_at(0, (3., 3.));
        assert_eq!(d.drafts.pending.as_ref().unwrap().len(), 2);
        assert_eq!(d.rows[0].point, Some((2., 2.)));
        d.apply_draft();
        assert_eq!(d.rows[1].point, Some((3., 3.)));
        assert_eq!(d.rows[2].point, None);
        d.undo_draft();
        assert_eq!(d.rows[1].point, Some((1., 1.)));
        d.undo_draft();
        assert_eq!(d.rows[0].point, None);
        d.drop_at(2, (4., 4.));
        assert_eq!(d.rows[2].point, Some((4., 4.)));
        assert_eq!(d.rows[0].point, None);
    }
    #[test]
    fn gpx_and_clear_are_separate_undo_steps() {
        let tr=track::Track::parse(r#"<gpx><trk><trkseg><trkpt lat="3" lon="4"><time>1970-01-01T00:00:00Z</time></trkpt><trkpt lat="5" lon="6"><time>1970-01-01T00:01:00Z</time></trkpt></trkseg></trk></gpx>"#).unwrap();
        let mut d = Dialog {
            rows: vec![row(true, Some((1., 1.))), row(false, None)],
            track: tr,
            gap: 90,
            ..Default::default()
        };
        d.match_track();
        assert_eq!(d.rows[0].point, Some((1., 1.)));
        d.apply_draft();
        assert_eq!(d.rows[0].point, Some((4., 5.)));
        d.assign(None);
        assert!(d.drafts.pending.is_some());
        d.apply_draft();
        assert_eq!(d.rows[0].point, None);
        d.undo_draft();
        assert_eq!(d.rows[0].point, Some((4., 5.)));
        d.undo_draft();
        assert_eq!(d.rows[0].point, Some((1., 1.)));
        assert_eq!(d.rows[1].point, None);
    }
    #[test]
    fn bounded_undo_and_stale_review() {
        let mut d = Dialog {
            rows: vec![row(true, None)],
            ..Default::default()
        };
        for i in 0..STEPS + 3 {
            d.assign(Some((i as f64, 1.)));
            d.apply_draft();
        }
        assert_eq!(d.drafts.undo.len(), STEPS);
        assert_eq!(d.drafts.count, STEPS);
        d.assign(None);
        d.rows[0].point = Some((10., 10.));
        d.apply_draft();
        assert_eq!(d.rows[0].point, Some((10., 10.)));
    }
}
