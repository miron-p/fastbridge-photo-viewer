use eframe::egui;
use std::time::Instant;
#[cfg(feature = "bench-heap")]
mod heap;
pub(crate) mod rendered;

#[derive(Default)]
pub struct Run {
    pub rendered: Option<Box<rendered::Check>>,
    pub web: Option<Box<crate::output::WebTrial>>,
    pub web_cycles: Option<Box<WebCycles>>,
    pub endurance: Option<crate::endurance::Endurance>,
    pub started: Option<Instant>,
    pub scan: Option<Instant>,
    pub selections: usize,
    pub step: usize,
    pub frames: usize,
    pub slider: Option<Instant>,
    pub trace: Option<Box<Trace>>,
    pub ready_ms: Vec<f64>,
    pub redisplays: usize,
    pub trimmed: usize,
    pub throttled: usize,
    pub waits: usize,
    pub longest_wait_ms: f64,
    pub promotions: usize,
}

// Allocated only for an explicitly traced benchmark. No paths or metadata.
#[derive(Default)]
pub struct Trace {
    rows: Vec<Visit>,
    current: Visit,
    last_end: Option<Instant>,
}

#[derive(Default)]
struct Visit {
    source: &'static str,
    queued_bytes: usize,
    skipped_writes: usize,
    first_frame_ms: f64,
    total_ms: f64,
    max_gap_ms: f64,
    gaps_ms: f64,
    updates: usize,
    pressure: bool,
    throttled: bool,
}

impl Trace {
    pub fn begin_update(&mut self, now: Instant) {
        if let Some(end) = self.last_end.take() {
            let gap = now.duration_since(end).as_secs_f64() * 1000.;
            self.current.max_gap_ms = self.current.max_gap_ms.max(gap);
            self.current.gaps_ms += gap;
        }
        self.current.updates += 1;
    }

    pub fn end_update(&mut self) {
        self.last_end = Some(Instant::now());
    }

    pub fn reset_visit(&mut self) {
        self.last_end = None;
        self.current = Visit::default();
    }

    // Store appends these markers to the cached preview description. Keep
    // names and the actual description out of diagnostics.
    pub fn delivery(&mut self, detail: &str, (bytes, skipped): (usize, usize)) {
        if self.current.source.is_empty() {
            self.current.source = match detail.split("   /   ").nth(1) {
                Some("RAM") => "ram",
                Some("DISK") => "disk",
                _ => "render",
            };
            self.current.queued_bytes = bytes;
            self.current.skipped_writes = skipped;
        }
    }

    pub fn frame(&mut self, frame: usize, ms: f64, pressure: bool, throttled: bool) {
        if frame == 1 {
            self.current.first_frame_ms = ms;
        } else if frame == 2 {
            self.current.total_ms = ms;
            self.current.pressure = pressure;
            self.current.throttled = throttled;
            self.rows.push(std::mem::take(&mut self.current));
        }
    }

    fn report(&self, ready: &[f64]) {
        for (i, (v, delivery)) in self.rows.iter().zip(ready).enumerate() {
            println!(
                "VISIT_TRACE,{},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{},{}",
                i + 1,
                delivery,
                v.first_frame_ms,
                v.total_ms,
                v.max_gap_ms,
                v.gaps_ms,
                v.updates,
                v.pressure as u8,
                v.throttled as u8,
                v.source,
                v.queued_bytes,
                v.skipped_writes
            );
        }
    }
}

// Allocated only for the explicit sustained web export benchmark.
pub struct WebCycles {
    count: usize,
    completed: usize,
    idle: Option<Instant>,
    sampled: bool,
}

impl Run {
    pub fn begin_web(&mut self, ctx: &egui::Context) {
        self.web = crate::output::WebTrial::begin(ctx, 0);
        if self.web.is_some()
            && let Ok(value) = std::env::var("FASTBRIDGE_WEB_CYCLES")
        {
            let count = value.parse().unwrap();
            assert!((1..=50).contains(&count));
            self.web_cycles = Some(Box::new(WebCycles {
                count,
                completed: 0,
                idle: None,
                sampled: false,
            }));
        }
    }

