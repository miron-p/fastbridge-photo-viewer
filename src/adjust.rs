//! One immutable source per editor session. No editor allocations in the grid.
use crate::develop::{self, Linear, Recipe};
use eframe::egui_wgpu::RenderState;
use std::time::{Duration, Instant};
use wgpu::{util::DeviceExt, *};

// A single 120.25 MiB surface fits common landscape 3:2 and 4:3 sensors.
// Allocate lazily on DX12 and keep small images on exact-sized allocations.
const SURFACE: [u32; 2] = [4736, 3328];
fn reusable(w: u32, h: u32, limit: u32) -> bool {
    limit >= SURFACE[0]
        && w <= SURFACE[0]
        && h <= SURFACE[1]
        && u64::from(w) * u64::from(h) >= 6_000_000
}
// Shared only by editors on the same device. The slot is empty while in use.
pub type Slot = std::sync::Arc<Shared>;
#[derive(Default)]
pub struct Shared {
    free: std::sync::Mutex<Option<(Texture, Instant)>>,
    verified: std::sync::OnceLock<ComputePipeline>,
}

// A short reuse window avoids repeated DX12 allocations while stepping through
// RAWs. An unused surface should not stay resident for a whole browsing session.
pub(crate) fn release_idle(slot: &Slot, ctx: &eframe::egui::Context) {
    let Ok(mut free) = slot.free.try_lock() else {
        return;
    };
    let Some((_, since)) = free.as_ref() else {
        return;
    };
    let remaining = Duration::from_secs(5).saturating_sub(since.elapsed());
    if remaining.is_zero() {
        let (texture, _) = free.take().unwrap();
        drop(free);
        texture.destroy();
        ctx.request_repaint();
    } else {
        drop(free);
        ctx.request_repaint_after(remaining);
    }
}

pub struct Adjust {
    slot: Option<Slot>,
    device: Device,
    queue: Queue,
    pipeline: ComputePipeline,
    lut: Buffer,
    tone_key: Option<[f32; 6]>,
    settings: Buffer,
    source: Option<(usize, Texture)>,
    buffers: Option<Output>,
}
struct Output {
    pixels: Buffer,
    readback: Buffer,
    group: BindGroup,
}
impl Drop for Adjust {
    fn drop(&mut self) {
        self.invalidate_source();
    }
}

// Report driver and shader failures to the editor's CPU fallback.
fn checked<T>(d: &Device, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    d.push_error_scope(ErrorFilter::Internal);
    d.push_error_scope(ErrorFilter::OutOfMemory);
    d.push_error_scope(ErrorFilter::Validation);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    let mut error = None;
    for _ in 0..3 {
        if let Some(e) = pollster::block_on(d.pop_error_scope()) {
            error = Some(e.to_string());
        }
    }
    if let Some(e) = error {
        return Err(e);
    }
    result.map_err(|_| "GPU preview interrupted".to_owned())?
}

impl Adjust {
    pub fn new(rs: RenderState, slot: Slot) -> Result<Self, String> {
        let cached = slot.verified.get().cloned();
        let reuse = cached.is_some();
        let compact = crate::compact_dx12(&rs.adapter);
        let device = rs.device;
        let limits = device.limits();
        if !cfg!(target_endian = "little")
            || limits.max_storage_buffers_per_shader_stage < 2
            || limits.max_compute_invocations_per_workgroup < 64
        {
            return Err("GPU preview requires compute shader support".into());
        }
        let (pipeline, lut, settings) = checked(&device, || {
            let pipeline = cached.unwrap_or_else(|| {
                let shader = device.create_shader_module(include_wgsl!("adjust.wgsl"));
                device.create_compute_pipeline(&ComputePipelineDescriptor {
                    label: Some("Develop preview"),
                    layout: None,
                    module: &shader,
                    entry_point: Some("develop"),
                    compilation_options: Default::default(),
                    cache: None,
                })
            });
            let data: Vec<_> = develop::transfer()
                .iter()
                .flat_map(|&v| u32::from(v).to_le_bytes())
                .collect();
            let lut = device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("sRGB transfer"),
                contents: &data,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            });
            let settings = device.create_buffer(&BufferDescriptor {
                label: Some("Develop settings"),
                size: 144,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            Ok((pipeline, lut, settings))
        })?;
        let mut editor = Self {
            slot: compact.then(|| slot.clone()),
            device,
            queue: rs.queue,
            pipeline,
            lut,
            tone_key: None,
            settings,
            source: None,
            buffers: None,
        };
        // Share only the immutable pipeline. Every editor still owns its
        // settings, mutable tone table and in-flight preview buffers.
        if !reuse || std::env::var_os("GRAINSTRIDE_VERIFY_REUSE").is_some() {
            editor.verify()?;
            let _ = slot.verified.set(editor.pipeline.clone());
        }
        Ok(editor)
    }

