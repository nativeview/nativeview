//! `wgpu`-powered instanced 2D SDF renderer ([`GpuCanvasRenderer`]) for **Native View Engine**.
//!
//! `nativeview-gpu-canvas-wgpu` is the hardware GPU backend leaf for
//! [`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas), rendering anti-aliased
//! quadratic Bezier edges, rounded rectangles, circles, and SDF/bitmap glyph labels in at most
//! **4 instanced draw calls per frame** across Metal, Vulkan, D3D12, OpenGL ES, and WebGPU/WebGL2.
//!
//! Retained grow-only GPU vertex buffers upload only when `scene.geometry_generation()` or
//! `scene.glyphs_generation()` changes, making pure pan/zoom camera frames an O(1) 32-byte uniform
//! write with zero geometry uploads.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Configure [`RendererConfig`] for your swapchain/surface texture format, synchronize a
//! [`GpuScene2D`], and record draw calls into any `wgpu::RenderPass`:
//!
//! ```rust
//! use nativeview_gpu_canvas_wgpu::{RenderStats, RendererConfig};
//!
//! let config = RendererConfig::new(wgpu::TextureFormat::Bgra8UnormSrgb);
//! assert_eq!(config.target_format, wgpu::TextureFormat::Bgra8UnormSrgb);
//! assert_eq!(config.sample_count, 1);
//! assert_eq!(RenderStats::default().circle_count, 0);
//! ```
//!
//! ```rust,no_run
//! # fn draw<'a>(
//! #     renderer: &'a mut nativeview_gpu_canvas_wgpu::GpuCanvasRenderer,
//! #     device: &wgpu::Device,
//! #     queue: &wgpu::Queue,
//! #     pass: &mut wgpu::RenderPass<'a>,
//! #     scene: &nativeview_gpu_canvas::scene::GpuScene2D,
//! # ) {
//! let stats = renderer.sync(device, queue, scene);
//! renderer.render(pass);
//! # let _ = stats;
//! # }
//! ```
//!
//! ## Key Types
//!
//! - [`GpuCanvasRenderer`] — Retained 4-pipeline instanced SDF renderer (`edges` → `rects` → `circles` → `labels`).
//! - [`RendererConfig`] — Surface texture format and MSAA sample count configuration.
//! - [`RenderStats`] — Per-frame instance counts and upload flags returned by [`GpuCanvasRenderer::sync`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(all(feature = "iosurface", target_os = "macos"))]
pub mod metal_iosurface;
#[cfg(all(feature = "iosurface", target_os = "macos"))]
pub use metal_iosurface::MetalIoSurfaceTarget;

use core::mem::size_of;

use wgpu::util::DeviceExt as _;

use nativeview_gpu_canvas::atlas::GlyphAtlas;
use nativeview_gpu_canvas::camera::CameraUniform;
use nativeview_gpu_canvas::labels::GlyphQuadInstance;
use nativeview_gpu_canvas::primitives::{CircleInstance, EdgeInstance, RoundedRectInstance};
use nativeview_gpu_canvas::scene::GpuScene2D;
use nativeview_gpu_canvas::shaders::{CIRCLES_WGSL, EDGES_WGSL, LABELS_WGSL, ROUNDED_RECTS_WGSL};

/// Configuration for creating a [`GpuCanvasRenderer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererConfig {
    /// Color attachment pixel format of the target `wgpu::RenderPass`.
    pub target_format: wgpu::TextureFormat,
    /// Multisample anti-aliasing sample count (`1` for single-sampled SDF rendering).
    pub sample_count: u32,
}

impl RendererConfig {
    /// Creates a single-sampled (`sample_count = 1`) config for `target_format`.
    #[must_use]
    pub const fn new(target_format: wgpu::TextureFormat) -> Self {
        Self {
            target_format,
            sample_count: 1,
        }
    }
}

/// Statistics returned by [`GpuCanvasRenderer::sync`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Number of instanced SDF circles queued for draw.
    pub circle_count: u32,
    /// Number of instanced SDF rounded rectangles queued for draw.
    pub rect_count: u32,
    /// Number of instanced quadratic Bezier edges queued for draw.
    pub edge_count: u32,
    /// Number of instanced glyph quads queued for draw.
    pub glyph_count: u32,
    /// `true` iff retained GPU circle/rect/edge instance buffers were re-uploaded this frame;
    /// `false` on pure pan/zoom frames where only the 32-byte camera uniform updated.
    pub geometry_uploaded: bool,
    /// `true` iff the instanced glyph quad buffer was re-uploaded this frame.
    pub glyphs_uploaded: bool,
    /// `true` iff the R8/SDF glyph atlas texture was uploaded this frame.
    pub atlas_uploaded: bool,
}

