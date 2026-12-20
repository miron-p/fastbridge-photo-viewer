use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Tools {
    pattern: String,
    title: String,
    sets: Option<BTreeMap<String, Vec<PathBuf>>>,
    pub drag: Option<PathBuf>,
    last_check: Option<Instant>,
    watch: Option<Watch>,
}
struct Snapshot {
    edits: Option<develop::Edits>,
    stacks: Vec<Vec<PathBuf>>,
    excluded: HashSet<PathBuf>,
}
struct Watch {
    db: Connection,
    applied: i64,
    job: Option<(i64, mpsc::Receiver<Result<Snapshot, String>>)>,
}
fn revision(c: &Connection) -> Result<i64, String> {
    c.query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())
}
impl Tools {
    pub(super) fn watch(&mut self, c: Connection) -> Result<(), String> {
        c.busy_timeout(Duration::ZERO).map_err(|e| e.to_string())?;
        let applied = revision(&c)?;
        self.watch = Some(Watch {
            db: c,
            applied,
            job: None,
        });
        Ok(())
    }
}
impl Watch {
    fn poll(
        &mut self,
        ctx: &egui::Context,
        current: &develop::Edits,
    ) -> Result<Option<Snapshot>, String> {
        let Ok(now) = revision(&self.db) else {
            return Ok(None);
        };
        if let Some((started, rx)) = &self.job {
            let version = *started;
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Disconnected) => Err("Catalog refresh interrupted".into()),
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
            };
            self.job = None;
            // Another window or a local save committed after this worker began.
            // Never install its stale snapshot. A new read sees the later edits.
            if version != now {
                return Ok(None);
            }
            let snapshot = result?;
            self.applied = version;
            return Ok(Some(snapshot));
        }
        if self.applied != now {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            let old = current.clone();
            std::thread::Builder::new()
                .name("catalog-refresh".into())
                .spawn(move || {
                    let result = (|| -> Result<Snapshot, String> {
                        let db = db()?;
                        let edits = develop::Edits::new()?;
                        Ok(Snapshot {
                            edits: (edits != old).then_some(edits),
                            stacks: get(&db, "stacks")?,
                            excluded: get(&db, "cache_excluded")?,
                        })
                    })();
                    let _ = tx.send(result);
                    ctx.request_repaint();
                })
                .map_err(|e| e.to_string())?;
            self.job = Some((now, rx));
        }
        Ok(None)
    }
}
fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if p.get(i) == Some(&'*') {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(k) = star {
            mark += 1;
            j = mark;
            i = k + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}
impl Desk {
    pub(super) fn keep_closed(&mut self, t: Tab) {
        if self.closed.len() >= 16 {
            self.closed.remove(0);
        }
        self.closed.push(t);
    }
}
impl Browser {
    pub(super) fn reopen(&mut self) {
        if let Some(t) = self.desk.closed.pop() {
            self.desk.tabs.push(t);
            self.tab(self.desk.tabs.len() - 1, false);
        } else {
            self.desk.message = "No closed tabs in this session".into();
        }
    }
    pub(super) fn new_window(&mut self) {
        let path = if self.nav.folder.as_os_str().is_empty() {
            PathBuf::from("--empty")
        } else {
            self.nav.folder.clone()
        };
        if let Err(e) = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .env("GRAINSTRIDE_CHILD", "1")
                .arg(path)
                .spawn()
        }) {
            self.desk.message = e.to_string();
        }
    }
    pub(super) fn sync_window(&mut self, ctx: &egui::Context) {
        if self.bench.is_some() || self.smoke {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        // Defer observation as well as application, so changes during a scan,
        // import or an outstanding optimistic save are retried once idle.
        if self.nav.scan.is_some()
            || self.org.pending > 0
            || !self.org.ready && !self.paths.is_empty()
            || self.extra.content_busy()
        {
            return;
        }
        let t = &mut self.desk.tools;
        let Some(watch) = &mut t.watch else { return };
        if watch.job.is_none()
            && t.last_check
                .is_some_and(|x| x.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        t.last_check = Some(Instant::now());
        let next = match watch.poll(ctx, &self.store.edits) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(e) => {
                self.desk.message = e;
                return;
            }
        };
        t.sets = None;
        if self.desk.maintenance.excluded != next.excluded {
            self.desk.maintenance.excluded = next.excluded;
            self.apply_folder_cache();
        }
        if self.desk.manual != next.stacks {
            self.desk.manual = next.stacks;
            self.org.dirty = true;
        }
        if let Some(edits) = next.edits {
            let active = self
                .paths
                .get(self.selected)
                .is_some_and(|p| self.store.edits.get(p) != edits.get(p));
            self.store.edits = edits.clone();
            self.nav.tiles.edits = edits;
            self.nav.tiles.clear();
            self.ahead.cancel();
            // RAM and disk preview keys already include the recipe. Keep
            // unrelated in-flight decodes and cached previews alive.
            self.desk.compare = Default::default();
            if active {
                self.select(self.selected);
            }
        }
        if !self.paths.is_empty() || self.org.all.is_some() {
            if !self.nav.focus {
                self.desk.restore.get_or_insert(self.desk.scroll);
            }
            self.org.reload_visible(&self.paths);
        }
        ctx.request_repaint();
    }
    pub(super) fn sets_menu(&mut self, ui: &mut Ui) {
        let t = &mut self.desk.tools;
        ui.label("Filename pattern  •  * any length, ? one character");
        ui.text_edit_singleline(&mut t.pattern);
        let pattern = t.pattern.trim().to_owned();
        let mut result = None;
        if ui
            .add_enabled(
                !pattern.is_empty(),
                egui::Button::new("Select matching visible photos"),
            )
            .clicked()
        {
            result = Some(
                self.paths
                    .iter()
                    .filter(|p| wildcard(&pattern, &name(p)))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
        }
        ui.separator();
        ui.label("Saved selection sets");
        ui.text_edit_singleline(&mut t.title);
        let title = t.title.trim().to_owned();
        let sets = t.sets.get_or_insert_with(|| {
            db().and_then(|c| get(&c, "selection_sets"))
                .unwrap_or_default()
        });
        let mut changed = false;
        if ui
            .add_enabled(
                !title.is_empty() && !sets.contains_key(&title) && !self.paths.is_empty(),
                egui::Button::new("Save selection"),
            )
            .clicked()
        {
            let paths = if self.desk.multi.is_empty() {
                vec![self.paths[self.selected].clone()]
            } else {
                self.desk.multi.iter().cloned().collect()
            };
            sets.insert(title, paths);
            changed = true;
            t.title.clear();
        }
        sets.retain(|name, v| {
            let mut keep = true;
            ui.horizontal(|ui| {
                if ui.button(format!("{name} ({})", v.len())).clicked() {
                    result = Some(v.clone());
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove saved set")
                    .clicked()
                {
                    keep = false;
                    changed = true;
                }
            });
            keep
        });
        if changed && let Err(e) = db().and_then(|c| put(&c, "selection_sets", sets)) {
            self.desk.message = e;
        }
        if let Some(paths) = result {
            let visible: HashSet<_> = self.paths.iter().collect();
            let chosen: BTreeSet<_> = paths.into_iter().filter(|p| visible.contains(p)).collect();
            if let Some(i) = self.paths.iter().position(|p| chosen.contains(p)) {
                self.choose(i, Modifiers::NONE);
                self.desk.multi = chosen;
                ui.close_menu();
            } else {
                self.desk.message = "No matching photos in this view. Selection unchanged.".into();
            }
        }
    }
    pub(super) fn scrub_menu(&mut self, ui: &mut Ui) {
        let Some(stack) = self
            .paths
            .get(self.selected)
            .and_then(|p| self.desk.groups.get(p))
            .cloned()
        else {
            return;
        };
        let mut at = stack
            .iter()
            .position(|p| p == &self.paths[self.selected])
            .unwrap_or_default()
            + 1;
        if ui
            .add(egui::Slider::new(&mut at, 1..=stack.len()).text("Scrub stack"))
            .changed()
        {
            self.desk.expanded.extend(stack.iter().cloned());
            self.org.dirty = true;
            self.desk.tools.drag = None;
            self.desk.scrub = Some(stack[at - 1].clone());
            ui.ctx().request_repaint();
        }
    }
}
use std::time::Duration;
#[test]
fn patterns() {
    assert!(wildcard("DSC*?.ARW", "dsc012.arw"));
    assert!(!wildcard("?.jpg", "12.jpg"));
    assert!(wildcard("*é*", "Café"));
}

impl Desk {
    pub(crate) fn recent_paths(&self) -> Vec<PathBuf> {
        self.recent.clone()
    }
}

#[test]
fn shared_catalog_rejects_stale_refresh_and_keeps_later_commit_pending() {
    let path = std::env::temp_dir().join(format!(
        "grain-watch-{}-{:?}.sqlite3",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut t = Tools::default();
    t.watch(catalog::open(&path).unwrap()).unwrap();
    let w = t.watch.as_mut().unwrap();
    let writer = catalog::open(&path).unwrap();
    let before = w.applied;
    put(&writer, "stacks", &vec![vec!["one.jpg", "two.jpg"]]).unwrap();
    let first = revision(&w.db).unwrap();
    assert_ne!(before, first);
    put(&writer, "selection_sets", &vec!["sample"]).unwrap();
    let second = revision(&w.db).unwrap();
    assert_ne!(first, second);
    // A held refresh must not acknowledge either version by observation alone.
    assert_eq!(w.applied, before);
    let finished = || {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(Snapshot {
            edits: None,
            stacks: vec![],
            excluded: HashSet::new(),
        }))
        .unwrap();
        rx
    };
    w.job = Some((first, finished()));
    assert!(
        w.poll(&egui::Context::default(), &develop::Edits::default())
            .unwrap()
            .is_none()
    );
    assert_eq!(w.applied, before);
    w.job = Some((second, finished()));
    assert!(
        w.poll(&egui::Context::default(), &develop::Edits::default())
            .unwrap()
            .is_some()
    );
    assert_eq!(w.applied, second);
    drop(writer);
    drop(t);
    std::fs::remove_file(path).unwrap();
}
