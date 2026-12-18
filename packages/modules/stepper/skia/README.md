<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-stepper-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-stepper-skia.svg)](https://crates.io/crates/nativeview-stepper-skia)
[![docs.rs](https://docs.rs/nativeview-stepper-skia/badge.svg)](https://docs.rs/nativeview-stepper-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-stepper-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/stepper/skia)

Skia adapter for `nativeview-stepper` (`SkiaTableSystem`).

Paints a rounded split pill (`− | +`) with vertical center divider, light/dark color-scheme
adaptation via [`PluginCanvas::is_dark_color_scheme()`](https://docs.rs/nativeview-stepper-skia/latest/nativeview_stepper_skia/?search=PluginCanvas%3A%3Ais_dark_color_scheme), per-half disabled dimming at `min`/
`max` when `!wraps`, RTL ordering (`−` on leading half, `+` on trailing half), and single-pass
disabled dimming with zero steady-state heap allocations. Also provides zero-allocation
RTL-aware pointer hit-testing and keyboard/pointer dispatch helpers.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_stepper_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
