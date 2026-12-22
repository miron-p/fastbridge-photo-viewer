use eframe::{egui, egui_wgpu::RenderState};
use image::RgbaImage;
use wgpu::*;

// All windows share one device. wgpu-hal 24 on DX12 uses a single
// auto-reset event for blocking fence waits. Overlapping waits can lose a
// wake-up and block for the full 60 s timeout. Submissions and pixel work
// stay parallel. Callbacks invoked by poll must not re-enter this helper.
pub(crate) fn wait(device: &Device, mode: Maintain) {
    #[cfg(windows)]
    static WAITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(windows)]
    let _guard = WAITER.lock().unwrap_or_else(|e| e.into_inner());
    let _ = device.poll(mode);
}

pub fn cpu(img: &RgbaImage, ev: f32) -> RgbaImage {
    let mut out = img.clone();
    let lut: [u8; 256] = std::array::from_fn(|i| {
        (((i as f32 / 255.).powf(2.2) * ev.exp2())
            .min(1.)
            .powf(1. / 2.2)
            * 255.)
            .round() as u8
    });
    for p in out.pixels_mut() {
        for c in &mut p.0[..3] {
            *c = lut[*c as usize]
        }
        p.0[3] = 255;
    }
    out
}
pub struct Engine {
    pub rs: RenderState,
    pub sensor: crate::adjust::Slot,
    pipeline: ComputePipeline,
}
pub struct Frame {
    pixels: Buffer,
    size: [u32; 2],
    belt: util::StagingBelt,
    upload: Option<SubmissionIndex>,
    staged: Option<CommandEncoder>,
    texture: Texture,
    exposure: Option<Exposure>,
    pub id: egui::TextureId,
    rs: RenderState,
}
struct Exposure {
    gain: Buffer,
    output: Buffer,
    group: BindGroup,
}

