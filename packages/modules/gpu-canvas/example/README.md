# `nativeview-example-gpu-canvas-showcase`

Standalone interactive 2D GPU canvas showcase under `packages/modules/gpu-canvas/example/`, built on `nativeview-gpu-canvas`, `nativeview-gpu-canvas-wgpu`, `nativeview-gpu-canvas-skia`, `nativeview-ui`, and `nativeview-view` (`view!`) across Skia desktop/headless and Web/WASM.

## What It Exercises

- **Retained `GpuScene2D` presets** populated with `CircleInstance`, `RoundedRectInstance`, quadratic Bézier `EdgeInstance`, and priority-ordered `LabelInstance` primitives:
  - `Cluster Network` — 4 service zones, 20 nodes, 28 curved Bézier traffic links, and 24 anchored labels.
  - `Chip Topology` — outer die frame, 8 IP blocks, 14 ring routers/pads, 18 crossbar Bézier buses, and 22 labels.
  - `Stress 1k` — 1,050 retained primitives (360 circles, 90 rounded rectangles, 600 curved Bézier edges) and 126 LOD-filtered labels exercising frustum culling (`VisibleCounts`), `LodPolicy`, and greedy non-overlapping label placement (`place_labels`).
- **O(1) `Camera2D` controls**:
  - `Zoom +`, `Zoom -`, `Pan Left`, `Pan Right`, `Pan Up`, `Pan Down`, and `Reset Cam` update only `Camera2D` while keeping `geometry_generation()` constant and avoiding GPU geometry buffer re-uploads.
- **Deterministic `SpatialGrid2D` picking**:
  - `Pick Center` (`pick_screen`) and `Pick Probe` (`pick_world`) resolve exact signed-distance hits across circles, rounded rectangles, and quadratic Bézier edges, displaying the matched `PrimitiveId` and drawing a target reticle.
- **Targets**:
  - Desktop Skia binary (`gpu-canvas-showcase`): renders `GpuScene2D` through `GpuCanvasRenderer` (`wgpu` instanced SDF pipelines + `CosmicGlyphRasterizer`, with a CPU-SDF fallback when no GPU adapter is present), publishes RGBA frames into `GpuSurfaceFrameHub`, and composites via `GpuSurfaceSkiaSystem` on `ShellSkiaBackend` / `SkiaBackend`.
  - Web/WASM (`--features web`): mounts `WebBackend` + `CanvasWebSystem` into [`web/index.html`](./web/index.html), projecting frustum-culled `GpuScene2D` primitives into a live `<canvas>` alongside `place_labels` overlays.

## Build, Run & Verify

```bash
# Unit tests + headless CPU-Skia pixel verification across presets, O(1) pan/zoom, and picking
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gpu-canvas/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gpu-canvas/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless CPU-Skia smoke test (with optional PNG screenshot output)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gpu-canvas/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-gpu-canvas-showcase.png

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gpu-canvas/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gpu-canvas/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/gpu-canvas/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gpu-canvas/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
