use eframe::{egui, egui_wgpu::RenderState};
use image::RgbaImage;
use wgpu::{util::DeviceExt, *};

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
    texture: Texture,
    gain: Buffer,
    group: BindGroup,
    pub id: egui::TextureId,
    rs: RenderState,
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
        // Reuse a single staging allocation. Only the previous photo copy must
        // finish, later compute and presentation can remain in flight.
        if let Some(copy) = self.upload.take() {
            crate::gpu::wait(d, Maintain::WaitForSubmissionIndex(copy));
        }
        let mut encoder = d.create_command_encoder(&Default::default());
        self.belt
            .write_buffer(
                &mut encoder,
                &self.pixels,
                0,
                BufferSize::new(img.len() as u64).unwrap(),
                d,
            )
            .copy_from_slice(img.as_raw());
        self.belt.finish();
        self.upload = Some(self.rs.queue.submit([encoder.finish()]));
        self.belt.recall();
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
        let capacity = u64::from(width) * u64::from(height) * 4;
        // Frame::replace can refresh an existing preview on any backend,
        // including frames initialized directly from the first image.
        let usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
        let pixels = if reuse {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size: capacity,
                usage,
                mapped_at_creation: false,
            })
        } else {
            d.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: img.as_raw(),
                usage,
            })
        };
        let gain = d.create_buffer(&BufferDescriptor {
            label: None,
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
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
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::STORAGE_BINDING
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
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
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: gain.as_entire_binding(),
                },
            ],
        });
        let id = self
            .rs
            .renderer
            .write()
            .register_native_texture(d, &view, FilterMode::Linear);
        let mut f = Frame {
            pixels,
            size: [width, height],
            belt: util::StagingBelt::new(capacity),
            upload: None,
            texture,
            gain,
            group,
            id,
            rs: self.rs.clone(),
        };
        if reuse {
            f.replace(img);
        }
        f
    }
    pub fn adjust(&self, f: &Frame, ev: f32) {
        let mut params = [0; 12];
        params[..4].copy_from_slice(&ev.exp2().to_le_bytes());
        params[4..8].copy_from_slice(&f.size[0].to_le_bytes());
        params[8..].copy_from_slice(&f.size[1].to_le_bytes());
        self.rs.queue.write_buffer(&f.gain, 0, &params);
        let mut enc = self.rs.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &f.group, &[]);
            pass.dispatch_workgroups(f.size[0].div_ceil(8), f.size[1].div_ceil(8), 1);
        }
        self.rs.queue.submit([enc.finish()]);
    }
    pub fn verify(&self) -> Result<u8, String> {
        let img = RgbaImage::from_fn(256, 1, |x, _| {
            image::Rgba([x as u8, 255 - x as u8, (x / 2) as u8, 255])
        });
        let mut f = self.upload(&img);
        let d = &self.rs.device;
        let buf = d.create_buffer(&BufferDescriptor {
            label: None,
            size: 1024,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut max = 0;
        for ev in [-1.25, 0., 0.75] {
            if ev != -1.25 {
                f.replace(&img);
            }
            self.adjust(&f, ev);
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
                        .iter()
                        .zip(reference.as_raw())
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
