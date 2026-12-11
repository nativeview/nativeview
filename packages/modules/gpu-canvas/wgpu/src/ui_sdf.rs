//! Single-draw-call `wgpu` instanced SDF UI renderer ([`UiSdfRenderer`]) consuming
//! [`nativeview_compositor::SdfQuadInstance`] batches from [`nativeview_compositor::SdfBatchSink`].
//!
//! All rounded cards, bordered pills, clipped children (via per-instance `clip_rect`), translucent
//! overlays, and analytical Gaussian rounded-rectangle drop shadows render in **at most 1 instanced
//! draw call per frame** (`pass.draw(0..6, 0..count)`).

use core::mem::size_of;

use nativeview_compositor::SdfQuadInstance;
use wgpu::util::DeviceExt as _;

use crate::{
    GrowBuffer, RendererConfig, create_instanced_pipeline_with_blend, instance_vertex_layout,
};

/// 16-byte uniform describing the logical UI viewport and display scale factor.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiViewportUniform {
    /// Viewport width in logical pixels.
    pub width: f32,
    /// Viewport height in logical pixels.
    pub height: f32,
    /// Physical-to-logical scale factor (e.g. `1.0`, `2.0`).
    pub scale: f32,
    /// Padding for 16-byte uniform alignment.
    pub _pad: f32,
}

const _: () = assert!(size_of::<UiViewportUniform>() == 16);

impl Default for UiViewportUniform {
    fn default() -> Self {
        Self::new(1.0, 1.0, 1.0)
    }
}

impl UiViewportUniform {
    /// Creates a [`UiViewportUniform`] with sanitized positive dimensions and scale.
    #[must_use]
    pub fn new(width: f32, height: f32, scale: f32) -> Self {
        Self {
            width: if width.is_finite() && width > 0.0 {
                width
            } else {
                1.0
            },
            height: if height.is_finite() && height > 0.0 {
                height
            } else {
                1.0
            },
            scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            _pad: 0.0,
        }
    }
}

/// Statistics returned by [`UiSdfRenderer::sync`] and [`UiSdfRenderer::render`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiSdfStats {
    /// Number of [`SdfQuadInstance`] quads queued for draw.
    pub instance_count: u32,
    /// Number of instanced GPU draw calls recorded (`0` when empty, `1` otherwise).
    pub draw_calls: u32,
    /// Number of instance-buffer bytes uploaded in [`UiSdfRenderer::sync`].
    pub uploaded_bytes: u64,
}

/// Portable WGSL instanced SDF UI shader supporting per-corner radii, inner borders, per-instance
/// `clip_rect` clipping, and analytical Gaussian rounded-rectangle drop shadows in 1 draw call.
pub const UI_SDF_WGSL: &str = r#"
struct ViewportUniform {
    width: f32,
    height: f32,
    scale: f32,
    _pad: f32,
};

@group(0) @binding(0)
var<uniform> u_vp: ViewportUniform;

struct QuadIn {
    @location(0) bounds: vec4<f32>,
    @location(1) clip_rect: vec4<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) fill_rgba: vec4<f32>,
    @location(4) border_rgba: vec4<f32>,
    @location(5) params: vec4<f32>,
};

