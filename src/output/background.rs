//! Application-owned exports. Develop and detached views share the same activity
//! list, but closing a view never owns or cancels an already submitted batch.
use super::*;
use crate::activity::{Action, Row};
use std::sync::{Mutex, Weak, atomic::Ordering};

const MAX_ACTIVE: usize = 2;
fn active_limit() -> usize {
    if super::SERIAL_EXPORTS.load(std::sync::atomic::Ordering::Relaxed) {
        1
    } else {
        MAX_ACTIVE
    }
}
const MAX_PENDING: usize = 32;
const MAX_HISTORY: usize = 24;

// Claim names on the worker, never enumerate a whole destination on the UI
// thread. The staged no-replace publish is still the final authority.
static WRITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
pub(super) struct Claim(PathBuf);
impl Claim {
    pub(super) fn acquire(path: &Path) -> Result<Self> {
        #[cfg(windows)]
        let key = PathBuf::from(path.to_string_lossy().to_lowercase());
        #[cfg(not(windows))]
        let key = path.to_owned();
        let mut paths = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if paths.contains(&key) {
            return Err(format!(
                "Another export is writing {}. Choose a different name.",
                name(path)
            ));
        }
        paths.push(key.clone());
        Ok(Self(key))
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        WRITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|p| p != &self.0);
    }
}

#[derive(Default)]
struct Pool {
    serial: u64,
    jobs: Vec<Job>,
}

#[derive(Clone, Default)]
pub(super) struct Exports(Arc<Mutex<Pool>>);

struct Job {
    id: u64,
    title: String,
    folder: String,
    state: State,
}

type Work = (Arc<Batch>, Vec<usize>);
enum State {
    Pending(Work),
    Active(Running),
    Finished { detail: String, retry: Option<Work> },
}

fn key() -> egui::Id {
    egui::Id::new("fastbridge.active.exports")
}

// A weak registration prevents a cycle between the root and worker contexts.
pub(super) fn pool(ctx: &egui::Context) -> Option<Exports> {
    ctx.data(|d| d.get_temp::<Weak<Mutex<Pool>>>(key()))?
        .upgrade()
        .map(Exports)
}

impl Exports {
    fn lock(&self) -> std::sync::MutexGuard<'_, Pool> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn submit(&self, first: Batch, rest: Vec<Batch>) -> Result<()> {
        let mut pool = self.lock();
        if pool.pending() + rest.len() + 1 > MAX_PENDING {
            return Err("The export queue is full. Wait for a job to finish.".into());
        }
        for mut batch in std::iter::once(first).chain(rest) {
            // Do not keep full-resolution editor buffers alive behind a queue.
            if pool.pending() >= active_limit() {
                batch.source = None;
            }
            pool.serial += 1;
            let id = pool.serial;
            let title = format!(
                "Export {} · {}",
                batch.prefs.format.title(),
                name(&batch.files[0])
            );
            let folder = batch.folder.display().to_string();
            let tasks = (0..batch.task_count()).collect();
            pool.jobs.push(Job {
                id,
                title,
                folder,
                state: State::Pending((Arc::new(batch), tasks)),
            });
        }
        Ok(())
    }
}

