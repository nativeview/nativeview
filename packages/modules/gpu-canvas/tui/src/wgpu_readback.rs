//! Optional `wgpu` offscreen renderer reading GPU textures back to RGBA8 for terminal
//! presentation, with automatic fallback to [`crate::cpu::rasterize_scene_cpu`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use nativeview_backend_tui::block_on;
use nativeview_gpu_canvas::GpuScene2D;
use nativeview_gpu_canvas_wgpu::{GpuCanvasRenderer, RendererConfig};

use crate::cpu::rasterize_scene_cpu;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

struct ReadbackTarget {
    width: u32,
    height: u32,
    padded_bpr: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
}

impl ReadbackTarget {
    fn try_new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        max_texture_dim: u32,
        max_buffer_size: u64,
    ) -> Option<Self> {
        if width == 0 || height == 0 || width > max_texture_dim || height > max_texture_dim {
            return None;
        }
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = width.checked_mul(4)?;
        let padded_bpr = unpadded.div_ceil(align).checked_mul(align)?;
        let staging_size = u64::from(padded_bpr).checked_mul(u64::from(height))?;
        if staging_size == 0 || staging_size > max_buffer_size {
            return None;
        }

        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let int_scope = device.push_error_scope(wgpu::ErrorFilter::Internal);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nv_gpu_canvas_tui_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nv_gpu_canvas_tui_readback"),
            size: staging_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let int_err = block_on(int_scope.pop());
        let oom_err = block_on(oom_scope.pop());
        let val_err = block_on(val_scope.pop());
        if int_err.is_some() || oom_err.is_some() || val_err.is_some() {
            return None;
        }

        Some(Self {
            width,
            height,
            padded_bpr,
            texture,
            view,
            staging,
        })
    }
}

/// Offscreen `wgpu` renderer for [`GpuScene2D`] that reads rendered frames back to RGBA8 bytes.
pub struct OffscreenWgpuCanvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    dead: Arc<AtomicBool>,
    max_texture_dim: u32,
    max_buffer_size: u64,
    renderer: GpuCanvasRenderer,
    last_scene_id: Option<u64>,
    target: Option<ReadbackTarget>,
}

impl OffscreenWgpuCanvas {
    /// Initializes an offscreen `wgpu` device and [`GpuCanvasRenderer`], returning `None` cleanly
    /// if no compatible GPU adapter is available on the host.
    #[must_use]
    pub fn try_new() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("nv_gpu_canvas_tui_device"),
            ..wgpu::DeviceDescriptor::default()
        }))
        .ok()?;

        let dead = Arc::new(AtomicBool::new(false));
        {
            let flag = Arc::clone(&dead);
            device.on_uncaptured_error(Arc::new(move |_err| {
                flag.store(true, Ordering::Release);
            }));
        }
        {
            let flag = Arc::clone(&dead);
            device.set_device_lost_callback(move |_reason, _msg| {
                flag.store(true, Ordering::Release);
            });
        }

        let limits = device.limits();
        let max_texture_dim = limits.max_texture_dimension_2d;
        let max_buffer_size = limits.max_buffer_size;

        let val_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let int_scope = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let renderer = GpuCanvasRenderer::new(&device, RendererConfig::new(TARGET_FORMAT));
        let int_err = block_on(int_scope.pop());
        let oom_err = block_on(oom_scope.pop());
        let val_err = block_on(val_scope.pop());
        if int_err.is_some() || oom_err.is_some() || val_err.is_some() {
            return None;
        }

        Some(Self {
            device,
            queue,
            dead,
            max_texture_dim,
            max_buffer_size,
            renderer,
            last_scene_id: None,
            target: None,
        })
    }

    /// Renders `scene` at `(width, height)` on the GPU and copies tightly packed straight RGBA8
    /// bytes into `out_rgba`.
    pub fn render_rgba(
        &mut self,
        scene: &mut GpuScene2D,
        width: u32,
        height: u32,
        out_rgba: &mut Vec<u8>,
    ) -> bool {
        if self.dead.load(Ordering::Acquire) || width == 0 || height == 0 {
            return false;
        }
        let recreate = self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if recreate {
            self.target = ReadbackTarget::try_new(
                &self.device,
                width,
                height,
                self.max_texture_dim,
                self.max_buffer_size,
            );
        }
        let Some(target) = self.target.as_ref() else {
            return false;
        };

        let sid = scene.scene_id();
        if self.last_scene_id != Some(sid) {
            self.renderer.invalidate();
            self.last_scene_id = Some(sid);
        }

        scene.set_viewport(width as f32, height as f32);
        if !scene.labels().is_empty() {
            scene.ensure_label_layout();
        }

        let val_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let int_scope = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

        let _ = self.renderer.sync(&self.device, &self.queue, scene);

        let clear = scene.clear_color().0;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nv_gpu_canvas_tui_encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nv_gpu_canvas_tui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]),
                            g: f64::from(clear[1]),
                            b: f64::from(clear[2]),
                            a: f64::from(clear[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            self.renderer.render(&mut pass);
        }

        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_bpr),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(std::iter::once(encoder.finish()));

        let int_err = block_on(int_scope.pop());
        let oom_err = block_on(oom_scope.pop());
        let val_err = block_on(val_scope.pop());
        if int_err.is_some() || oom_err.is_some() || val_err.is_some() {
            self.target = None;
            return false;
        }

        let slice = target.staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        if self.device.poll(wgpu::PollType::wait_indefinitely()).is_err()
            || self.dead.load(Ordering::Acquire)
            || !matches!(rx.try_recv(), Ok(Ok(())))
        {
            return false;
        }

        let Ok(mapped) = slice.get_mapped_range() else {
            target.staging.unmap();
            return false;
        };
        let row_bytes = (width as usize).saturating_mul(4);
        let padded = target.padded_bpr as usize;
        let total = row_bytes.saturating_mul(height as usize);
        out_rgba.clear();
        out_rgba.reserve(total.saturating_sub(out_rgba.capacity()));
        for y in 0..(height as usize) {
            let off = y * padded;
            out_rgba.extend_from_slice(&mapped[off..off + row_bytes]);
        }
        drop(mapped);
        target.staging.unmap();
        true
    }
}

/// Renders `scene` via `wgpu` when `canvas` is `Some`, falling back automatically to
/// [`rasterize_scene_cpu`] if GPU rendering is absent or fails.
pub fn render_scene_with_fallback(
    canvas: Option<&mut OffscreenWgpuCanvas>,
    scene: &mut GpuScene2D,
    width: u32,
    height: u32,
    out_rgba: &mut Vec<u8>,
) -> bool {
    if let Some(gpu) = canvas
        && gpu.render_rgba(scene, width, height, out_rgba)
    {
        return true;
    }
    rasterize_scene_cpu(scene, width, height, out_rgba)
}