struct QuadOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec2<f32>,
    @location(1) bounds: vec4<f32>,
    @location(2) clip_rect: vec4<f32>,
    @location(3) radii: vec4<f32>,
    @location(4) fill_rgba: vec4<f32>,
    @location(5) border_rgba: vec4<f32>,
    @location(6) params: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: QuadIn) -> QuadOut {
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let uv = uvs[vid];
    let inv_scale = 1.0 / max(u_vp.scale, 0.25);
    let aa_margin = 1.5 * inv_scale;
    let shadow_blur = max(inst.params.y, 0.0);
    let is_shadow = inst.params.z >= 0.5;
    let shadow_sigma = select(0.0, max(shadow_blur * 0.5, 0.5), shadow_blur > 0.001);
    let margin = select(aa_margin, 3.0 * shadow_sigma + aa_margin, is_shadow);

    let q_min = max(inst.bounds.xy - vec2<f32>(margin), inst.clip_rect.xy);
    let q_max = min(inst.bounds.xy + inst.bounds.zw + vec2<f32>(margin), inst.clip_rect.zw);

    var out: QuadOut;
    out.bounds = inst.bounds;
    out.clip_rect = inst.clip_rect;
    out.radii = inst.radii;
    out.fill_rgba = inst.fill_rgba;
    out.border_rgba = inst.border_rgba;
    out.params = inst.params;

    if (inst.bounds.z <= 0.0 || inst.bounds.w <= 0.0 || q_max.x <= q_min.x || q_max.y <= q_min.y) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.world_pos = vec2<f32>(0.0, 0.0);
        return out;
    }

    let world = mix(q_min, q_max, uv);
    let ndc_x = (world.x / max(u_vp.width, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (world.y / max(u_vp.height, 1.0)) * 2.0;

    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.world_pos = world;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>) -> f32 {
    let rx = select(r.xw, r.yz, p.x >= 0.0);
    let rad = clamp(select(rx.x, rx.y, p.y >= 0.0), 0.0, min(b.x, b.y));
    let q = abs(p) - b + vec2<f32>(rad, rad);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - rad;
}

fn approx_erf(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let t2 = t * t;
    return s - s / (t2 * t2);
}

@fragment
fn fs_main(in: QuadOut) -> @location(0) vec4<f32> {
    if (in.world_pos.x < in.clip_rect.x || in.world_pos.x > in.clip_rect.z ||
        in.world_pos.y < in.clip_rect.y || in.world_pos.y > in.clip_rect.w) {
        discard;
    }

    let half_size = 0.5 * in.bounds.zw;
    let center = in.bounds.xy + half_size;
    let p = in.world_pos - center;
    let d = sd_rounded_box(p, half_size, in.radii);
    let half_aa = 0.5 / max(u_vp.scale, 0.25);

    if (in.params.z >= 0.5) {
        let blur = max(in.params.y, 0.0);
        var cov: f32;
        if (blur <= 0.001) {
            cov = 1.0 - smoothstep(-half_aa, half_aa, d);
        } else {
            let sigma = max(blur * 0.5, 0.5);
            cov = 0.5 - 0.5 * approx_erf(d / (sigma * 1.41421356));
        }
        let a = in.fill_rgba.a * cov;
        if (a <= 0.001) {
            discard;
        }
        return vec4<f32>(in.fill_rgba.rgb * a, a);
    }

    let outer_cov = 1.0 - smoothstep(-half_aa, half_aa, d);
    var col_a = in.fill_rgba.a;
    var col_rgb = in.fill_rgba.rgb * col_a;

    let border_w = in.params.x;
    if (border_w > 0.0 && in.border_rgba.a > 0.0) {
        let inner_cov = smoothstep(-half_aa, half_aa, d + border_w);
        let border_a = in.border_rgba.a * inner_cov;
        col_rgb = in.border_rgba.rgb * border_a + col_rgb * (1.0 - border_a);
        col_a = border_a + col_a * (1.0 - border_a);
    }

    col_rgb = col_rgb * outer_cov;
    col_a = col_a * outer_cov;

    if (col_a <= 0.001) {
        discard;
    }
    return vec4<f32>(col_rgb, col_a);
}
"#;

/// Single-draw-call `wgpu` instanced SDF UI renderer with a retained grow-only GPU instance buffer.
pub struct UiSdfRenderer {
    viewport_buf: wgpu::Buffer,
    viewport_bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    instances: GrowBuffer,
}

impl UiSdfRenderer {
    /// Compiles the [`UI_SDF_WGSL`] instanced pipeline and allocates the 16-byte viewport uniform
    /// and initial retained instance vertex buffer.
    #[must_use]
    pub fn new(device: &wgpu::Device, config: RendererConfig) -> Self {
        let viewport_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nv_ui_sdf_viewport"),
            contents: bytemuck::bytes_of(&UiViewportUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv_ui_sdf_viewport_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<UiViewportUniform>() as u64),
                },
                count: None,
            }],
        });

        let viewport_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv_ui_sdf_viewport_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nv_ui_sdf_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = create_instanced_pipeline_with_blend(
            device,
            &pipeline_layout,
            "nv_ui_sdf_pipeline",
            UI_SDF_WGSL,
            sdf_quad_vertex_layout(),
            config,
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );

        Self {
            viewport_buf,
            viewport_bind_group,
            pipeline,
            instances: GrowBuffer::new(device, "nv_ui_sdf_instances_vb", 96 * 64),
        }
    }

    /// Uploads the 16-byte viewport uniform and the contiguous `&[SdfQuadInstance]` batch into
    /// the retained grow-only GPU vertex buffer.
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: UiViewportUniform,
        instances: &[SdfQuadInstance],
    ) -> UiSdfStats {
        let sanitized = UiViewportUniform::new(viewport.width, viewport.height, viewport.scale);
        queue.write_buffer(&self.viewport_buf, 0, bytemuck::bytes_of(&sanitized));
        self.instances
            .upload(device, queue, "nv_ui_sdf_instances_vb", instances);
        let count = self.instances.count;
        UiSdfStats {
            instance_count: count,
            draw_calls: u32::from(count > 0),
            uploaded_bytes: (count as u64) * (size_of::<SdfQuadInstance>() as u64),
        }
    }

    /// Records at most **1** instanced draw call (`pass.draw(0..6, 0..count)`) into `pass`.
    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> UiSdfStats {
        if self.instances.count == 0 {
            return UiSdfStats::default();
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.viewport_bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.buf.slice(..));
        pass.draw(0..6, 0..self.instances.count);
        UiSdfStats {
            instance_count: self.instances.count,
            draw_calls: 1,
            uploaded_bytes: 0,
        }
    }
}

fn sdf_quad_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x4,
        5 => Float32x4,
    ];
    instance_vertex_layout(
        size_of::<SdfQuadInstance>() as wgpu::BufferAddress,
        &ATTRS,
    )
}
