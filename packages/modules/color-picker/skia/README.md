<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-color-picker-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-color-picker-skia.svg)](https://crates.io/crates/nativeview-color-picker-skia)
[![docs.rs](https://docs.rs/nativeview-color-picker-skia/badge.svg)](https://docs.rs/nativeview-color-picker-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-color-picker-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/color-picker/skia)

Skia adapter for `nativeview-color-picker` (`SkiaTableSystem`).

Paints a rounded color swatch with an alpha checkerboard underlay when `alpha < 255`, fill
rect, border, optional monospace hex label when width `>= 100px`, dark-mode contrast, and
disabled dimming when a [`ColorPicker`](https://docs.rs/nativeview-color-picker-skia/latest/nativeview_color_picker_skia/?search=ColorPicker) node has no visual children. Also provides
zero-allocation keyboard and pointer dispatch helpers emitting
[`nativeview_color_picker::ColorPickerEvent::Change`](https://docs.rs/nativeview-color-picker/latest/nativeview_color_picker/?search=ColorPickerEvent%3A%3AChange) and `Commit`.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_color_picker_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
