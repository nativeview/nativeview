# `nativeview-shader-tui`

Terminal (`TuiBackend`) leaf adapter for `nativeview-shader` (`nv.shader`).

Evaluates built-in `ShaderPreset` surfaces (`MeshGradient`, `AuroraGlow`, `RippleWave`,
`NoiseGrain`, `ChromaticGlass`) with `ShaderUniforms` and `ShaderFlags` (`animate`, `paused`)
into a reusable RGBA8 pixel buffer and submits them via `TuiPainter::paint_raster_keyed` (Kitty
`U=1` Unicode placeholders, iTerm2 `OSC 1337`, Sixel, or pure-Unicode blocks).

By default, shaders run through `nativeview_shader::render_preset_rgba_buffer` with zero
steady-state heap allocations. Enabling the optional `wgpu` feature adds headless offscreen GPU
execution (WGSL presets and custom WGSL `ShaderSource` bundles) with automatic CPU fallback when
no GPU adapter is available.

## Usage

```rust
use nativeview_abi::ColorRgba;
use nativeview_backend_tui::TuiBackend;
use nativeview_shader::{ShaderPreset, ShaderUniforms, ShaderView};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

let mut backend = TuiBackend::new(24, 8);
nativeview_shader_tui::register_on(&mut backend);

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let node = ShaderView::preset(ShaderPreset::AuroraGlow)
    .uniforms(ShaderUniforms::new().with_color("uPrimary", ColorRgba::rgb(56, 189, 248)))
    .time_s(0.5)
    .create(&mut tx);
tx.set_children(NodeId::ROOT, &[node]);
tx.edit::<Layout>(node)
    .width(Length::points(16.0 * 8.0))
    .height(Length::points(6.0 * 16.0));
tx.commit_into(&mut changes);
```

## Features

- `wgpu` (optional): enables headless offscreen `wgpu` rendering and RGBA8 readback for WGSL
  presets and custom WGSL sources, falling back cleanly to CPU preset evaluation on headless
  machines without a GPU adapter.
