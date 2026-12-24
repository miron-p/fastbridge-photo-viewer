//! Charge shared mask allocations only once in a contiguous run of revisions.
//! The serialized history budget is independent of the live undo budget.
use super::{CURRENT_RECIPE, Recipe, Record, Result, advanced, err};

const LIVE_BYTES: usize = 8 << 20;
const SAVED_BYTES: usize = 4 << 20;
pub(super) const PORTABLE_LIMIT: usize = 4 << 20;
const SAVED_COUNT: usize = 32;

// Reject an oversized history during deserialization. A small input such as
// an array of empty objects expands to full Recipe values through defaults.
pub(super) fn restore<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Recipe>, D::Error> {
    struct History;
    impl<'de> serde::de::Visitor<'de> for History {
        type Value = Vec<Recipe>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a bounded list of saved edits")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Vec<Recipe>, A::Error> {
            let mut rows = Vec::new();
            while let Some(r) = seq.next_element::<Recipe>()? {
                if rows.len() == SAVED_COUNT {
                    return Err(serde::de::Error::custom("Too many saved revisions"));
                }
                rows.push(r);
            }
            Ok(rows)
        }
    }
    d.deserialize_seq(History)
}

pub(super) fn check_saved_size(rows: &[Recipe], record_bytes: usize) -> Result<()> {
    // The entire record fitting proves the history fits without re-encoding.
    if record_bytes > SAVED_BYTES {
        let mut bytes = ByteCount::default();
        serde_json::to_writer(&mut bytes, rows).map_err(err)?;
        if bytes.0 > SAVED_BYTES {
            return Err("Saved edit history too large. Original settings retained.".into());
        }
    }
    Ok(())
}

fn grouped(r: &Recipe) -> bool {
    advanced::uses_groups(&r.advanced)
}

// The browser reads only the current revision. Do not inflate undo data here.
pub(super) fn matches_current(version: u32, marker: Option<u64>, recipe: &Recipe) -> bool {
    match (version, marker) {
        (9, Some(bits)) if bits != 0 && bits >> (SAVED_COUNT + 1) == 0 => {
            grouped(recipe) == (bits & 1 != 0)
        }
        (CURRENT_RECIPE, Some(bits)) if bits & (1 << 63) != 0 && (bits & !(1 << 63)) >> (SAVED_COUNT + 1) == 0 => {
            grouped(recipe) == (bits & 1 != 0)
        }
        (1..=8, None) => !grouped(recipe),
        _ => false,
    }
}
pub(super) fn matches_finish(version: u32, marker: Option<u64>, recipe: &Recipe) -> bool {
    match (version, marker) {
        (CURRENT_RECIPE, Some(bits)) if bits != 0 && bits >> (SAVED_COUNT + 1) == 0 => recipe.finish_process == (bits & 1 != 0),
        (1..=9, None) => !recipe.finish_process,
        _ => false,
    }
}

impl Record {
    pub(super) fn finishes(&self) -> Option<u64> {
        let bits = std::iter::once(&self.recipe).chain(&self.history).enumerate()
            .fold(0u64, |acc, (i, r)| acc | ((r.finish_process as u64) << i));
        (bits != 0).then_some(bits)
    }
    pub(super) fn groups(&self) -> Option<u64> {
        let bits = std::iter::once(&self.recipe)
            .chain(&self.history)
            .enumerate()
            .fold(0u64, |acc, (i, r)| acc | ((grouped(r) as u64) << i));
        if self.version == CURRENT_RECIPE { Some(bits | (1 << 63)) } else { (bits != 0).then_some(bits) }
    }

    pub(super) fn check_groups(&self) -> Result<()> {
        if self.history.len() > SAVED_COUNT
            || !matches_current(self.version, self.group_revisions, &self.recipe)
            || self.groups() != self.group_revisions
            || !matches_finish(self.version, self.finish_revisions, &self.recipe)
            || self.finishes() != self.finish_revisions
        {
            return Err("Missing or incompatible mask groups. Original settings retained.".into());
        }
        Ok(())
    }
}

pub(crate) fn stack_bytes(stack: &Vec<Recipe>) -> usize {
    let mut previous = None;
    let mut bytes = stack.capacity() * size_of::<Recipe>();
    for r in stack.iter().rev() {
        bytes = bytes.saturating_add(advanced::history_bytes(&r.advanced, previous));
        previous = Some(&r.advanced);
    }
    bytes
}

fn trim_stack(stack: &mut Vec<Recipe>, mut budget: usize) -> usize {
    let mut previous = None;
    let mut keep = 0;
    for r in stack.iter().rev() {
        let cost =
            size_of::<Recipe>().saturating_add(advanced::history_bytes(&r.advanced, previous));
        let Some(left) = budget.checked_sub(cost) else {
            break;
        };
        budget = left;
        keep += 1;
        previous = Some(&r.advanced);
    }
    stack.drain(..stack.len() - keep);
    let spare = (stack.capacity() - keep) * size_of::<Recipe>();
    if spare > budget {
        stack.shrink_to_fit();
        budget
    } else {
        budget - spare
    }
}

