//! Retained instanced 2D GPU canvas for **Native View Engine**: anti-aliased SDF primitives
//! ([`CircleInstance`], [`RoundedRectInstance`], [`EdgeInstance`]), O(1) pan/zoom [`Camera2D`],
//! deterministic CSR [`SpatialGrid2D`] picking and frustum culling, [`LodPolicy`], on-demand
//! R8/SDF [`GlyphAtlas`] with non-overlapping label placement, and declarative [`GpuSurface`]
//! external-texture publishing via [`GpuSurfaceFrameHub`].
//!
//! Full guides live in `packages/modules/gpu-canvas/docs/` (getting started, `wgpu` surfaces and
//! lifecycle, and headless testing / platform leaves). Pair this crate with
//! [`nativeview-gpu-canvas-wgpu`](https://docs.rs/nativeview-gpu-canvas-wgpu) for hardware
//! rendering and `nativeview-gpu-canvas-skia` or `nativeview-gpu-canvas-web` for host compositing.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_gpu_canvas::{
//!     Camera2D, CircleInstance, ColorRgba32, GpuScene2D, LabelInstance, PrimitiveId,
//! };
//!
//! fn main() -> Result<(), String> {
//!     let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
//!     let id = PrimitiveId(1);
//!     scene.push_circle(CircleInstance::new(
//!         id,
//!         [0.0, 0.0],
//!         24.0,
//!         ColorRgba32::from_hex(0x4F8EF7, 1.0),
//!         ColorRgba32::WHITE,
//!         2.0,
//!     ));
//!     scene.push_label(LabelInstance::new(id, [0.0, 0.0], "Root", 14.0, ColorRgba32::WHITE));
//!
//!     let geo_before = scene.geometry_generation();
//!     scene.pan_by_screen([40.0, -20.0]);
//!     assert_eq!(scene.geometry_generation(), geo_before); // O(1) camera-only update
//!
//!     let hit = scene
//!         .pick_world([4.0, 4.0], 2.0)
//!         .ok_or_else(|| "expected circle hit".to_owned())?;
//!     assert_eq!(hit.id, id);
//!     assert_eq!(scene.layout_labels(), 1);
//!     Ok(())
//! }
//! ```
//!
//! ## Platform Summary
//!
//! - **Pure Rust core** (`nativeview-gpu-canvas`): runs on every target including `wasm32` and headless CI.
//! - **Hardware renderer** (`nativeview-gpu-canvas-wgpu`): up to 4 instanced SDF draw calls per frame across Metal, Vulkan, D3D12, GLES, and WebGPU/WebGL2, with optional zero-copy pools (`IOSurface`, Linux Vulkan DMA-BUF, Windows DX12 shared NT handles).
//! - **Host leaves**: Skia (`CVMetalTextureCache` / CPU), Apple AppKit/UIKit (`CALayer.contents`), Windows D3D11/D2D1, Linux GTK4 (`GdkDmabufTextureBuilder` on GTK 4.14+ / CPU), Qt6 (CPU), Android Views & Jetpack Compose (`AHardwareBuffer` API 29+ / `Bitmap`), and Web (`Canvas2D` CPU).
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `view` | Yes | Declarative [`GpuSurfaceModifier`] and [`gpu_surface_view`] over `nativeview-view` |
//! | `cosmic-text` | Yes | [`CosmicGlyphRasterizer`], [`FontSystemProvider`], [`install_shared_font_provider`], [`decode_swash_pixels`], and [`preferred_ui_mono_family`] |
//! | `graph-layout` | No | `bridge::graph_layout` uploaders from `nativeview-graph-layout` |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod atlas;
pub mod bridge;
pub mod camera;
/// Opt-in runtime `nv.gpu_canvas` DevTools plugin and draw/pass telemetry recorder (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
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
pub use bridge::{curved_control, Scene2DTarget};
pub use camera::{Camera2D, CameraUniform};
#[cfg(feature = "devtools")]
pub use devtools::{
    gpu_canvas_devtools_plugin, inspect_gpu_surface_node, inspect_gpu_surface_nodes,
    GpuCanvasDevToolsPlugin, GpuCanvasDevToolsRecorder, GpuCanvasPassEvent, GpuCanvasSurfaceStats,
    GpuCanvasTelemetrySnapshot, GpuSurfaceNodeInfo, GPU_CANVAS_LOG_CAPACITY, GPU_CANVAS_PLUGIN_ID,
};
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
    cpu_rgba_lease, gpu_surface_texture_id, GpuSurface, GpuSurfaceFrameHub, GpuSurfaceId,
    GpuSurfaceValue, CPU_FRAME_DESCRIPTOR_REPR_C_LEN, GPU_FRAME_DESCRIPTOR_REPR_C_LEN,
    GPU_SURFACE_CAPABILITIES_REPR_C_LEN, GPU_SURFACE_TEXTURE_TAG,
};
#[cfg(feature = "view")]
pub use surface::{gpu_surface_view, GpuSurfaceModifier};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/surfaces-and-rendering.mdx")]
    mod surfaces_and_rendering {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