    fn verify(&mut self) -> Result<(), String> {
        // Smooth, non-square ramp with edges deliberately misaligned to workgroups.
        let src = Linear::from_fn(247, 153, |x, y| {
            image::Rgb([(x * 257) as u16, (y * 393) as u16, ((x + y) * 131) as u16])
        });
        let start = Instant::now();
        let mut max = 0;
        for r in [
            Recipe::default(),
            Recipe {
                turns: 1,
                crop: [0.02, 0.07, 0.11, 0.04],
                angle: -3.7,
                exposure: 0.6,
                temperature: 17.,
                tint: -9.,
                contrast: 23.,
                shadows: 13.,
                highlights: -24.,
                whites: 7.,
                blacks: 9.,
                vibrance: 15.,
                saturation: -11.,
                distortion: 62.,
                horizontal: -47.,
                vertical: 34.,
                ca_red: -76.,
                ca_blue: 23.,
                vignette: 55.,
                ..Default::default()
            },
            Recipe {
                distortion: -83.,
                horizontal: 30.,
                vertical: -40.,
                vignette: -76.,
                ..Default::default()
            },
        ] {
            let actual = self.render(&src, r.clone(), 231)?;
            let expected = develop::render(&src, r, 231);
            if actual.dimensions() != expected.dimensions() {
                return Err("GPU dimensions differ".into());
            }
            max = max.max(
                actual
                    .as_raw()
                    .iter()
                    .zip(expected.as_raw())
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max()
                    .unwrap_or_default(),
            );
        }
        self.invalidate_source();
        if self.slot.is_some() && std::env::var_os("GRAINSTRIDE_VERIFY_REUSE").is_some() {
            for (w, h) in [(3097, 2075), (3001, 2001)] {
                let pixels = Linear::from_fn(w, h, |x, y| {
                    image::Rgb([(x * 17) as u16, (y * 23) as u16, ((x + y) * 11) as u16])
                });
                let r = Recipe {
                    vibrance: 35.,
                    blacks: 18.,
                    exposure: 0.45,
                    ..Default::default()
                };
                let actual = self.render(&pixels, r.clone(), 1217)?;
                let expected = develop::render(&pixels, r, 1217);
                if actual.dimensions() != expected.dimensions() {
                    return Err("Reused texture size".into());
                }
                let delta = actual
                    .as_raw()
                    .iter()
                    .zip(expected.as_raw())
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max()
                    .unwrap_or_default();
                println!("ENDURANCE_REUSE,{w},{h},{delta}");
                max = max.max(delta);
                self.invalidate_source();
            }
        }
        println!(
            "Develop GPU self-check: max {max}/65535, {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.
        );
        if max > 32 {
            return Err(format!("GPU self-check failed: channel error {max}/65535"));
        }
        Ok(())
    }

    pub fn invalidate_source(&mut self) {
        // The output bind group also owns a view of the full sensor texture.
        self.buffers = None;
        if let Some((_, texture)) = self.source.take() {
            if let Some(slot) = &self.slot
                && texture.width() == SURFACE[0]
                && texture.height() == SURFACE[1]
                && let Ok(mut free) = slot.free.lock()
                && free.is_none()
            {
                *free = Some((texture, Instant::now()));
            } else {
                texture.destroy();
            }
        }
    }