pub(crate) fn trim_live_history(undo: &mut Vec<Recipe>, redo: &mut Vec<Recipe>, prefer_redo: bool) {
    let (a, b) = if prefer_redo {
        (redo, undo)
    } else {
        (undo, redo)
    };
    let remaining = trim_stack(a, LIVE_BYTES);
    trim_stack(b, remaining);
}

// Counting bytes avoids allocating a second copy of a large mask document.
#[derive(Default)]
struct ByteCount(usize);
impl std::io::Write for ByteCount {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0 += data.len();
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn trim_saved(stack: &mut Vec<Recipe>) -> Result<()> {
    // Serialization repeats shared data. Keep only the newest complete
    // revisions that will fit, even if all their masks share a single Arc.
    let mut budget = SAVED_BYTES - 2;
    let mut keep = 0;
    for r in stack.iter().rev().take(SAVED_COUNT) {
        let mut bytes = ByteCount::default();
        serde_json::to_writer(&mut bytes, r).map_err(err)?;
        let cost = bytes.0 + 1;
        let Some(left) = budget.checked_sub(cost) else {
            break;
        };
        budget = left;
        keep += 1;
    }
    stack.drain(..stack.len() - keep);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuse_overlong_history_on_read() {
        let doc = serde_json::json!({"version":7, "stamp":[1,1], "recipe":{}, "history":vec![serde_json::json!({});SAVED_COUNT+1]});
        assert!(serde_json::from_value::<Record>(doc).is_err());
    }
    #[test]
    fn bounded_history_keeps_newest_complete_revisions() {
        let mut history: Vec<_> = (0..35)
            .map(|i| Recipe {
                exposure: i as f32 / 10.,
                ..Default::default()
            })
            .collect();
        trim_saved(&mut history).unwrap();
        assert_eq!(history.len(), 32);
        assert_eq!(history[0].exposure, 0.3);
        trim_stack(&mut history, 2 * size_of::<Recipe>());
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].exposure, 3.4);
        assert!(stack_bytes(&history) <= 2 * size_of::<Recipe>());
    }
    #[test]
    fn grouped_recipe_round_trips_into_history() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes (path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let p = std::env::current_exe().unwrap();
        let stamp = super::super::stamp(&p).unwrap();
        let recipe: Recipe = serde_json::from_str(
            r#"{"advanced":{"groups":{"version":1,"layers":[[9,{"kind":"Linear","exposure":40}]]}}}"#
        ).unwrap();
        let shared = vec![recipe.clone(), recipe.clone()];
        assert_eq!(
            stack_bytes(&shared),
            shared.capacity() * size_of::<Recipe>()
                + advanced::history_bytes(&recipe.advanced, None)
        );
        super::super::persist(&db, &p, stamp, recipe.clone()).unwrap();
        let first = super::super::record(&db, &p, stamp).unwrap();
        assert_eq!(first.group_revisions, Some(1));
        assert_eq!(first.recipe, recipe);
        let index = super::super::Edits::from_connection(&db).unwrap();
        assert_eq!(index.get(&p), Some(recipe.clone()));
        super::super::persist(&db, &p, stamp, Recipe::default()).unwrap();
        let mut second = super::super::record(&db, &p, stamp).unwrap();
        assert_eq!(second.group_revisions, Some((1 << 63) | 2));
        assert_eq!(second.history, vec![recipe]);
        second.history[0].advanced = Default::default();
        assert!(second.check_groups().is_err());
    }
    #[test]
    fn damaged_group_records_are_never_overwritten() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes (path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let p = std::env::current_exe().unwrap();
        let stamp = super::super::stamp(&p).unwrap();
        for marker in [None, Some(0), Some(1), Some(2)] {
            let record = Record {
                version: CURRENT_RECIPE,
                group_revisions: marker,
                finish_revisions: Some(3),
                stamp,
                recipe: Recipe::default(),
                history: vec![Recipe::default()],
            };
            let text = serde_json::to_string(&record).unwrap();
            let key = crate::catalog::key(&p);
            db.execute(
                "INSERT OR REPLACE INTO recipes VALUES(?,?)",
                rusqlite::params![key, text],
            )
            .unwrap();
            assert!(
                super::super::persist(
                    &db,
                    &p,
                    stamp,
                    Recipe {
                        exposure: 1.,
                        ..Default::default()
                    }
                )
                .is_err()
            );
            let saved: String = db
                .query_row("SELECT v FROM recipes WHERE path=?", [key], |r| r.get(0))
                .unwrap();
            assert_eq!(saved, text);
        }
    }
}
