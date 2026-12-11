<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shader-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-shader-tui.svg)](https://crates.io/crates/nativeview-shader-tui)
[![docs.rs](https://docs.rs/nativeview-shader-tui/badge.svg)](https://docs.rs/nativeview-shader-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shader-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shader/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=TuiTableSystem) leaf adapter for `nativeview-shader` (`nv.shader`).

Renders built-in [`ShaderPreset`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=ShaderPreset) surfaces (`MeshGradient`, `AuroraGlow`, `RippleWave`,
`NoiseGrain`, `ChromaticGlass`) with typed [`ShaderUniforms`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=ShaderUniforms) and [`ShaderFlags`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=ShaderFlags) through a
reusable RGBA8 pixel buffer and submits them via [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) (Kitty
`U=1` Unicode placeholders, iTerm2, Sixel, or pure-Unicode blocks).

When the optional `wgpu` feature is enabled, renders WGSL presets and custom WGSL
[`ShaderSource`](https://docs.rs/nativeview-shader-tui/latest/nativeview_shader_tui/?search=ShaderSource) modules through a headless offscreen `wgpu` pipeline and falls back to
the deterministic zero-allocation CPU evaluator when no GPU adapter exists.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_shader_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
