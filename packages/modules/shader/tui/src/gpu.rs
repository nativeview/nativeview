//! Optional headless offscreen `wgpu` fragment shader evaluator for `nativeview-shader-tui`.
//!
//! Shares one lazy `wgpu::Device` / `wgpu::Queue` per process with device-loss / uncaptured-error
//! callbacks and per-frame validation/OOM/internal error scopes so GPU failures never panic the
//! terminal process and fall back cleanly to deterministic CPU evaluation.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::NvParamOverride;
use nativeview_backend_tui::{block_on, unpremultiply_rgba_in_place};
use nativeview_shader::{
    lower_preset, pack_preset_wgsl_uniforms_with_overrides, resolve_uniform_for_kind, sanitize_f32,
    ShaderLanguage, ShaderPreset, ShaderUniformKind, ShaderUniformValue, ShaderUniformsView,
    UniformNameHash, MAX_WGSL_PRESET_UNIFORM_BYTES,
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
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() }],
        });

        Some(Self {
            device, queue, dead, max_texture_dim, max_buffer_size, pipeline_layout,
            vert_module, uniform_buf, bind_group, pipelines: HashMap::new(), target: None,
        })
    }

    #[inline]
    fn is_alive(&self) -> bool {
        !self.dead.load(Ordering::Acquire)
    }

    fn with_error_scopes<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let val = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let int = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let out = f();
        let ok = block_on(int.pop()).is_none()
            && block_on(oom.pop()).is_none()
            && block_on(val.pop()).is_none();
        ok.then_some(out)
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 || width > self.max_texture_dim || height > self.max_texture_dim {
            return false;
        }
        let Some(row_raw) = width.checked_mul(4) else { return false };
        let bytes_per_row = row_raw.div_ceil(256).saturating_mul(256);
        let buf_size = u64::from(bytes_per_row).saturating_mul(u64::from(height));
        if buf_size == 0 || buf_size > self.max_buffer_size {
            return false;
        }
        if self.target.as_ref().is_none_or(|t| t.width != width || t.height != height) {
            self.target = self.with_error_scopes(|| {
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("nv_shader_tui_rt"),
                    size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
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
                CachedTarget { width, height, bytes_per_row, texture, view, readback }
            });
        }
        self.target.is_some()
    }

    fn get_or_build_pipeline(&mut self, wgsl_src: &str) -> Option<&wgpu::RenderPipeline> {
        if !self.pipelines.contains_key(wgsl_src) {
            let built = self.with_error_scopes(|| {
                let frag_module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("nv_shader_tui_frag"),
                    source: wgpu::ShaderSource::Wgsl(wgsl_src.into()),
                });
                self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                })
            });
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
        let Some(expected_len) = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4)) else {
            return false;
        };
        if out_rgba.len() < expected_len
            || uniform_bytes.len() > MAX_CUSTOM_WGSL_UNIFORM_BYTES
            || self.get_or_build_pipeline(wgsl_src).is_none()
            || !self.ensure_target(width, height)
        {
            return false;
        }
        let Some(pipeline) = self.pipelines.get(wgsl_src).and_then(|p| p.as_ref()) else { return false };
        let Some(target) = self.target.as_ref() else { return false };

        let submitted = self.with_error_scopes(|| {
            self.queue.write_buffer(&self.uniform_buf, 0, uniform_bytes);
            let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("nv_shader_tui_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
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
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
            self.queue.submit(Some(enc.finish()));
        });
        if submitted.is_none() || !self.is_alive() {
            self.target = None;
            return false;
        }
        let Some(target) = self.target.as_ref() else { return false };
        let slice = target.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(Ok(())) = rx.recv() else { return false };
        let Ok(mapped) = slice.get_mapped_range() else {
            target.readback.unmap();
            return false;
        };
        let (row_bytes, stride) = ((width as usize) * 4, target.bytes_per_row as usize);
        for y in 0..(height as usize) {
            out_rgba[y * row_bytes..(y + 1) * row_bytes]
                .copy_from_slice(&mapped[y * stride..y * stride + row_bytes]);
        }
        drop(mapped);
        target.readback.unmap();
        if demultiply_output {
            unpremultiply_rgba_in_place(&mut out_rgba[..expected_len]);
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

#[inline]
const fn wgsl_kind_layout(kind: ShaderUniformKind) -> (usize, usize) {
    match kind {
        ShaderUniformKind::Float | ShaderUniformKind::Int => (4, 4),
        ShaderUniformKind::Vec2 => (8, 8),
        ShaderUniformKind::Vec3 => (16, 12),
        ShaderUniformKind::Vec4 => (16, 16),
    }
}

#[inline]
const fn zero_uniform_for_kind(kind: ShaderUniformKind) -> ShaderUniformValue {
    match kind {
        ShaderUniformKind::Float => ShaderUniformValue::Float(0.0),
        ShaderUniformKind::Vec2 => ShaderUniformValue::Vec2([0.0; 2]),
        ShaderUniformKind::Vec3 => ShaderUniformValue::Vec3([0.0; 3]),
        ShaderUniformKind::Vec4 => ShaderUniformValue::Vec4([0.0; 4]),
        ShaderUniformKind::Int => ShaderUniformValue::Int(0),
    }
}

fn write_wgsl_value_at(out: &mut [u8], off: usize, value: ShaderUniformValue) -> bool {
    let (_, size) = wgsl_kind_layout(ShaderUniformKind::from_value(value));
    if off.saturating_add(size) > out.len() {
        return false;
    }
    match value {
        ShaderUniformValue::Float(v) => write_f32_le(out, off, v),
        ShaderUniformValue::Int(i) => out[off..off + 4].copy_from_slice(&i.to_le_bytes()),
        ShaderUniformValue::Vec2(v) => v.into_iter().enumerate().for_each(|(i, c)| write_f32_le(out, off + i * 4, c)),
        ShaderUniformValue::Vec3(v) => v.into_iter().enumerate().for_each(|(i, c)| write_f32_le(out, off + i * 4, c)),
        ShaderUniformValue::Vec4(v) => v.into_iter().enumerate().for_each(|(i, c)| write_f32_le(out, off + i * 4, c)),
        ShaderUniformValue::Color(c) => [c.r, c.g, c.b, c.a]
            .into_iter()
            .enumerate()
            .for_each(|(i, ch)| write_f32_le(out, off + i * 4, f32::from(ch) / 255.0)),
    }
    true
}

fn write_wgsl_value(
    out: &mut [u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES],
    cursor: &mut usize,
    value: ShaderUniformValue,
) -> bool {
    let (align, size) = wgsl_kind_layout(ShaderUniformKind::from_value(value));
    *cursor = align_up(*cursor, align);
    if !write_wgsl_value_at(out, *cursor, value) {
        return false;
    }
    *cursor += size;
    true
}

struct WgslLexer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> WgslLexer<'a> {
    #[inline]
    const fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn skip_ws_and_comments(&mut self) {
        let b = self.src.as_bytes();
        while self.pos < b.len() {
            if b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            } else if b.get(self.pos..self.pos + 2) == Some(b"//") {
                self.pos += 2;
                while self.pos < b.len() && b[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else if b.get(self.pos..self.pos + 2) == Some(b"/*") {
                self.pos += 2;
                let mut depth = 1usize;
                while self.pos < b.len() && depth > 0 {
                    if b.get(self.pos..self.pos + 2) == Some(b"/*") {
                        (depth, self.pos) = (depth + 1, self.pos + 2);
                    } else if b.get(self.pos..self.pos + 2) == Some(b"*/") {
                        (depth, self.pos) = (depth - 1, self.pos + 2);
                    } else {
                        self.pos += 1;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn next(&mut self) -> Option<&'a str> {
        self.skip_ws_and_comments();
        let b = self.src.as_bytes();
        let start = self.pos;
        let &first = b.get(start)?;
        if first.is_ascii_alphanumeric() || first == b'_' {
            self.pos += 1;
            while self.pos < b.len() && (b[self.pos].is_ascii_alphanumeric() || b[self.pos] == b'_') {
                self.pos += 1;
            }
        } else {
            self.pos += self.src[start..].chars().next()?.len_utf8();
        }
        Some(&self.src[start..self.pos])
    }

    fn parse_attr_u32(&mut self) -> Option<u32> {
        if self.next()? != "(" {
            return None;
        }
        let val = self.next()?.trim_end_matches(['u', 'i', 'U', 'I']).parse::<u32>().ok();
        let mut depth = 1usize;
        while depth > 0 {
            match self.next()? {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
        }
        val
    }

    fn skip_opt_parens(&mut self) {
        let saved = self.pos;
        if self.next() == Some("(") {
            self.pos = saved;
            let _ = self.parse_attr_u32();
        } else {
            self.pos = saved;
        }
    }
}

fn find_group0_binding0_uniform_struct(wgsl_src: &str) -> Option<&str> {
    let mut lex = WgslLexer::new(wgsl_src);
    let (mut group0, mut binding0) = (false, false);
    while let Some(tok) = lex.next() {
        match tok {
            "@" => match lex.next()? {
                "group" => group0 = lex.parse_attr_u32() == Some(0),
                "binding" => binding0 = lex.parse_attr_u32() == Some(0),
                _ => lex.skip_opt_parens(),
            },
            "var" if group0 && binding0 => {
                if lex.next() == Some("<") && lex.next() == Some("uniform") && lex.next() == Some(">")
                    && lex.next().is_some() && lex.next() == Some(":")
                {
                    return lex.next();
                }
                (group0, binding0) = (false, false);
            }
            "var" | ";" | "{" | "}" | "fn" | "struct" | "const" | "alias" | "override" | "let" => {
                (group0, binding0) = (false, false);
            }
            _ => {}
        }
    }
    None
}

fn parse_wgsl_field_kind(lex: &mut WgslLexer<'_>) -> Option<ShaderUniformKind> {
    match lex.next()? {
        "f32" => Some(ShaderUniformKind::Float),
        "i32" | "u32" => Some(ShaderUniformKind::Int),
        "vec2f" => Some(ShaderUniformKind::Vec2),
        "vec3f" => Some(ShaderUniformKind::Vec3),
        "vec4f" => Some(ShaderUniformKind::Vec4),
        vec @ ("vec2" | "vec3" | "vec4") => {
            if lex.next()? != "<" || lex.next()? != "f32" || lex.next()? != ">" {
                return None;
            }
            Some(match vec {
                "vec2" => ShaderUniformKind::Vec2,
                "vec3" => ShaderUniformKind::Vec3,
                _ => ShaderUniformKind::Vec4,
            })
        }
        _ => None,
    }
}

/// Reflects `@group(0) @binding(0) var<uniform>`'s WGSL struct in exact declaration order and
/// packs builtins plus typed user uniforms (`overrides -> uniforms -> 0`) with zero allocations.
fn pack_reflected_wgsl_struct(
    wgsl_src: &str,
    width: f32,
    height: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
    out: &mut [u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES],
) -> Option<usize> {
    let struct_name = find_group0_binding0_uniform_struct(wgsl_src)?;
    let mut lex = WgslLexer::new(wgsl_src);
    while !(lex.next()? == "struct" && lex.next()? == struct_name && lex.next()? == "{") {}
    out.fill(0);
    let (mut cursor, mut fields) = (0usize, 0usize);
    loop {
        let (mut attr_align, mut attr_size) = (1usize, 0usize);
        let Some(name) = (loop {
            match lex.next()? {
                "}" => break None,
                "@" => match lex.next()? {
                    "align" => attr_align = lex.parse_attr_u32()? as usize,
                    "size" => attr_size = lex.parse_attr_u32()? as usize,
                    _ => lex.skip_opt_parens(),
                },
                ident => break Some(ident),
            }
        }) else {
            break;
        };
        if lex.next()? != ":" {
            return None;
        }
        let kind = parse_wgsl_field_kind(&mut lex)?;
        let (nat_align, nat_size) = wgsl_kind_layout(kind);
        cursor = align_up(cursor, if attr_align.is_power_of_two() { nat_align.max(attr_align) } else { nat_align });
        let value = match (name, kind) {
            ("iResolution", ShaderUniformKind::Vec2) => ShaderUniformValue::Vec2([width, height]),
            ("iTime", ShaderUniformKind::Float) => ShaderUniformValue::Float(time_s),
            ("iScale", ShaderUniformKind::Float) => ShaderUniformValue::Float(1.0),
            _ => resolve_uniform_for_kind(overrides, uniforms, UniformNameHash::of(name), name, kind)
                .unwrap_or_else(|| zero_uniform_for_kind(kind)),
        };
        if !write_wgsl_value_at(out, cursor, value) {
            return None;
        }
        cursor = cursor.saturating_add(nat_size.max(attr_size));
        if cursor > out.len() {
            return None;
        }
        fields += 1;
        match lex.next()? {
            "," => {}
            "}" => break,
            _ => return None,
        }
    }
    let total = align_up(cursor, 16);
    (fields > 0 && total <= out.len()).then_some(total)
}

/// Packs `@group(0) @binding(0) var<uniform>` in exact WGSL struct declaration order (consulting
/// sorted per-node `overrides` first with strict kind matching, then `uniforms`, then `0`) with
/// zero heap allocations. Falls back to the canonical 16-byte header + `uniforms` view if the
/// WGSL struct uses an unsupported type or cannot be reflected.
pub(crate) fn pack_custom_wgsl_uniforms(
    wgsl_src: &str,
    width: f32,
    height: f32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
    out: &mut [u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES],
) -> Option<usize> {
    if let Some(total) = pack_reflected_wgsl_struct(wgsl_src, width, height, time_s, uniforms, overrides, out) {
        return Some(total);
    }
    out.fill(0);
    write_f32_le(out, 0, width);
    write_f32_le(out, 4, height);
    write_f32_le(out, 8, time_s);
    write_f32_le(out, 12, 1.0); // iScale = 1.0 per ShaderSource uniform contract
    let mut cursor = 16usize;
    if let Some(view) = uniforms {
        for entry in view.iter() {
            let kind = ShaderUniformKind::from_value(entry.value);
            let effective = resolve_uniform_for_kind(overrides, None, entry.name_hash, entry.name, kind)
                .unwrap_or(entry.value);
            if !write_wgsl_value(out, &mut cursor, effective) {
                return None;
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
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_shader_wgpu(
    preset: ShaderPreset,
    custom_wgsl: Option<&str>,
    width: u32,
    height: u32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
    out_rgba: &mut [u8],
) -> bool {
    let Some(gpu_mutex) = shared_gpu() else { return false };
    let mut uniform_buf = [0u8; MAX_CUSTOM_WGSL_UNIFORM_BYTES];
    let (wgsl_src, u_len, demultiply) = if preset.is_builtin() {
        let Some(src) = lower_preset(preset, ShaderLanguage::Wgsl) else { return false };
        let Some(len) = pack_preset_wgsl_uniforms_with_overrides(
            preset, width as f32, height as f32, time_s, uniforms, overrides,
            &mut uniform_buf[..MAX_WGSL_PRESET_UNIFORM_BYTES],
        ) else { return false };
        (src, len, false)
    } else if let Some(src) = custom_wgsl {
        let Some(len) = pack_custom_wgsl_uniforms(
            src, width as f32, height as f32, time_s, uniforms, overrides, &mut uniform_buf,
        ) else { return false };
        (src, len, true)
    } else {
        return false;
    };
    let mut guard = gpu_mutex.lock().unwrap_or_else(|e| e.into_inner());
    guard.render(wgsl_src, &uniform_buf[..u_len], width, height, demultiply, out_rgba)
}
