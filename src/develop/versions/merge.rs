//! Commit a delta against the snapshot opened by this editor. An unrelated
//! version can change in another window without invalidating the entire book.
use super::*;

impl Book {
    fn same_entry(&self, other: &Self, name: &str) -> bool {
        self.ids.get(name) == other.ids.get(name)
            && self.items.get(name) == other.items.get(name)
            && self.papers.get(name) == other.papers.get(name)
    }

    pub(super) fn commit_changes(
        &mut self,
        db: &mut rusqlite::Connection,
        key: &str,
        prior: &Self,
    ) -> Result<()> {
        // Take the writer lock before reading so simultaneous saves serialize.
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        let mut current = Self::load(&tx, key)?;
        let additions = self.items.keys().filter(|k| !prior.items.contains_key(*k));
        for name in prior.items.keys().chain(additions) {
            if self.same_entry(prior, name) {
                continue;
            }
            // Both slots of a rename must still match. In particular, never
            // attach edits to a deleted and recreated copy with the same name.
            if !current.same_entry(prior, name) {
                return Err(format!(
                    "Version “{name}” changed in another window. Reopen this photo."
                ));
            }
            current.items.remove(name);
            current.ids.remove(name);
            current.papers.remove(name);
            if let Some(recipe) = self.items.get(name) {
                current.items.insert(name.clone(), recipe.clone());
                if let Some(id) = self.ids.get(name) {
                    current.ids.insert(name.clone(), id.clone());
                }
                if let Some(paper) = self.papers.get(name) {
                    current.papers.insert(name.clone(), paper.clone());
                }
            }
        }
        current.assign_ids(&tx)?;
        desk::put(&tx, key, &current.items)?;
        desk::put(&tx, &format!("proof19/{key}"), &current.papers)?;
        desk::put(&tx, &format!("copy20/{key}"), &current.ids)?;
        tx.commit().map_err(err)?;
        *self = current;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "snapshot08/dual";

    fn fixture() -> (rusqlite::Connection, Book) {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let mut book = Book::default();
        for name in ["A", "B", "C"] {
            book.items.insert(name.into(), Recipe::default());
        }
        book.papers.insert(
            "B".into(),
            serde_json::from_value(serde_json::json!({
                "name":"Test","fingerprint":42,"intent":1,"paper":true,"warning":false
            }))
            .unwrap(),
        );
        book.commit_changes(&mut db, KEY, &Book::default()).unwrap();
        (db, book)
    }

    #[test]
    fn independent_edits_preserve_proofs_and_deletes_in_both_save_orders() {
        for reverse in [false, true] {
            let (mut db, base) = fixture();
            let mut first = base.clone();
            let mut second = base.clone();
            first.items.get_mut("A").unwrap().exposure = 0.75;
            second.items.get_mut("B").unwrap().contrast = 15.;
            second.papers.get_mut("B").unwrap().fingerprint = 43;
            second.items.remove("C");
            second.ids.remove("C");
            if reverse {
                std::mem::swap(&mut first, &mut second);
            }
            first.commit_changes(&mut db, KEY, &base).unwrap();
            second.commit_changes(&mut db, KEY, &base).unwrap();
            let saved = Book::load(&db, KEY).unwrap();
            assert!(second == saved);
            assert_eq!(saved.items["A"].exposure, 0.75);
            assert_eq!(saved.items["B"].contrast, 15.);
            assert_eq!(saved.papers["B"].fingerprint, 43);
            assert_eq!(saved.ids["A"], base.ids["A"]);
            assert_eq!(saved.ids["B"], base.ids["B"]);
            assert!(!saved.items.contains_key("C") && !saved.ids.contains_key("C"));
        }
    }

    #[test]
    fn stale_copy_cannot_replace_newer_edits_proof_rename_or_recreated_identity() {
        for change in 0..4 {
            let (mut db, base) = fixture();
            let mut stale = base.clone();
            stale.items.get_mut("A").unwrap().exposure = 1.;
            stale.items.get_mut("B").unwrap().exposure = 2.;
            let mut current = base.clone();
            match change {
                0 => current.items.get_mut("B").unwrap().exposure = -1.,
                1 => current.papers.get_mut("B").unwrap().fingerprint = 55,
                2 => current.transfer("B", "Renamed", true).unwrap(),
                _ => {
                    current.ids.remove("B");
                }
            }
            current.commit_changes(&mut db, KEY, &base).unwrap();
            assert!(stale.commit_changes(&mut db, KEY, &base).is_err());
            assert!(Book::load(&db, KEY).unwrap() == current);
        }
    }
}
