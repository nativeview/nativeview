//! Generic retained instanced 2D GPU canvas over `wgpu` (`packages/modules/gpu-canvas`).
//!
//! Designed for 10k–100k interactive 2D primitives at 60–120 fps across Metal, Vulkan, D3D12,
//! Android, and WebGPU/WebGL2 with zero Skia dependency:
//! - [`Camera2D`] / [`CameraUniform`]: O(1) pan/zoom uniform buffer with zero CPU geometry replay.
//! - [`CircleInstance`], [`RoundedRectInstance`], [`EdgeInstance`]: 64-byte `bytemuck` GPU
//!   primitives rendered via anti-aliased SDF WGSL shaders.
//! - [`SpatialGrid2D`]: pure-Rust deterministic CSR spatial hash grid for hover/click picking and
//!   viewport frustum culling.
//! - [`LodPolicy`]: screen-space pixel thresholds and edge-bundle zoom helpers.
//! - [`GpuCanvasRenderer`] (`feature = "wgpu-renderer"`): 3-draw-call retained `wgpu` renderer.
//! - [`bridge::graph_layout`] (`feature = "graph-layout"`): one-pass uploader from
//!   `nativeview-graph-layout` `OverviewLayout` / `FocusLayout` into [`GpuScene2D`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod bridge;
pub mod camera;
pub mod lod;
pub mod primitives;
#[cfg(feature = "wgpu-renderer")]
pub mod renderer;
pub mod scene;
pub mod shaders;
pub mod spatial;

pub use bridge::Scene2DTarget;
pub use camera::{Camera2D, CameraUniform};
pub use lod::{smoothstep, LodPolicy};
pub use primitives::{
    dist_to_quad_bezier, dist_to_segment, quad_bezier_eval, sdf_circle, sdf_rounded_rect, Aabb2D,
    CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId, PrimitiveKind, RoundedRectInstance,
};
#[cfg(feature = "wgpu-renderer")]
pub use renderer::{GpuCanvasRenderer, RenderStats, RendererConfig};
pub use scene::{GpuScene2D, VisibleCounts};
pub use spatial::{PickHit, PickRef, SpatialGrid2D};
