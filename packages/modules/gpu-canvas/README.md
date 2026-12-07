# `nativeview-gpu-canvas`

Opt-in generic retained instanced 2D GPU canvas capability (`packages/modules/gpu-canvas`) powered by `wgpu` (Metal on Apple, Vulkan/D3D12 on Windows/Linux, Vulkan on Android, WebGPU/WebGL2 on Web — zero Skia dependency).

## Key Features

- **Retained Instanced 2D Scene (`GpuScene2D`)**: typed `bytemuck`-compatible `#[repr(C)]` instance buffers (64 bytes each, 16-byte aligned for WebGL2/WebGPU parity, zero `serde_json`) supporting 10k–100k+ primitives at 60–120 fps:
  - Anti-aliased SDF **circles** (`CircleInstance`) with fill + stroke.
  - Anti-aliased SDF **rounded rectangles** (`RoundedRectInstance`) with fill + stroke.
  - Anti-aliased SDF **lines & quadratic Bézier edges** (`EdgeInstance`) with variable width + opacity for LOD edge bundling.
  - Anti-aliased SDF/bitmap **glyph labels** (`LabelInstance` / `GlyphQuadInstance` / `GlyphAtlas` / `LABELS_WGSL`) with greedy priority-ordered non-overlapping screen-space placement (`place_labels`), `LodPolicy::show_labels(zoom)` gating, pluggable `GlyphRasterizer`, and a built-in zero-dependency ASCII + Latin-1/German SDF font.
- **O(1) Camera Uniform (`Camera2D` / `CameraUniform`)**: pan and zoom update a single 32-byte uniform buffer with zero CPU geometry replay and zero GPU vertex/atlas buffer re-upload.
- **CPU Spatial Index & Culling (`SpatialGrid2D`, `LodPolicy`)**: pure-Rust deterministic CSR spatial hash grid for fast hover/click picking (exact SDF hit-testing) and viewport frustum culling.
- **Optional Layout Bridge (`feature = "graph-layout"`)**: one-pass uploader from `nativeview-graph-layout` `OverviewLayout` / `FocusLayout` / `Bundle`s (with optional node labels) into `GpuScene2D`.
