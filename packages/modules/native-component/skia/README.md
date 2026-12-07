<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-native-component-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-native-component-skia.svg)](https://crates.io/crates/nativeview-native-component-skia)
[![docs.rs](https://docs.rs/nativeview-native-component-skia/badge.svg)](https://docs.rs/nativeview-native-component-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-native-component-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/native-component/skia)

Skia rendering leaf for [`nativeview-native-component`](https://docs.rs/nativeview-native-component)
in [Native View Engine](https://docs.rs/nativeview).

Because the Skia GPU/CPU backend renders directly to a canvas without OS widgets, this leaf
realizes `nv.native_component` rows through an app-registered painter map
(`name` → `Fn(&[u8], &PluginCanvas<'_>) -> bool`) plugged into [`SkiaTableRegistry`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=SkiaTableRegistry). Any
component name without a registered painter renders the shared translucent magenta placeholder
(fill, dashed stroke, and label) and logs a single warning per name.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Register custom Skia painters for component names and install the system on a
[`SkiaTableRegistry`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=SkiaTableRegistry):

```rust
use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_native_component_skia::{register, NativeComponentSkiaSystem};

let system = NativeComponentSkiaSystem::new().with_painter("SparklineView", |_props, canvas| {
    // Draw custom Skia geometry using `canvas.canvas()`, `canvas.width()`, and `canvas.height()`.
    canvas.width() > 0.0 && canvas.height() > 0.0
});

let mut registry = SkiaTableRegistry::new();
register(&mut registry, system);
```

## Key Types & Functions

- [`NativeComponentSkiaSystem`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=NativeComponentSkiaSystem) — [`SkiaTableSystem`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=SkiaTableSystem) implementation dispatching
  `nv.native_component` rows to registered [`NativePainter`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=NativePainter) callbacks or the shared placeholder.
- [`NativePainter`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=NativePainter) — thread-safe callback type receiving encoded `NvBinValue` props and a
  [`PluginCanvas`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=PluginCanvas).
- [`register`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=register) — convenience helper to install [`NativeComponentSkiaSystem`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=NativeComponentSkiaSystem) on a
  [`SkiaTableRegistry`](https://docs.rs/nativeview-native-component-skia/latest/nativeview_native_component_skia/?search=SkiaTableRegistry).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
