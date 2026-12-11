//! Optional headless offscreen `wgpu` fragment shader evaluator for `nativeview-shader-tui`.
//!
//! Shares one lazy `wgpu::Device` / `wgpu::Queue` per process, compiles WGSL preset or custom
//! fragment modules on demand, renders a fullscreen triangle into an `Rgba8Unorm` texture, and
//! reads back tightly packed RGBA8 bytes into the caller's reusable buffer. Returns `false` when
//! no adapter is present so [`crate::ShaderTuiSystem`] falls back cleanly to CPU evaluation.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_abi::xxh64;
use nativeview_shader::{
    lower_preset, pack_preset_wgsl_uniforms, ShaderLanguage, ShaderPreset, ShaderUniformsView,
    MAX_WGSL_PRESET_UNIFORM_BYTES,
};

const FULLSCREEN_VERT_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, vid == 1u);
    let y = select(-1.0, 3.0, vid == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}
"#;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const UNIFORM_BUF_BYTES: u64 = 128; // >= MAX_WGSL_PRESET_UNIFORM_BYTES (80), 16-byte aligned

struct ThreadWaker(Thread);
impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(future);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park(),
        }
    }
}

struct CachedTarget {
    width: u32,
    height: u32,
    bytes_per_row: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline_layout: wgpu::PipelineLayout,
    vert_module: wgpu::ShaderModule,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipelines: HashMap<u64, Option<wgpu::RenderPipeline>>,
    target: Option<CachedTarget>,
}

impl GpuState {
    fn try_new() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv_shader_tui_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nv_shader_tui_pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let vert_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nv_shader_tui_vert"),
            source: wgpu::ShaderSource::Wgsl(FULLSCREEN_VERT_WGSL.into()),
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nv_shader_tui_uniforms"),
            size: UNIFORM_BUF_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv_shader_tui_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        Some(Self {
            device,
            queue,
            pipeline_layout,
            vert_module,
            uniform_buf,
            bind_group,
            pipelines: HashMap::new(),
            target: None,
        })
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> &CachedTarget {
        let need_new = self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if need_new {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("nv_shader_tui_rt"),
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
            let bytes_per_row = (width * 4).div_ceil(256) * 256;
            let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nv_shader_tui_readback"),
                size: u64::from(bytes_per_row) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.target = Some(CachedTarget {
                width,
                height,
                bytes_per_row,
                texture,
                view,
                readback,
            });
        }
        // SAFETY/invariant: `self.target` was just populated above when `None`.
        match self.target.as_ref() {
            Some(t) => t,
            None => unreachable!(),
        }
    }

    fn get_or_build_pipeline(&mut self, key: u64, wgsl_src: &str) -> Option<&wgpu::RenderPipeline> {
        if !self.pipelines.contains_key(&key) {
            // Guard against invalid custom WGSL via wgpu validation error scope.
            let scope = self
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let frag_module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("nv_shader_tui_frag"),
                    source: wgpu::ShaderSource::Wgsl(wgsl_src.into()),
                });
            let pipeline = self
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("nv_shader_tui_pipe"),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.vert_module,
                        entry_point: Some("vs_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &frag_module,
                        entry_point: Some("fs_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: TARGET_FORMAT,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            let err = block_on(scope.pop());
            let built = if err.is_none() { Some(pipeline) } else { None };
            // Keep pipeline cache bounded so dynamic custom shaders cannot grow unboundedly.
            if self.pipelines.len() >= 64 {
                self.pipelines.clear();
            }
            self.pipelines.insert(key, built);
        }
        self.pipelines.get(&key).and_then(|p| p.as_ref())
    }

    fn render(
        &mut self,
        key: u64,
        wgsl_src: &str,
        uniform_bytes: &[u8],
        width: u32,
        height: u32,
        out_rgba: &mut [u8],
    ) -> bool {
        let expected_len = (width as usize) * (height as usize) * 4;
        if out_rgba.len() < expected_len {
            return false;
        }
        if self.get_or_build_pipeline(key, wgsl_src).is_none() {
            return false;
        }
        let _ = self.ensure_target(width, height);
        let Some(pipeline) = self.pipelines.get(&key).and_then(|p| p.as_ref()) else {
            return false;
        };
        let Some(target) = self.target.as_ref() else {
            return false;
        };

        self.queue
            .write_buffer(&self.uniform_buf, 0, uniform_bytes);

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nv_shader_tui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        enc.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(enc.finish()));

        let slice = target.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(Ok(())) = rx.recv() else {
            return false;
        };
        let Ok(mapped) = slice.get_mapped_range() else {
            target.readback.unmap();
            return false;
        };
        let row_bytes = (width as usize) * 4;
        let stride = target.bytes_per_row as usize;
        for y in 0..(height as usize) {
            let src_off = y * stride;
            let dst_off = y * row_bytes;
            out_rgba[dst_off..dst_off + row_bytes]
                .copy_from_slice(&mapped[src_off..src_off + row_bytes]);
        }
        drop(mapped);
        target.readback.unmap();
        true
    }
}

fn shared_gpu() -> Option<&'static Mutex<GpuState>> {
    static GPU: OnceLock<Option<Mutex<GpuState>>> = OnceLock::new();
    GPU.get_or_init(|| GpuState::try_new().map(Mutex::new))
        .as_ref()
}

/// Returns `true` when an offscreen `wgpu` adapter and device were initialized successfully.
pub fn gpu_available() -> bool {
    shared_gpu().is_some()
}

/// Attempts offscreen `wgpu` rendering for a built-in preset or custom WGSL source.
///
/// Returns `true` if `out_rgba` (`width * height * 4` bytes) was populated by the GPU, or `false`
/// when no GPU adapter is available or the shader cannot run on `wgpu`.
pub(crate) fn render_shader_wgpu(
    preset: ShaderPreset,
    custom_wgsl: Option<&str>,
    width: u32,
    height: u32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    out_rgba: &mut [u8],
) -> bool {
    let Some(gpu_mutex) = shared_gpu() else {
        return false;
    };

    let (key, wgsl_src, u_len, uniform_buf) = if preset.is_builtin() {
        let Some(src) = lower_preset(preset, ShaderLanguage::Wgsl) else {
            return false;
        };
        let mut buf = [0u8; MAX_WGSL_PRESET_UNIFORM_BYTES];
        let Some(len) =
            pack_preset_wgsl_uniforms(preset, width as f32, height as f32, time_s, uniforms, &mut buf)
        else {
            return false;
        };
        (u64::from(preset as u8) | 0x0100_0000_0000_0000u64, src, len, buf)
    } else if let Some(src) = custom_wgsl {
        let mut buf = [0u8; MAX_WGSL_PRESET_UNIFORM_BYTES];
        buf[0..4].copy_from_slice(&(width as f32).to_le_bytes());
        buf[4..8].copy_from_slice(&(height as f32).to_le_bytes());
        buf[8..12].copy_from_slice(&time_s.to_le_bytes());
        (xxh64(src.as_bytes(), 0x5747_534C), src, 16, buf)
    } else {
        return false;
    };

    let mut guard = gpu_mutex.lock().unwrap_or_else(|e| e.into_inner());
    guard.render(key, wgsl_src, &uniform_buf[..u_len], width, height, out_rgba)
}
