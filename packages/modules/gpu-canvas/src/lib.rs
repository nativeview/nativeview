//! Generic retained instanced 2D GPU canvas for **Native View Engine**.
//!
//! `nativeview-gpu-canvas` provides the renderer-agnostic scene graph, 64-byte `bytemuck` GPU
//! instance structs, portable WGSL SDF shaders, O(1) pan/zoom [`Camera2D`], deterministic CSR
//! [`SpatialGrid2D`] picking/culling, LOD helpers, and an on-demand R8/SDF [`GlyphAtlas`] with
//! greedy non-overlapping label placement — designed for 10k–100k interactive primitives at
//! 60–120 FPS with zero Skia dependency.
//!
//! Pair this crate with [`nativeview-gpu-canvas-wgpu`](https://docs.rs/nativeview-gpu-canvas-wgpu)
//! to render across Metal, Vulkan, D3D12, OpenGL ES, and WebGPU/WebGL2 inside
//! [`nativeview`](https://crates.io/crates/nativeview) apps.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Populate a retained [`GpuScene2D`], pan/zoom the O(1) camera without rebuilding geometry, and
//! hit-test primitives via the deterministic [`SpatialGrid2D`]:
//!
//! ```rust
//! use nativeview_gpu_canvas::{
//!     Camera2D, CircleInstance, ColorRgba32, GpuScene2D, LabelInstance, PrimitiveId,
//! };
//!
//! let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
//! let id = PrimitiveId(1);
//! scene.push_circle(CircleInstance::new(
//!     id,
//!     [0.0, 0.0],
//!     24.0,
//!     ColorRgba32::from_hex(0x4F8EF7, 1.0),
//!     ColorRgba32::WHITE,
//!     2.0,
//! ));
//! scene.push_label(LabelInstance::new(id, [0.0, 0.0], "Root", 14.0, ColorRgba32::WHITE));
//!
//! let geo_before = scene.geometry_generation();
//! scene.pan_by_screen([40.0, -20.0]);
//! assert_eq!(scene.geometry_generation(), geo_before); // O(1) camera-only update
//!
//! let hit = scene.pick_world([4.0, 4.0], 2.0).expect("circle hit");
//! assert_eq!(hit.id, id);
//! assert_eq!(scene.layout_labels(), 1);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `view` | Yes | Declarative [`GpuSurfaceModifier`] (`Modifier` impl) and [`gpu_surface_view`] helper over `nativeview-view` |
//! | `cosmic-text` | Yes | [`CosmicGlyphRasterizer`], [`FontSystemProvider`], [`install_shared_font_provider`], [`decode_swash_pixels`], and [`preferred_ui_mono_family`] |
//! | `graph-layout` | No | `bridge::graph_layout` one-pass uploader from `nativeview-graph-layout` `OverviewLayout` and `FocusLayout` |
//!
//! ## Modules & Key Types
//!
//! - [`scene`] — Retained [`GpuScene2D`] and frustum [`VisibleCounts`].
//! - [`camera`] — O(1) [`Camera2D`] and 32-byte [`CameraUniform`].
//! - [`primitives`] — 64-byte GPU structs ([`CircleInstance`], [`RoundedRectInstance`], [`EdgeInstance`]) and analytical 2D SDF math.
//! - [`spatial`] — Deterministic CSR [`SpatialGrid2D`] picking ([`PickHit`], [`PickRef`]) and frustum culling.
//! - [`lod`] — Screen-space [`LodPolicy`] and [`smoothstep`].
//! - [`atlas`] / [`font`] / [`labels`] — On-demand R8/SDF [`GlyphAtlas`], [`BuiltinSdfFont`], [`GlyphRasterizer`], and [`place_labels`].
//! - [`glyph_rasterizer`] — Optional `cosmic-text` system-font [`CosmicGlyphRasterizer`] and injectable [`FontSystemProvider`].
//! - [`surface`] / [`spec`] — Declarative [`GpuSurface`] (`nv.gpu_surface`) `NvTable`, dual-publishing [`GpuSurfaceFrameHub`], [`cpu_rgba_lease`], and Direct-FFI [`GpuSurfaceSpec`] (`NvModGpuSurfaceHostOps` / [`DirectGpuSurfaceClient`]).
//! - [`shaders`] — Portable WGSL shaders for circles, rounded rects, quadratic Bézier edges, and glyph labels.
//! - [`bridge`] — Domain-agnostic [`Scene2DTarget`] upload trait (and optional `graph-layout` bridge).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod atlas;
pub mod bridge;
pub mod camera;
pub mod font;
#[cfg(feature = "cosmic-text")]
pub mod glyph_rasterizer;
pub mod labels;
pub mod lod;
pub mod primitives;
pub mod scene;
pub mod shaders;
pub mod spatial;
pub mod spec;
pub mod surface;

pub use atlas::{GlyphAtlas, GlyphMetrics};
pub use bridge::Scene2DTarget;
pub use camera::{Camera2D, CameraUniform};
pub use font::{compute_sdf_r8, BuiltinSdfFont, GlyphRasterizer, RasterizedGlyph};
#[cfg(feature = "cosmic-text")]
pub use glyph_rasterizer::{
    decode_swash_pixels, install_shared_font_provider, preferred_ui_mono_family,
    shared_font_provider, CosmicGlyphRasterizer, FontSystemProvider, StandaloneFontProvider,
};
pub use labels::{
    place_labels, place_labels_with_rasterizer, GlyphQuadInstance, LabelAnchor, LabelIndex,
    LabelInstance, LabelPlacementConfig, PlacedLabel,
};
pub use lod::{smoothstep, LodPolicy};
pub use primitives::{
    dist_to_quad_bezier, dist_to_segment, quad_bezier_eval, sdf_circle, sdf_rounded_rect, Aabb2D,
    CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId, PrimitiveKind, RoundedRectInstance,
};
pub use scene::{GpuScene2D, VisibleCounts};
pub use spatial::{PickHit, PickRef, SpatialGrid2D};
pub use spec::{
    box_gpu_surface_host_ops, register_gpu_surface_wire_bridge, CpuFrameDescriptor,
    DirectGpuSurfaceClient, GpuFrameDescriptor, GpuSurfaceBackend, GpuSurfaceBackingKind,
    GpuSurfaceCapabilities, GpuSurfaceContract, GpuSurfacePixelFormat, GpuSurfaceProvider,
    GpuSurfaceService, NvModGpuSurfaceHostOps, NV_MOD_GPU_SURFACE_SCHEMA_HASH,
    NV_MOD_GPU_SURFACE_SERVICE_ID,
};
pub use surface::{
    cpu_rgba_lease, gpu_surface_texture_id, GpuSurface, GpuSurfaceFrameHub, GpuSurfaceValue,
    CPU_FRAME_DESCRIPTOR_REPR_C_LEN, GPU_FRAME_DESCRIPTOR_REPR_C_LEN,
    GPU_SURFACE_CAPABILITIES_REPR_C_LEN, GPU_SURFACE_TEXTURE_TAG,
};
#[cfg(feature = "view")]
pub use surface::{gpu_surface_view, GpuSurfaceModifier};