    // Some(true) starts another sweep. Some(false) waits for work or idle recovery.
    pub fn poll_web(&mut self, ctx: &egui::Context) -> Option<bool> {
        use std::time::Duration;
        if let Some(job) = &self.web {
            if !job.finished() {
                ctx.request_repaint_after(Duration::from_millis(10));
                return Some(false);
            }
            job.report();
            self.web = None;
            let cycles = self.web_cycles.as_mut()?;
            cycles.completed += 1;
            if cycles.completed < cycles.count {
                self.web = crate::output::WebTrial::begin(ctx, cycles.completed);
                assert!(self.web.is_some());
            } else {
                cycles.idle = Some(Instant::now());
            }
        }
        let cycles = self.web_cycles.as_mut()?;
        if let Some(t) = cycles.idle {
            let elapsed = t.elapsed();
            let target = Duration::from_secs(if cycles.sampled { 15 } else { 7 });
            if elapsed < target {
                ctx.request_repaint_after(target - elapsed);
                return Some(false);
            }
            sample("web_idle", elapsed.as_secs_f64() * 1000.);
            if !cycles.sampled {
                cycles.sampled = true;
                ctx.request_repaint();
                return Some(false);
            }
            self.web_cycles = None;
        }
        self.ready_ms.clear();
        self.trace = self.trace.take().map(|_| Box::default());
        self.step = 0;
        self.frames = 0;
        self.started = Some(Instant::now());
        Some(true)
    }
}

impl Run {
    // Measure selection to foreground delivery independently of upload and
    // the two presentation passes. Keep stdout off the delivery path.
    pub fn first_delivery(&mut self, ms: f64) {
        // A refresh of a selected path can deliver twice before its next visit.
        // Keep the first presentation latency and report refreshes separately.
        if self.ready_ms.len() == self.step {
            self.ready_ms.push(ms);
        } else if self.ready_ms.len() > self.step {
            self.redisplays += 1;
        }
    }
    pub fn report_ready(&mut self) {
        println!("REDISPLAYS,{}", self.redisplays);
        println!(
            "PRESSURE,{},{},{},{:.3},{}",
            self.trimmed, self.throttled, self.waits, self.longest_wait_ms, self.promotions
        );
        let n = self.ready_ms.len();
        if n == 0 {
            return;
        }
        if let Some(trace) = &self.trace {
            trace.report(&self.ready_ms);
        }
        self.ready_ms.sort_unstable_by(f64::total_cmp);
        let mean = self.ready_ms.iter().sum::<f64>() / n as f64;
        let median = (self.ready_ms[n / 2] + self.ready_ms[(n - 1) / 2]) * 0.5;
        let p95 = self.ready_ms[(95 * n).div_ceil(100) - 1];
        println!("READY,{n},{mean:.3},{median:.3},{p95:.3}");
    }
}

