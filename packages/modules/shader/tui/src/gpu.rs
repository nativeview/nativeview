//! Optional headless offscreen `wgpu` fragment shader evaluator for `nativeview-shader-tui`.
//!
//! Shares one lazy `wgpu::Device` / `wgpu::Queue` per process with device-loss / uncaptured-error
//! callbacks and per-frame validation/OOM/internal error scopes so GPU failures never panic the
//! terminal process and fall back cleanly to deterministic CPU evaluation.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_backend_tui::demultiply_premul_rgba_in_place;
use nativeview_shader::{
    lower_preset, pack_preset_wgsl_uniforms, sanitize_f32, ShaderLanguage, ShaderPreset,
    ShaderUniformValue, ShaderUniformsView, MAX_WGSL_PRESET_UNIFORM_BYTES,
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
const MAX_CUSTOM_WGSL_UNIFORM_BYTES: usize = 1024;
const UNIFORM_BUF_BYTES: u64 = MAX_CUSTOM_WGSL_UNIFORM_BYTES as u64;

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
    dead: Arc<AtomicBool>,
    max_texture_dim: u32,
    max_buffer_size: u64,
    pipeline_layout: wgpu::PipelineLayout,
    vert_module: wgpu::ShaderModule,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Keyed by exact WGSL source string (zero-alloc `&str` lookup on hit, collision-free).
    pipelines: HashMap<String, Option<wgpu::RenderPipeline>>,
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
            dead,
            max_texture_dim,
            max_buffer_size,
            pipeline_layout,
            vert_module,
            uniform_buf,
            bind_group,
            pipelines: HashMap::new(),
            target: None,
        })
    }

    #[inline]
    fn is_alive(&self) -> bool {
        !self.dead.load(Ordering::Acquire)
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> bool {
        if width == 0
            || height == 0
            || width > self.max_texture_dim
            || height > self.max_texture_dim
        {
            return false;
        }
        let Some(row_raw) = width.checked_mul(4) else {
            return false;
        };
        let bytes_per_row = row_raw.div_ceil(256).saturating_mul(256);
        let buf_size = u64::from(bytes_per_row).saturating_mul(u64::from(height));
        if buf_size == 0 || buf_size > self.max_buffer_size {
            return false;
        }

        let need_new = self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if need_new {
            let val_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let int_scope = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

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
            let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nv_shader_tui_readback"),
                size: buf_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            let int_err = block_on(int_scope.pop());
            let oom_err = block_on(oom_scope.pop());
            let val_err = block_on(val_scope.pop());
            if int_err.is_some() || oom_err.is_some() || val_err.is_some() {
                self.target = None;
                return false;
            }
            self.target = Some(CachedTarget {
                width,
                height,
                bytes_per_row,
                texture,
                view,
                readback,
            });
        }
        self.target.is_some()
    }

    fn get_or_build_pipeline(&mut self, wgsl_src: &str) -> Option<&wgpu::RenderPipeline> {
        if !self.pipelines.contains_key(wgsl_src) {
            let val_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let int_scope = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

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

            let int_err = block_on(int_scope.pop());
            let oom_err = block_on(oom_scope.pop());
            let val_err = block_on(val_scope.pop());
            let built = if int_err.is_none() && oom_err.is_none() && val_err.is_none() {
                Some(pipeline)
            } else {
                None
            };
            if self.pipelines.len() >= 64 {
                self.pipelines.clear();
            }
            self.pipelines.insert(wgsl_src.to_owned(), built);
        }
        self.pipelines.get(wgsl_src).and_then(|p| p.as_ref())
    }

    fn render(
        &mut self,
        wgsl_src: &str,
        uniform_bytes: &[u8],
        width: u32,
        height: u32,
        demultiply_output: bool,
        out_rgba: &mut [u8],
    ) -> bool {
        if !self.is_alive() {
            return false;
        }
        let Some(expected_len) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return false;
        };
        if out_rgba.len() < expected_len
            || uniform_bytes.len() > MAX_CUSTOM_WGSL_UNIFORM_BYTES
            || self.get_or_build_pipeline(wgsl_src).is_none()
            || !self.ensure_target(width, height)
        {
            return false;
        }
        let Some(pipeline) = self.pipelines.get(wgsl_src).and_then(|p| p.as_ref()) else {
            return false;
        };
        let Some(target) = self.target.as_ref() else {
            return false;
        };

        let val_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let int_scope = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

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

        let int_err = block_on(int_scope.pop());
        let oom_err = block_on(oom_scope.pop());
        let val_err = block_on(val_scope.pop());
        if int_err.is_some() || oom_err.is_some() || val_err.is_some() || !self.is_alive() {
            self.target = None;
            return false;
        }

        let Some(target) = self.target.as_ref() else {
            return false;
        };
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
        if demultiply_output {
            demultiply_premul_rgba_in_place(&mut out_rgba[..expected_len]);
        }
        true
    }
}

