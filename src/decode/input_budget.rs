use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

// Limits compressed JPEG inputs and the full-decoder copy held by simultaneous
// browse decodes. A larger supported file runs alone; this is not a bound on
// native decoder or decoded-pixel memory.
const BUDGET: usize = 64 << 20;

// Reserve the possible decoder copy up front: waiting for extra budget while
// holding the original input could deadlock two concurrent fallback decodes.
pub(super) fn browse_reservation(file_len: usize) -> usize {
    file_len.saturating_add(1).saturating_mul(2)
}
struct Budget {
    used: Mutex<usize>,
    changed: Condvar,
}
static INPUTS: OnceLock<Budget> = OnceLock::new();
pub(super) struct Permit {
    budget: &'static Budget,
    amount: usize,
}
impl Drop for Permit {
    fn drop(&mut self) {
        let mut used = self.budget.used.lock().unwrap_or_else(|e| e.into_inner());
        *used -= self.amount;
        self.budget.changed.notify_all();
    }
}
pub(super) fn acquire_for_decode(
    amount: usize,
    cancel: &crate::speed::Cancel,
) -> Result<Permit, String> {
    let budget = INPUTS.get_or_init(|| Budget {
        used: Mutex::new(0),
        changed: Condvar::new(),
    });
    let mut used = budget.used.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        if *used == 0 || amount <= BUDGET.saturating_sub(*used) {
            *used += amount;
            return Ok(Permit { budget, amount });
        }
        used = budget
            .changed
            .wait_timeout(used, Duration::from_millis(25))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}
// Read in bounded chunks so a superseded request gives up its permit promptly
// between reads. An individual filesystem read and native decoding can block.
pub(super) fn read_input(
    mut input: impl std::io::Read,
    bytes: &mut Vec<u8>,
    cancel: &crate::speed::Cancel,
) -> Result<(), String> {
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if crate::speed::cancelled(cancel) {
            return Err("Superseded".into());
        }
        let n = match input.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        };
        if n == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

    #[test]
    fn browse_reservation_includes_the_input_copy_and_growth_byte() {
        assert_eq!(browse_reservation(10), 22);
        assert_eq!(browse_reservation(usize::MAX), usize::MAX);
    }

    #[test]
    fn full_jpe_detail_fallback_waits_for_budget_and_cancels() {
        use image::ImageEncoder;
        let path = std::env::temp_dir().join(format!("fastbridge-budget-{}.jpe", std::process::id()));
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .write_image(&[127; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        std::fs::write(&path, bytes).unwrap();
        let permit = acquire_for_decode(BUDGET + 1, &Default::default()).unwrap();
        let cancel = crate::speed::Cancel::default();
        let worker_token = cancel.clone();
        let worker_path = path.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            tx.send(super::super::controlled_detail(&worker_path, &worker_token)).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(75)).is_err());
        crate::speed::stop(&cancel);
        assert!(matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Err(e) if e == "Superseded"));
        worker.join().unwrap();
        drop(permit);
        assert!(super::super::controlled_detail(&path, &Default::default()).is_ok());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn interrupted_read_retries_and_observes_cancellation() {
        struct InterruptedReader {
            calls: usize,
            cancel: Option<crate::speed::Cancel>,
        }
        impl std::io::Read for InterruptedReader {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                self.calls += 1;
                if self.calls == 1 {
                    if let Some(cancel) = &self.cancel {
                        crate::speed::stop(cancel);
                    }
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                if self.calls == 2 {
                    out[0] = 9;
                    return Ok(1);
                }
                Ok(0)
            }
        }
        let token = crate::speed::Cancel::default();
        let mut reader = InterruptedReader { calls: 0, cancel: None };
        let mut bytes = Vec::new();
        read_input(&mut reader, &mut bytes, &token).unwrap();
        assert_eq!(bytes, [9]);
        assert_eq!(reader.calls, 3);

        let mut reader = InterruptedReader { calls: 0, cancel: Some(token.clone()) };
        assert!(read_input(&mut reader, &mut Vec::new(), &token).is_err());
        assert_eq!(reader.calls, 1);
    }

    #[test]
    fn cancelled_read_stops_between_chunks() {
        struct CancellingReader(crate::speed::Cancel, usize);
        impl std::io::Read for CancellingReader {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                self.1 += 1;
                crate::speed::stop(&self.0);
                out[0] = 7;
                Ok(1)
            }
        }
        let cancel = crate::speed::Cancel::default();
        let mut reader = CancellingReader(cancel.clone(), 0);
        let mut bytes = Vec::new();
        assert!(read_input(&mut reader, &mut bytes, &cancel).is_err());
        assert_eq!(reader.1, 1);
        assert_eq!(bytes, [7]);
    }

    #[test]
    fn blocked_input_cancels_and_released_budget_wakes_waiters() {
        let token = crate::speed::Cancel::default();
        let oversized = acquire_for_decode(BUDGET + 1, &token).unwrap();
        let blocked = crate::speed::Cancel::default();
        let child_token = blocked.clone();
        let (tx, rx) = mpsc::channel();
        let child = thread::spawn(move || {
            tx.send(acquire_for_decode(1, &child_token).is_err()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        crate::speed::stop(&blocked);
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
        child.join().unwrap();
        let (tx, rx) = mpsc::channel();
        let child = thread::spawn(move || {
            let permit = acquire_for_decode(1, &crate::speed::Cancel::default()).unwrap();
            tx.send(()).unwrap();
            drop(permit);
        });
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        drop(oversized);
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        child.join().unwrap();
    }
}
