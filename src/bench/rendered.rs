//! Opt-in keyboard to framebuffer check. Readback includes the GPU copy
//! and delivery of the screenshot event, never physical panel scan-out.
use crate::{Photo, colour, egui};
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Check {
    pending: Option<egui::Rect>,
    expected: usize,
    started: Option<Instant>,
    requested_ms: f64,
    previous: Vec<[u8; 3]>,
    finished: bool,
    #[cfg(all(feature = "bench-heap", windows))]
    native: Option<super::heap::native::Probe>,
    arrows_only: bool,
}

fn distance(a: &[[u8; 3]], b: &[[u8; 3]]) -> f64 {
    assert_eq!(a.len(), b.len());
    let total: u32 = a
        .iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(x, y)| u32::from(x.abs_diff(*y)))
        .sum();
    total as f64 / (3 * a.len()) as f64
}

fn compare(
    image: &image::RgbaImage,
    frame: &egui::ColorImage,
    rect: egui::Rect,
) -> (Vec<[u8; 3]>, f64) {
    let mut reference = Vec::with_capacity(576);
    let mut observed = Vec::with_capacity(576);
    // Sample at pixel centres away from the border and any clipping antialiasing.
    for y in 1..=24 {
        for x in 1..=24 {
            let px = (rect.left() + rect.width() * x as f32 / 25.).floor();
            let py = (rect.top() + rect.height() * y as f32 / 25.).floor();
            assert!(
                px >= 0. && py >= 0. && px < frame.width() as f32 && py < frame.height() as f32
            );
            let sx = ((px + 0.5 - rect.left()) * image.width() as f32 / rect.width()) as u32;
            let sy = ((py + 0.5 - rect.top()) * image.height() as f32 / rect.height()) as u32;
            let [r, g, b, _] = image[(sx, sy)].0;
            reference.push([r, g, b]);
            let [r, g, b, _] = frame[(px as usize, py as usize)].to_array();
            observed.push([r, g, b]);
        }
    }
    let error = distance(&reference, &observed);
    (observed, error)
}

impl Check {
    pub fn new() -> Self {
        Self {
            #[cfg(all(feature = "bench-heap", windows))]
            native: super::heap::native::Probe::enabled(),
            arrows_only: std::env::var_os("FASTBRIDGE_ARROWS_ONLY").is_some(),
            ..Self::default()
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn request(&mut self, ctx: &egui::Context, rect: egui::Rect, selected: usize) {
        if self.finished || self.pending.is_some() {
            return;
        }
        assert_eq!(
            selected, self.expected,
            "Arrow key did not select the next photo"
        );
        let pixels = rect * ctx.pixels_per_point();
        assert!(pixels.width().min(pixels.height()) >= 32.);
        self.pending = Some(pixels);
        self.requested_ms = self
            .started
            .map_or(0., |start| start.elapsed().as_secs_f64() * 1000.);
        if !self.arrows_only {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
    }

    pub fn input(
        &mut self,
        input: &mut egui::RawInput,
        photo: Option<&Photo>,
        selected: usize,
        count: usize,
        device: Option<&wgpu::Device>,
    ) {
        let Some(rect) = self.pending else { return };
        let capture = input.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image),
            _ => None,
        });
        if !self.arrows_only && capture.is_none() {
            return;
        }
        let elapsed = self
            .started
            .map(|start| start.elapsed().as_secs_f64() * 1000.);
        assert_eq!(selected, self.expected);
        let source = &photo.expect("Preview disappeared before capture").img;
        if self.arrows_only {
            // Same selection and layout path, sampled on the next input pass.
            // No screenshot or claim of displayed pixels for this control.
            if let Some(ms) = elapsed {
                println!("ARROW,{selected},{:.3},{ms:.3}", self.requested_ms);
                super::sample("arrow", ms);
            }
        } else if let Some(image) = capture {
            let mapped = colour::mapped(source);
            let (seen, error) = compare(mapped.as_ref().unwrap_or(source), image, rect);
            assert!(
                error < 16.,
                "Preview mismatch at {selected}, mean channel error {error:.2}"
            );
            if let Some(ms) = elapsed {
                let change = distance(&self.previous, &seen);
                assert!(
                    change > 10.,
                    "Stale or indistinguishable frame at {selected}"
                );
                println!(
                    "RENDERED,{selected},{:.3},{ms:.3},{error:.2},{change:.2}",
                    self.requested_ms
                );
                super::sample("readback", ms);
            }
            self.previous = seen;
        }
        if elapsed.is_some() {
            #[cfg(feature = "bench-heap")]
            super::heap::report(selected);
            #[cfg(all(feature = "bench-heap", windows))]
            if let Some(probe) = &mut self.native {
                probe.report(selected);
            }
            // Keep allocator introspection outside the timed interval. Unsupported
            // backends omit the record rather than claiming zero usage.
            if std::env::var_os("FASTBRIDGE_FRAME_MEMORY").is_some()
                && let Some(report) = device.and_then(wgpu::Device::generate_allocator_report)
            {
                println!(
                    "FRAME_GPU,{selected},{},{}",
                    report.total_allocated_bytes, report.total_reserved_bytes
                );
            }
        }
        self.pending = None;
        if selected + 1 == count {
            self.finished = true;
            return;
        }
        self.expected += 1;
        self.started = Some(Instant::now());
        for pressed in [true, false] {
            input.events.push(egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            });
        }
    }
}