struct GrowBuffer {
    buf: wgpu::Buffer,
    capacity_bytes: u64,
    count: u32,
}

impl GrowBuffer {
    fn new(device: &wgpu::Device, label: &str, min_bytes: u64) -> Self {
        let cap = min_bytes.max(64);
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: cap,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buf,
            capacity_bytes: cap,
            count: 0,
        }
    }

    fn upload<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        items: &[T],
    ) {
        self.count = items.len().min(u32::MAX as usize) as u32;
        if items.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(items);
        let needed = bytes.len() as u64;
        if needed > self.capacity_bytes {
            let next_cap = needed.next_power_of_two().max(64);
            self.buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: next_cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.capacity_bytes = next_cap;
        }
        queue.write_buffer(&self.buf, 0, bytes);
    }
}

/// Retained instanced 2D GPU renderer over `wgpu`.
///
/// Draws edges -> rounded rectangles -> circles -> SDF/bitmap glyph labels in at most 4 instanced
/// draw calls per frame.
pub struct GpuCanvasRenderer {
    camera_buf: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    atlas_bgl: wgpu::BindGroupLayout,
    atlas_sampler: wgpu::Sampler,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    atlas_dims: (u32, u32),
    circles_pipeline: wgpu::RenderPipeline,
    rects_pipeline: wgpu::RenderPipeline,
    edges_pipeline: wgpu::RenderPipeline,
    labels_pipeline: wgpu::RenderPipeline,
    circles: GrowBuffer,
    rects: GrowBuffer,
    edges: GrowBuffer,
    glyphs: GrowBuffer,
    uploaded_geometry_gen: Option<u64>,
    uploaded_glyphs_gen: Option<u64>,
    uploaded_atlas_gen: Option<u64>,
}

