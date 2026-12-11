//! Optional `wgpu` offscreen renderer reading GPU textures back to RGBA8 for terminal
//! presentation, with automatic fallback to [`crate::cpu::rasterize_scene_cpu`].

use std::future::Future;
use std::pin::pin;
use std::sync::mpsc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_gpu_canvas::GpuScene2D;
use nativeview_gpu_canvas_wgpu::{GpuCanvasRenderer, RendererConfig};

use crate::cpu::rasterize_scene_cpu;

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on_wgpu<F: Future>(fut: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned = pin!(fut);
    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park(),
        }
    }
}

struct ReadbackTarget {
    width: u32,
    height: u32,
    padded_bpr: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
}

impl ReadbackTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = width.saturating_mul(4);
        let padded_bpr = unpadded.div_ceil(align) * align;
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
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nv_gpu_canvas_tui_readback"),
            size: u64::from(padded_bpr) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            width,
            height,
            padded_bpr,
            texture,
            view,
            staging,
        }
    }
}

/// Offscreen `wgpu` renderer for [`GpuScene2D`] that reads rendered frames back to RGBA8 bytes.
pub struct OffscreenWgpuCanvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: GpuCanvasRenderer,
    target: Option<ReadbackTarget>,
}

impl OffscreenWgpuCanvas {
    /// Initializes an offscreen `wgpu` device and [`GpuCanvasRenderer`], returning `None` cleanly
    /// if no compatible GPU adapter is available on the host.
    #[must_use]
    pub fn try_new() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = block_on_wgpu(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) = block_on_wgpu(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("nv_gpu_canvas_tui_device"),
            ..wgpu::DeviceDescriptor::default()
        }))
        .ok()?;
        let renderer = GpuCanvasRenderer::new(
            &device,
            RendererConfig::new(wgpu::TextureFormat::Rgba8UnormSrgb),
        );
        Some(Self {
            device,
            queue,
            renderer,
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
        if width == 0 || height == 0 {
            return false;
        }
        let recreate = self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if recreate {
            self.target = Some(ReadbackTarget::new(&self.device, width, height));
        }
        let target = self.target.as_ref().expect("target initialized");

        scene.set_viewport(width as f32, height as f32);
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

        let slice = target.staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if !matches!(rx.recv(), Ok(Ok(()))) {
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