impl Pool {
    fn pending(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| !matches!(j.state, State::Finished { .. }))
            .count()
    }
    fn poll(&mut self, ctx: &egui::Context, history: &mut Vec<String>) {
        let mut active = 0;
        for job in &mut self.jobs {
            if let State::Active(run) = &job.state {
                if run.thread.is_finished() {
                    let p = run.progress.lock().unwrap_or_else(|e| e.into_inner());
                    let stopped = speed::cancelled(&run.cancel);
                    let mut detail = p.summary(stopped);
                    if p.total > 1 {
                        detail.push_str(" · ");
                        detail.push_str(&job.folder);
                    }
                    if let Some(reason) = p.issues.first() {
                        detail.push_str(" · ");
                        detail.push_str(reason);
                    } else if !stopped && p.done + p.errors < p.total {
                        detail.push_str(" · Export interrupted");
                    }
                    let remaining: Vec<_> = p
                        .unfinished
                        .iter()
                        .enumerate()
                        .filter_map(|(i, v)| v.then_some(i))
                        .collect();
                    drop(p);
                    let retry = (!remaining.is_empty()).then(|| (run.batch.clone(), remaining));
                    history.push(format!("{} · {detail}", job.folder));
                    job.state = State::Finished { detail, retry };
                    if let State::Finished {
                        retry: Some((batch, _)),
                        ..
                    } = &mut job.state
                        && let Some(b) = Arc::get_mut(batch)
                    {
                        b.source = None;
                    }
                } else {
                    active += 1;
                }
            }
        }
        for job in &mut self.jobs {
            if active >= active_limit() {
                break;
            }
            if let State::Pending((batch, tasks)) = &job.state {
                job.state =
                    match batch
                        .clone()
                        .run_with_schedule(ctx.clone(), tasks.clone(), active == 0)
                    {
                        Ok(run) => {
                            active += 1;
                            State::Active(run)
                        }
                        Err(detail) => State::Finished {
                            detail,
                            retry: Some((batch.clone(), tasks.clone())),
                        },
                    };
            }
        }
        history.drain(..history.len().saturating_sub(128));
        let mut excess = self.jobs.len().saturating_sub(MAX_HISTORY + self.pending());
        self.jobs.retain(|job| {
            if excess > 0 && matches!(job.state, State::Finished { retry: None, .. }) {
                excess -= 1;
                return false;
            }
            true
        });
        // Keep the most recent retryable failures after pruning successes.
        // Unbounded failures would pin one file list per failed batch.
        if excess != 0 {
            self.jobs.retain(|job| {
                if excess > 0 && matches!(job.state, State::Finished { .. }) {
                    excess -= 1;
                    return false;
                }
                true
            });
        }
        if active > 0 {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}

impl Dialog {
    pub(crate) fn poll_background(&mut self, ctx: &egui::Context) {
        let exports = &self.background_exports;
        if pool(ctx).is_none() {
            ctx.data_mut(|d| d.insert_temp(key(), Arc::downgrade(&exports.0)));
        }
        exports.lock().poll(ctx, &mut self.history);
    }

    pub(crate) fn rows(&self) -> Vec<(u64, Row)> {
        self.background_exports
            .lock()
            .jobs
            .iter()
            .map(|job| {
                let mut row = Row {
                    label: job.title.clone(),
                    detail: String::new(),
                    progress: None,
                    paused: false,
                    failed: false,
                    can_pause: false,
                    queued: matches!(&job.state, State::Pending(_)),
                    finished: false,
                };
                match &job.state {
                    State::Pending(_) => row.detail = format!("Waiting · {}", job.folder),
                    State::Active(run) => {
                        let p = run.progress.lock().unwrap_or_else(|e| e.into_inner());
                        let stopping = speed::cancelled(&run.cancel);
                        row.can_pause = !stopping;
                        row.paused = !stopping && run.pause.load(Ordering::Relaxed);
                        row.progress = Some((p.done + p.errors) as f32 / p.total.max(1) as f32);
                        let label = if stopping {
                            "Stopping"
                        } else if row.paused {
                            "Paused"
                        } else {
                            "Exporting"
                        };
                        row.detail = format!(
                            "{label} · {} / {} · {} → {}",
                            p.done + p.errors,
                            p.total,
                            p.active,
                            job.folder
                        );
                    }
                    State::Finished { detail, retry } => {
                        row.finished = true;
                        row.failed = retry.is_some();
                        row.progress = (!row.failed).then_some(1.);
                        row.detail = detail.clone();
                    }
                }
                (job.id, row)
            })
            .collect()
    }

    pub(crate) fn control(&mut self, id: u64, action: Action) {
        let mut jobs = self.background_exports.lock();
        let Some(index) = jobs.jobs.iter().position(|job| job.id == id) else {
            return;
        };
        match (&jobs.jobs[index].state, action) {
            (State::Active(run), Action::Stop) => speed::stop(&run.cancel),
            (State::Active(run), Action::Pause) => run.pause.store(true, Ordering::Relaxed),
            (State::Active(run), Action::Resume) => run.pause.store(false, Ordering::Relaxed),
            (State::Pending(work), Action::Stop) => {
                jobs.jobs[index].state = State::Finished {
                    detail: "Stopped before starting".into(),
                    retry: Some(work.clone()),
                };
                if let State::Finished {
                    retry: Some((batch, _)),
                    ..
                } = &mut jobs.jobs[index].state
                    && let Some(b) = Arc::get_mut(batch)
                {
                    b.source = None;
                }
            }
            (
                State::Finished {
                    retry: Some(work), ..
                },
                Action::Retry,
            ) if jobs.pending() < MAX_PENDING => {
                let pending = State::Pending(work.clone());
                let mut job = jobs.jobs.remove(index);
                jobs.serial += 1;
                job.id = jobs.serial;
                job.state = pending;
                jobs.jobs.push(job);
            }
            (State::Finished { .. }, Action::Dismiss) => {
                jobs.jobs.remove(index);
            }
            _ => {}
        }
    }
}

#[test]
fn shared_jobs_cancel_retry_and_never_replace_files() {
    let dir = std::env::temp_dir().join(format!(
        "fastbridge-export-ui-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    let src = dir.join("input.png");
    image::RgbImage::new(32, 32).save(&src).unwrap();
    let ctx = egui::Context::default();
    let mut root = Dialog::default();
    root.poll_background(&ctx);
    let submit = |suffix: &str| {
        let mut b = Batch::benchmark_fixture(dir.clone(), src.clone(), Recipe::default());
        b.prefs.suffix = suffix.to_owned();
        pool(&ctx).unwrap().submit(b, vec![]).unwrap();
    };
    fs::write(dir.join("input-b.jpg"), b"original").unwrap();
    submit("-a");
    submit("-b");
    submit("-c");
    assert!(!root.busy() && root.rows().len() == 3);
    root.poll_background(&ctx);
    let rows = root.rows();
    assert!(rows[0].1.can_pause && rows[1].1.can_pause && !rows[2].1.can_pause);
    root.control(rows[0].0, Action::Pause);
    assert!(root.rows()[0].1.paused);
    root.control(rows[0].0, Action::Resume);
    root.control(rows[2].0, Action::Stop);
    let wait = |root: &mut Dialog| {
        let deadline = Instant::now() + Duration::from_secs(8);
        while root.rows().iter().any(|(_, row)| !row.finished) {
            assert!(Instant::now() < deadline);
            root.poll_background(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait(&mut root);
    assert!(dir.join("input-a.jpg").is_file());
    assert_eq!(fs::read(dir.join("input-b.jpg")).unwrap(), b"original");
    assert!(!dir.join("input-c.jpg").exists());
    assert!(root.rows()[1].1.failed);
    root.control(rows[2].0, Action::Retry);
    wait(&mut root);
    assert!(dir.join("input-c.jpg").is_file());
    assert_ne!(root.rows()[2].0, rows[2].0);
    for file in fs::read_dir(&dir).unwrap() {
        fs::remove_file(file.unwrap().path()).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
