use std::time::Instant;

#[derive(Default)]
pub struct Run {
    pub endurance: Option<crate::endurance::Endurance>,
    pub started: Option<Instant>,
    pub scan: Option<Instant>,
    pub selections: usize,
    pub step: usize,
    pub frames: usize,
    pub slider: Option<Instant>,
    pub ready_ms: Vec<f64>,
    pub redisplays: usize,
    pub trimmed: usize,
    pub throttled: usize,
    pub waits: usize,
    pub longest_wait_ms: f64,
    pub promotions: usize,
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
#[cfg(target_os = "linux")]
pub fn working_set() -> Option<f64> {
    // Limit procfs sampling to ten reads per second even on high refresh displays.
    thread_local! {static CHECKED:std::cell::Cell<Option<Instant>>=const{std::cell::Cell::new(None)};}
    let now = Instant::now();
    if CHECKED
        .get()
        .is_some_and(|last| now.duration_since(last).as_millis() < 100)
    {
        return None;
    }
    CHECKED.set(Some(now));
    Some(memory(&std::fs::read_to_string("/proc/self/status").ok()?)?.0 as f64 / 1e6)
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