    fn upload(&mut self, src: &Linear) -> Result<(), String> {
        let (w, h) = src.dimensions();
        let id = src.as_ptr() as usize;
        if let Some((addr, t)) = &self.source
            && *addr == id
            && t.width() >= w
            && t.height() >= h
        {
            return Ok(());
        }
        self.invalidate_source();
        let limit = self.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w.max(h) > limit || u64::from(w) * u64::from(h) > 32 << 20 {
            return Err("Source exceeds the GPU preview texture budget".into());
        }
        // Keep a single bounded upload surface across common RAW sizes. DX12
        // otherwise retained several full sensor allocations after closing.
        let reuse = self.slot.is_some() && reusable(w, h, limit);
        let cached = self
            .slot
            .as_ref()
            .filter(|_| reuse)
            .and_then(|slot| slot.free.lock().ok()?.take().map(|(texture, _)| texture));
        let texture = cached.unwrap_or_else(|| {
            self.device.create_texture(&TextureDescriptor {
                label: Some("Linear RGB16"),
                size: Extent3d {
                    width: if reuse { SURFACE[0] } else { w },
                    height: if reuse { SURFACE[1] } else { h },
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Uint,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        // A single mapped upload avoids keeping one host allocation per band
        // in the driver's deferred-release queue on unified-memory DX12.
        let stride = (w * 8).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let rows = ((4 << 20) / stride).max(1).min(h);
        let staging = self.device.create_buffer(&BufferDescriptor {
            label: Some("Sensor upload"),
            size: u64::from(stride) * u64::from(rows),
            usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        for top in (0..h).step_by(rows as usize) {
            let height = rows.min(h - top);
            {
                let mut mapped = staging.slice(..).get_mapped_range_mut();
                let input =
                    &src.as_raw()[(top * w * 3) as usize..((top + height) * w * 3) as usize];
                for (line, dst) in input
                    .chunks_exact(w as usize * 3)
                    .zip(mapped.chunks_exact_mut(stride as usize))
                {
                    for (&[r, g, b], out) in line
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(dst.as_chunks_mut::<8>().0)
                    {
                        *out = (u64::from(r) | (u64::from(g) << 16) | (u64::from(b) << 32))
                            .to_le_bytes();
                    }
                }
            }
            staging.unmap();
            let mut encoder = self.device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_texture(
                TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                TexelCopyTextureInfo {
                    origin: Origin3d { x: 0, y: top, z: 0 },
                    ..texture.as_image_copy()
                },
                Extent3d {
                    width: w,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let copy = self.queue.submit([encoder.finish()]);
            if top + height < h {
                let (tx, rx) = std::sync::mpsc::channel();
                staging.slice(..).map_async(MapMode::Write, move |r| {
                    let _ = tx.send(r);
                });
                crate::gpu::wait(&self.device, Maintain::WaitForSubmissionIndex(copy));
                rx.recv_timeout(Duration::from_secs(3))
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
            }
        }
        self.source = Some((id, texture));
        Ok(())
    }

    fn prepare(&mut self, bytes: u64) -> Result<(), String> {
        if self
            .buffers
            .as_ref()
            .is_some_and(|o| o.pixels.size() >= bytes)
        {
            return Ok(());
        }
        let limit = u64::from(self.device.limits().max_storage_buffer_binding_size).min(64 << 20);
        if bytes > limit {
            return Err("Preview exceeds GPU buffer budget".into());
        }
        self.buffers = None;
        let size = bytes.next_power_of_two().min(limit);
        let buf = |usage| {
            self.device.create_buffer(&BufferDescriptor {
                label: Some("Preview band"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let pixels = buf(BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let readback = buf(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let view = self
            .source
            .as_ref()
            .ok_or("Missing source texture")?
            .1
            .create_view(&Default::default());
        let group = self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("Preview inputs"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: self.settings.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: self.lut.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: pixels.as_entire_binding(),
                },
            ],
        });
        self.buffers = Some(Output {
            pixels,
            readback,
            group,
        });
        Ok(())
    }

    pub fn render(&mut self, src: &Linear, r: Recipe, edge: u32) -> Result<Linear, String> {
        let d = self.device.clone();
        checked(&d, || {
            self.upload(src)?;
            let key = r.soft_tone.then_some([
                r.exposure,
                r.contrast,
                r.highlights,
                r.shadows,
                r.whites,
                r.blacks,
            ]);
            let r = if key != self.tone_key {
                let (params, lut) = develop::mapping(r);
                let words: Vec<_> = lut.iter().map(|&x| u32::from(x).to_le_bytes()).collect();
                self.queue.write_buffer(&self.lut, 0, words.as_flattened());
                self.tone_key = key;
                params
            } else {
                r.without_mapped_tone()
            };
            let (w, h) = (src.width() as f32, src.height() as f32);
            let (ow, oh) = if r.turns % 2 == 1 { (h, w) } else { (w, h) };
            let [l, t, right, bottom] = r.crop;
            let (cw, ch) = (ow * (1. - l - right), oh * (1. - t - bottom));
            let scale = (edge as f32 / cw.max(ch)).min(1.);
            let (dw, dh) = (
                (cw * scale).round().max(1.) as u32,
                (ch * scale).round().max(1.) as u32,
            );
            let (sin, cos) = r.angle.to_radians().sin_cos();
            let zoom = cos.abs() + sin.abs() * (ow / oh).max(oh / ow);
            let ev = r.exposure.exp2();
            let warm = (r.temperature / 150.).exp2();
            let tint = (r.tint / 180.).exp2();
            let lens = crate::optics::Lens::new(r.clone(), w, h);
            let mut params = [
                w,
                h,
                dw as f32,
                dh as f32,
                cw,
                ch,
                l * ow,
                t * oh,
                ow * 0.5,
                oh * 0.5,
                zoom,
                (r.turns % 4) as f32,
                cos,
                sin,
                if r.display_chroma && r.vibrance != 0. {
                    1.
                } else {
                    0.
                },
                0.,
                ev * warm * tint,
                ev / tint,
                ev / warm * tint,
                1. + r.contrast * 0.009,
                0.009 * r.highlights,
                0.012 * r.shadows,
                0.006 * r.whites,
                r.blacks * 0.00055,
                1. + r.saturation / 100.,
                r.vibrance / 100.,
                lens.fringe[0],
                lens.fringe[1],
                lens.perspective[0],
                lens.perspective[1],
                lens.perspective[2],
                lens.perspective[3],
                lens.radial[0],
                lens.radial[1],
                lens.radial[2],
                lens.radial[3],
            ];
            let rows = band_rows(dw, dh, self.slot.is_some());
            self.prepare(u64::from(dw) * u64::from(rows) * 8)?;
            let mut rgb = Vec::with_capacity((dw * dh * 3) as usize);
            for top in (0..dh).step_by(rows as usize) {
                let height = (dh - top).min(rows);
                params[15] = top as f32;
                let bytes = u64::from(dw) * u64::from(height) * 8;
                let out = self.buffers.as_ref().ok_or("Missing preview buffers")?;
                self.queue.write_buffer(
                    &self.settings,
                    0,
                    params.map(f32::to_le_bytes).as_flattened(),
                );
                let mut encoder = d.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &out.group, &[]);
                    pass.dispatch_workgroups(dw.div_ceil(8), height.div_ceil(8), 1);
                }
                encoder.copy_buffer_to_buffer(&out.pixels, 0, &out.readback, 0, bytes);
                let submission = self.queue.submit([encoder.finish()]);
                let slice = out.readback.slice(..bytes);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                crate::gpu::wait(&d, Maintain::WaitForSubmissionIndex(submission));
                rx.recv_timeout(Duration::from_secs(3))
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                {
                    let data = slice.get_mapped_range();
                    for px in data.as_chunks::<8>().0 {
                        rgb.extend_from_slice(&[
                            u16::from_le_bytes([px[0], px[1]]),
                            u16::from_le_bytes([px[2], px[3]]),
                            u16::from_le_bytes([px[4], px[5]]),
                        ]);
                    }
                }
                out.readback.unmap();
            }
            Linear::from_raw(dw, dh, rgb).ok_or("Incorrect preview length".into())
        })
    }
}

#[test]
fn reuse_bounds() {
    assert!(reusable(3900, 2613, 8192));
    assert!(!reusable(3900, 2613, 4096));
    assert!(!reusable(4000, 4000, 8192));
    assert!(!reusable(6000, 4000, 8192));
    assert!(!reusable(1024, 1024, 8192));
}

// All non-final stripes must fill whole 8-row workgroups. The shader uses
// the full frame for geometry and local coordinates only for the destination.
fn band_rows(width: u32, height: u32, compact: bool) -> u32 {
    if !compact {
        return height.max(1);
    }
    let rows = ((4 << 20) / 8 / width.max(1)) & !7;
    rows.max(8).min(height.max(1))
}

#[test]
fn stripes_fit_and_cover_odd_sizes() {
    for w in [1, 513, 1600, 2049, 2560, 4096] {
        for h in [1, 8, 1599, 2560, 4096] {
            let rows = band_rows(w, h, true);
            assert!(rows == h || rows % 8 == 0);
            assert!(w * rows * 8 <= 4 << 20);
            assert_eq!(band_rows(w, h, false), h);
        }
    }
}