fn shared_gpu() -> Option<&'static Mutex<GpuState>> {
    static GPU: OnceLock<Option<Mutex<GpuState>>> = OnceLock::new();
    GPU.get_or_init(|| GpuState::try_new().map(Mutex::new))
        .as_ref()
}

/// Returns `true` when an offscreen `wgpu` adapter and device were initialized and remain alive.
pub fn gpu_available() -> bool {
    shared_gpu().is_some_and(|m| m.lock().unwrap_or_else(|e| e.into_inner()).is_alive())
}

#[inline]
const fn align_up(off: usize, align: usize) -> usize {
    (off + (align - 1)) & !(align - 1)
}

#[inline]
fn write_f32_le(out: &mut [u8], off: usize, v: f32) {
    out[off..off + 4].copy_from_slice(&sanitize_f32(v).to_le_bytes());
}

/// Packs built-in `(iResolution, iTime, iScale = 1.0)` followed by all typed user uniforms from
/// `uniforms` in canonical 16-byte-aligned std140/WGSL order into `out` with zero heap allocations.
fn pack_custom_wgsl_uniforms(
    width: f32,
    height: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    out: &mut [u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES],
) -> Option<usize> {
    out.fill(0);
    write_f32_le(out, 0, width);
    write_f32_le(out, 4, height);
    write_f32_le(out, 8, time_s);
    write_f32_le(out, 12, 1.0); // iScale = 1.0 per ShaderSource uniform contract

    let mut cursor = 16usize;
    if let Some(view) = uniforms {
        for entry in view.iter() {
            match entry.value {
                ShaderUniformValue::Float(v) => {
                    cursor = align_up(cursor, 4);
                    if cursor + 4 > out.len() {
                        return None;
                    }
                    write_f32_le(out, cursor, v);
                    cursor += 4;
                }
                ShaderUniformValue::Int(i) => {
                    cursor = align_up(cursor, 4);
                    if cursor + 4 > out.len() {
                        return None;
                    }
                    out[cursor..cursor + 4].copy_from_slice(&i.to_le_bytes());
                    cursor += 4;
                }
                ShaderUniformValue::Vec2([x, y]) => {
                    cursor = align_up(cursor, 8);
                    if cursor + 8 > out.len() {
                        return None;
                    }
                    write_f32_le(out, cursor, x);
                    write_f32_le(out, cursor + 4, y);
                    cursor += 8;
                }
                ShaderUniformValue::Vec3([x, y, z]) => {
                    cursor = align_up(cursor, 16);
                    if cursor + 12 > out.len() {
                        return None;
                    }
                    write_f32_le(out, cursor, x);
                    write_f32_le(out, cursor + 4, y);
                    write_f32_le(out, cursor + 8, z);
                    cursor += 12;
                }
                ShaderUniformValue::Vec4([x, y, z, w]) => {
                    cursor = align_up(cursor, 16);
                    if cursor + 16 > out.len() {
                        return None;
                    }
                    write_f32_le(out, cursor, x);
                    write_f32_le(out, cursor + 4, y);
                    write_f32_le(out, cursor + 8, z);
                    write_f32_le(out, cursor + 12, w);
                    cursor += 16;
                }
                ShaderUniformValue::Color(c) => {
                    cursor = align_up(cursor, 16);
                    if cursor + 16 > out.len() {
                        return None;
                    }
                    write_f32_le(out, cursor, f32::from(c.r) / 255.0);
                    write_f32_le(out, cursor + 4, f32::from(c.g) / 255.0);
                    write_f32_le(out, cursor + 8, f32::from(c.b) / 255.0);
                    write_f32_le(out, cursor + 12, f32::from(c.a) / 255.0);
                    cursor += 16;
                }
            }
        }
    }
    let total = align_up(cursor, 16);
    (total <= out.len()).then_some(total)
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

    let mut uniform_buf = [0u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES];
    let (wgsl_src, u_len, demultiply) = if preset.is_builtin() {
        let Some(src) = lower_preset(preset, ShaderLanguage::Wgsl) else {
            return false;
        };
        let Some(len) = pack_preset_wgsl_uniforms(
            preset,
            width as f32,
            height as f32,
            time_s,
            uniforms,
            &mut uniform_buf[..MAX_WGSL_PRESET_UNIFORM_BYTES],
        ) else {
            return false;
        };
        (src, len, false)
    } else if let Some(src) = custom_wgsl {
        let Some(len) =
            pack_custom_wgsl_uniforms(width as f32, height as f32, time_s, uniforms, &mut uniform_buf)
        else {
            return false;
        };
        (src, len, true)
    } else {
        return false;
    };

    let mut guard = gpu_mutex.lock().unwrap_or_else(|e| e.into_inner());
    guard.render(
        wgsl_src,
        &uniform_buf[..u_len],
        width,
        height,
        demultiply,
        out_rgba,
    )
}