fn stride(width: u32) -> u32 {
    (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn pack(img: &RgbaImage, output: &mut [u8]) {
    let line = img.width() as usize * 4;
    for (src, dst) in img
        .as_raw()
        .chunks_exact(line)
        .zip(output.chunks_exact_mut(stride(img.width()) as usize))
    {
        // Match the opaque Browse preview on the CPU path, including PNGs.
        for (p, q) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0)
        {
            // Write whole words to the mapped upload buffer.
            *q = (u32::from_le_bytes(*p) | 0xff00_0000).to_le_bytes();
        }
    }
}

impl Frame {
    pub fn uv(&self) -> egui::Pos2 {
        egui::pos2(
            self.size[0] as f32 / self.texture.width() as f32,
            self.size[1] as f32 / self.texture.height() as f32,
        )
    }
    pub fn fits(&self, img: &RgbaImage) -> bool {
        self.texture.width() >= img.width() && self.texture.height() >= img.height()
    }
    // Return oversized Review allocations on the first new grid selection.
    // Otherwise an entire 2560px texture, storage buffer and staging belt stay
    // resident indefinitely when all subsequent previews are 1024px.
    pub fn fits_preview(&self, img: &RgbaImage, edge: u32) -> bool {
        self.fits(img) && self.texture.width().max(self.texture.height()) <= edge
    }
    pub fn replace(&mut self, img: &RgbaImage) {
        self.size = [img.width(), img.height()];
        let d = &self.rs.device;
        // Reuse a single staging allocation. Wait for its last upload,
        // leaving later adjustments and presentation in flight.
        if let Some(copy) = self.upload.take() {
            crate::gpu::wait(d, Maintain::WaitForSubmissionIndex(copy));
        }
        let mut encoder = d.create_command_encoder(&Default::default());
        let bytes = u64::from(stride(img.width())) * u64::from(img.height());
        pack(
            img,
            &mut self.belt.write_buffer(
                &mut encoder,
                &self.pixels,
                0,
                BufferSize::new(bytes).unwrap(),
                d,
            ),
        );
        self.belt.finish();
        // Submit the upload and display copy together in adjust.
        debug_assert!(self.staged.is_none());
        self.staged = Some(encoder);
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        self.rs.renderer.write().free_texture(&self.id);
    }
}
impl Engine {
    pub fn new(rs: RenderState) -> Self {
        let d = &rs.device;
        let shader = d.create_shader_module(include_wgsl!("exposure.wgsl"));
        let pipeline = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("Exposure"),
            layout: None,
            module: &shader,
            entry_point: Some("expose"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            rs,
            pipeline,
            sensor: Default::default(),
        }
    }
    pub fn upload(&self, img: &RgbaImage) -> Frame {
        let d = &self.rs.device;
        let reuse = crate::compact_dx12(&self.rs.adapter);
        // A 4 MiB square fits both portrait and landscape grid proxies.
        // Reusing it avoids reallocating three resources at each rotation.
        let grid = reuse && img.width().max(img.height()) == 1024;
        let width = if grid { 1024 } else { img.width() };
        // Reserve a single 4:3 surface for common landscape proxies. Smaller
        // images occupy the top left and are sampled only within their UV bounds.
        let height = if grid {
            1024
        } else if reuse && width == 2560 {
            img.height().max(1920)
        } else {
            img.height()
        };
        let capacity = u64::from(stride(width)) * u64::from(height);
        let pixels = d.create_buffer(&BufferDescriptor {
            label: Some("Browse source"),
            size: capacity,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        // egui samples in linear light and encodes for presentation. Use a
        // sampled sRGB texture so encoded preview bytes aren't encoded twice.
        let texture = d.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::COPY_DST
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let display = texture.create_view(&Default::default());
        let id = self
            .rs
            .renderer
            .write()
            .register_native_texture(d, &display, FilterMode::Linear);
        let mut f = Frame {
            pixels,
            size: [width, height],
            belt: util::StagingBelt::new(capacity),
            upload: None,
            staged: None,
            texture,
            exposure: None,
            id,
            rs: self.rs.clone(),
        };
        f.replace(img);
        f
    }

    fn exposure(&self, pixels: &Buffer) -> Exposure {
        let d = &self.rs.device;
        let output = d.create_buffer(&BufferDescriptor {
            label: Some("Exposure result"),
            size: pixels.size(),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let gain = d.create_buffer(&BufferDescriptor {
            label: None,
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: pixels.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: gain.as_entire_binding(),
                },
            ],
        });
        Exposure {
            output,
            gain,
            group,
        }
    }

    pub fn adjust(&self, f: &mut Frame, ev: f32) {
        let [w, h] = f.size;
        let pitch = stride(w);
        let uploading = f.staged.is_some();
        let mut enc = f
            .staged
            .take()
            .unwrap_or_else(|| self.rs.device.create_command_encoder(&Default::default()));
        let source = if ev == 0. {
            &f.pixels
        } else {
            let e = f.exposure.get_or_insert_with(|| self.exposure(&f.pixels));
            let params = [ev.exp2().to_bits(), w, h, pitch / 4].map(u32::to_le_bytes);
            self.rs
                .queue
                .write_buffer(&e.gain, 0, params.as_flattened());
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &e.group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            &e.output
        };
        enc.copy_buffer_to_texture(
            TexelCopyBufferInfo {
                buffer: source,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            f.texture.as_image_copy(),
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.rs.queue.submit([enc.finish()]);
        if uploading {
            f.upload = Some(submission);
            f.belt.recall();
        }
    }
    pub fn verify(&self) -> Result<u8, String> {
        let img = RgbaImage::from_fn(253, 2, |x, y| {
            let x = x + 3 * y;
            image::Rgba([x as u8, 255 - x as u8, (x / 2) as u8, 0])
        });
        let mut f = self.upload(&img);
        let d = &self.rs.device;
        let buf = d.create_buffer(&BufferDescriptor {
            label: None,
            size: 2048,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut max = 0;
        for ev in [-1.25, 0., 0.75] {
            if ev != -1.25 {
                f.replace(&img);
            }
            self.adjust(&mut f, ev);
            let mut enc = d.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                f.texture.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(1024),
                        rows_per_image: None,
                    },
                },
                f.texture.size(),
            );
            self.rs.queue.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            buf.slice(..).map_async(MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            crate::gpu::wait(d, Maintain::Wait);
            rx.recv()
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            let reference = cpu(&img, ev);
            {
                let actual = buf.slice(..).get_mapped_range();
                max = max.max(
                    actual
                        .chunks_exact(1024)
                        .zip(reference.as_raw().chunks_exact(253 * 4))
                        .flat_map(|(row, expected)| row.iter().zip(expected))
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap(),
                );
            }
            buf.unmap();
        }
        Ok(max)
    }
}

#[test]
fn browse_upload_preserves_colour_and_aligns_each_row() {
    for width in [1, 63, 64, 65, 683, 1024] {
        let img = RgbaImage::from_fn(width, 3, |x, y| image::Rgba([x as u8, y as u8, 111, 0]));
        let pitch = stride(width) as usize;
        assert_eq!(pitch % 256, 0);
        let mut bytes = vec![17; pitch * 3];
        pack(&img, &mut bytes);
        for (y, row) in bytes.chunks_exact(pitch).enumerate() {
            for x in 0..width as usize {
                assert_eq!(&row[x * 4..x * 4 + 4], &[x as u8, y as u8, 111, 255]);
            }
            assert!(row[width as usize * 4..].iter().all(|v| *v == 17));
        }
    }
}