impl GpuCanvasRenderer {
    /// Compiles all three instanced SDF pipelines and allocates the camera uniform buffer.
    #[must_use]
    pub fn new(device: &wgpu::Device, config: RendererConfig) -> Self {
        let camera_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nv_gpu_canvas_camera"),
            contents: bytemuck::bytes_of(&CameraUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv_gpu_canvas_camera_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<CameraUniform>() as u64),
                },
                count: None,
            }],
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv_gpu_canvas_camera_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });

        let atlas_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv_gpu_canvas_atlas_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nv_gpu_canvas_atlas_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let init_dims = (64u32, 64u32);
        let (atlas_texture, atlas_bind_group) =
            create_atlas_texture_and_bg(device, &atlas_bgl, &atlas_sampler, init_dims);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nv_gpu_canvas_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let labels_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("nv_gpu_canvas_labels_pipeline_layout"),
                bind_group_layouts: &[Some(&bind_group_layout), Some(&atlas_bgl)],
                immediate_size: 0,
            });

        let circles_pipeline = create_instanced_pipeline(
            device,
            &pipeline_layout,
            "nv_gpu_canvas_circles",
            CIRCLES_WGSL,
            circle_vertex_layout(),
            config,
        );
        let rects_pipeline = create_instanced_pipeline(
            device,
            &pipeline_layout,
            "nv_gpu_canvas_rects",
            ROUNDED_RECTS_WGSL,
            rect_vertex_layout(),
            config,
        );
        let edges_pipeline = create_instanced_pipeline(
            device,
            &pipeline_layout,
            "nv_gpu_canvas_edges",
            EDGES_WGSL,
            edge_vertex_layout(),
            config,
        );
        let labels_pipeline = create_instanced_pipeline(
            device,
            &labels_pipeline_layout,
            "nv_gpu_canvas_labels",
            LABELS_WGSL,
            glyph_vertex_layout(),
            config,
        );

        Self {
            camera_buf,
            camera_bind_group,
            atlas_bgl,
            atlas_sampler,
            atlas_texture,
            atlas_bind_group,
            atlas_dims: init_dims,
            circles_pipeline,
            rects_pipeline,
            edges_pipeline,
            labels_pipeline,
            circles: GrowBuffer::new(device, "nv_gpu_canvas_circles_vb", 64),
            rects: GrowBuffer::new(device, "nv_gpu_canvas_rects_vb", 64),
            edges: GrowBuffer::new(device, "nv_gpu_canvas_edges_vb", 64),
            glyphs: GrowBuffer::new(device, "nv_gpu_canvas_glyphs_vb", 64),
            uploaded_geometry_gen: None,
            uploaded_glyphs_gen: None,
            uploaded_atlas_gen: None,
        }
    }

    /// Invalidates cached generation trackers so the next [`Self::sync`] unconditionally
    /// re-uploads geometry, glyphs, and atlas buffers (e.g. when switching [`GpuScene2D`] instances).
    pub fn invalidate(&mut self) {
        self.uploaded_geometry_gen = None;
        self.uploaded_glyphs_gen = None;
        self.uploaded_atlas_gen = None;
    }

    /// Synchronizes the GPU camera uniform (O(1)) and uploads instance buffers ONLY if
    /// `scene.geometry_generation()` changed since the last sync.
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &GpuScene2D,
    ) -> RenderStats {
        let uniform = scene.camera().to_uniform();
        queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&uniform));

        let mut geometry_uploaded = false;
        let geo_gen = scene.geometry_generation();
        if self.uploaded_geometry_gen != Some(geo_gen) {
            self.circles
                .upload(device, queue, "nv_gpu_canvas_circles_vb", scene.circles());
            self.rects
                .upload(device, queue, "nv_gpu_canvas_rects_vb", scene.rects());
            self.edges
                .upload(device, queue, "nv_gpu_canvas_edges_vb", scene.edges());
            self.uploaded_geometry_gen = Some(geo_gen);
            geometry_uploaded = true;
        }

        let mut glyphs_uploaded = false;
        let glyphs_gen = scene.glyphs_generation();
        if self.uploaded_glyphs_gen != Some(glyphs_gen) {
            self.glyphs
                .upload(device, queue, "nv_gpu_canvas_glyphs_vb", scene.glyph_quads());
            self.uploaded_glyphs_gen = Some(glyphs_gen);
            glyphs_uploaded = true;
        }

        let mut atlas_uploaded = false;
        let atlas = scene.atlas();
        if !scene.glyph_quads().is_empty() && self.uploaded_atlas_gen != Some(atlas.generation()) {
            self.upload_atlas(device, queue, atlas);
            self.uploaded_atlas_gen = Some(atlas.generation());
            atlas_uploaded = true;
        }

        RenderStats {
            circle_count: self.circles.count,
            rect_count: self.rects.count,
            edge_count: self.edges.count,
            glyph_count: self.glyphs.count,
            geometry_uploaded,
            glyphs_uploaded,
            atlas_uploaded,
        }
    }

    fn upload_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: &GlyphAtlas) {
        let dims = (atlas.width(), atlas.height());
        if dims != self.atlas_dims {
            let (tex, bg) =
                create_atlas_texture_and_bg(device, &self.atlas_bgl, &self.atlas_sampler, dims);
            self.atlas_texture = tex;
            self.atlas_bind_group = bg;
            self.atlas_dims = dims;
        }
        queue.write_texture(
            self.atlas_texture.as_image_copy(),
            atlas.pixels(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(atlas.width()),
                rows_per_image: Some(atlas.height()),
            },
            wgpu::Extent3d {
                width: atlas.width(),
                height: atlas.height(),
                depth_or_array_layers: 1,
            },
        );
    }

    /// Records the retained instanced draw calls (edges -> rounded rects -> circles -> labels)
    /// into `pass`.
    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_bind_group(0, &self.camera_bind_group, &[]);

        if self.edges.count > 0 {
            pass.set_pipeline(&self.edges_pipeline);
            pass.set_vertex_buffer(0, self.edges.buf.slice(..));
            pass.draw(0..6, 0..self.edges.count);
        }
        if self.rects.count > 0 {
            pass.set_pipeline(&self.rects_pipeline);
            pass.set_vertex_buffer(0, self.rects.buf.slice(..));
            pass.draw(0..6, 0..self.rects.count);
        }
        if self.circles.count > 0 {
            pass.set_pipeline(&self.circles_pipeline);
            pass.set_vertex_buffer(0, self.circles.buf.slice(..));
            pass.draw(0..6, 0..self.circles.count);
        }
        if self.glyphs.count > 0 {
            pass.set_pipeline(&self.labels_pipeline);
            pass.set_bind_group(1, &self.atlas_bind_group, &[]);
            pass.set_vertex_buffer(0, self.glyphs.buf.slice(..));
            pass.draw(0..6, 0..self.glyphs.count);
        }
    }
}

fn create_instanced_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    label: &str,
    wgsl: &str,
    vertex_layout: wgpu::VertexBufferLayout<'static>,
    config: RendererConfig,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(vertex_layout)],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: config.target_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: config.sample_count.max(1),
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

fn circle_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 48,
            shader_location: 3,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<CircleInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}

fn rect_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 16,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 48,
            shader_location: 3,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<RoundedRectInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}

fn edge_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 48,
            shader_location: 3,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<EdgeInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}

fn create_atlas_texture_and_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    dims: (u32, u32),
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nv_gpu_canvas_glyph_atlas"),
        size: wgpu::Extent3d {
            width: dims.0.max(1),
            height: dims.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nv_gpu_canvas_atlas_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    (texture, bg)
}

fn glyph_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 48,
            shader_location: 3,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<GlyphQuadInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}