#[cfg(windows)]
pub fn sample(label: &str, ms: f64) {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&m) as u32;
    m.cb = size;
    // The EX structure extends PROCESS_MEMORY_COUNTERS; cb selects the extended output.
    unsafe {
        assert_ne!(
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size),
            0
        );
    }
    println!(
        "METRIC,{label},{ms:.3},{},{},{}",
        m.WorkingSetSize, m.PeakWorkingSetSize, m.PrivateUsage
    );
}
#[cfg(not(any(windows, target_os = "linux")))]
pub fn sample(label: &str, ms: f64) {
    println!("METRIC,{label},{ms:.3},0,0,0");
}
#[cfg(target_os = "linux")]
fn memory(text: &str) -> Option<(u64, u64, u64)> {
    let field = |key: &str| {
        let line = text.lines().find_map(|s| s.strip_prefix(key))?;
        line.trim()
            .strip_suffix(" kB")?
            .trim()
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    let rss = field("VmRSS:")?;
    Some((
        rss,
        field("VmHWM:").unwrap_or(rss),
        field("RssAnon:").unwrap_or(0),
    ))
}
#[cfg(target_os = "linux")]
pub fn sample(label: &str, ms: f64) {
    // RssAnon is anonymous resident memory, distinct from Windows private commit.
    let (rss, peak, anon) = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| memory(&s))
        .unwrap_or_default();
    println!("METRIC,{label},{ms:.3},{rss},{peak},{anon}");
}
#[cfg(any(test, target_os = "linux"))]
fn cached_working_set(
    cache: &std::cell::Cell<Option<(Instant, f64)>>,
    now: Instant,
    read: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    if let Some((at, value)) = cache.get()
        && now.saturating_duration_since(at) < std::time::Duration::from_millis(100)
    {
        return Some(value);
    }
    let value = read();
    cache.set(value.map(|value| (now, value)));
    value
}
#[cfg(target_os = "linux")]
pub fn working_set() -> Option<f64> {
    // Reuse recent readings while limiting procfs sampling to ten per second.
    thread_local! {static CACHED:std::cell::Cell<Option<(Instant, f64)>>=const{std::cell::Cell::new(None)};}
    CACHED.with(|cache| {
        cached_working_set(cache, Instant::now(), || {
            Some(memory(&std::fs::read_to_string("/proc/self/status").ok()?)?.0 as f64 / 1e6)
        })
    })
}
#[cfg(test)]
#[test]
fn cached_memory_reading_expires_and_failure_is_not_reused() {
    use std::{cell::Cell, time::Duration};
    let cache = Cell::new(None);
    let now = Instant::now();
    assert_eq!(cached_working_set(&cache, now, || Some(125.)), Some(125.));
    assert_eq!(
        cached_working_set(&cache, now + Duration::from_millis(99), || panic!(
            "unexpected read"
        )),
        Some(125.)
    );
    assert_eq!(
        cached_working_set(&cache, now + Duration::from_millis(100), || None),
        None
    );
    assert_eq!(
        cached_working_set(&cache, now + Duration::from_millis(101), || Some(350.)),
        Some(350.)
    );
}
#[cfg(all(test, target_os = "linux"))]
#[test]
fn proc_memory() {
    assert_eq!(
        memory("VmRSS:\t 1024 kB\nVmHWM: 2048 kB\nRssAnon: 100 kB"),
        Some((1048576, 2097152, 102400))
    );
    assert_eq!(memory("VmHWM: 123 kB"), None);
    assert_eq!(memory("VmRSS: 512 kB"), Some((524288, 524288, 0)));
    assert!(working_set().is_some_and(|m| m > 0.));
}
#[cfg(windows)]
pub fn working_set() -> Option<f64> {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of_val(&m) as u32;
    m.cb = size;
    // Windows fills the base counters in this exact-size structure.
    (unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size) } != 0)
        .then_some(m.WorkingSetSize as f64 / 1e6)
}

#[test]
fn ready_latency_counts_only_first_delivery_per_visit() {
    let mut r = Run::default();
    r.first_delivery(14.);
    r.first_delivery(29.);
    r.step += 1;
    r.first_delivery(11.);
    assert_eq!(r.ready_ms, [14., 11.]);
    assert_eq!(r.redisplays, 1);
}

#[test]
fn trace_keeps_gaps_with_their_own_visit() {
    let mut trace = Trace::default();
    let t = Instant::now();
    trace.last_end = Some(t);
    trace.begin_update(t + std::time::Duration::from_millis(100));
    trace.reset_visit();
    trace.delivery("JPEG   /   DISK   /   1 ms", (4096, 3));
    trace.delivery("JPEG", (0, 4));
    trace.frame(1, 4., false, false);
    trace.last_end = Some(t);
    trace.begin_update(t + std::time::Duration::from_millis(6));
    trace.frame(2, 12., true, false);
    trace.frame(1, 2., false, false);
    trace.frame(2, 3., false, false);
    assert_eq!(trace.rows.len(), 2);
    assert_eq!(trace.rows[0].source, "disk");
    assert_eq!(trace.rows[0].skipped_writes, 3);
    assert_eq!(trace.rows[0].queued_bytes, 4096);
    assert_eq!(trace.rows[0].first_frame_ms, 4.);
    assert_eq!(trace.rows[0].max_gap_ms, 6.);
    assert_eq!(trace.rows[0].gaps_ms, 6.);
    assert!(trace.rows[0].pressure);
    assert_eq!(trace.rows[1].gaps_ms, 0.);
}
