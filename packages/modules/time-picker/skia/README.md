<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-time-picker-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-time-picker-skia.svg)](https://crates.io/crates/nativeview-time-picker-skia)
[![docs.rs](https://docs.rs/nativeview-time-picker-skia/badge.svg)](https://docs.rs/nativeview-time-picker-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-time-picker-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/time-picker/skia)

Skia adapter for `nativeview-time-picker` (`SkiaTableSystem`).

Paints a rounded trigger box, formatted 12-hour or 24-hour time text (formatted onto a stack
`[u8; 11]` buffer with zero heap allocations) or muted placeholder text, and a trailing clock
glyph (mirrored to the left in `Direction::Rtl`) when a [`TimePicker`](https://docs.rs/nativeview-time-picker-skia/latest/nativeview_time_picker_skia/?search=TimePicker) node has no visual
children. Uses [`PluginCanvas::is_dark_color_scheme()`](https://docs.rs/nativeview-time-picker-skia/latest/nativeview_time_picker_skia/?search=PluginCanvas%3A%3Ais_dark_color_scheme) and [`TIME_PICKER_POLICY`](https://docs.rs/nativeview-time-picker-skia/latest/nativeview_time_picker_skia/?search=TIME_PICKER_POLICY) light/dark
colors, honors explicit `Visual` / `Typography` / `Layout` overrides, and provides
zero-allocation keyboard and pointer helpers emitting [`TimePickerEvent::Change`](https://docs.rs/nativeview-time-picker-skia/latest/nativeview_time_picker_skia/?search=TimePickerEvent%3A%3AChange).

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_time_picker_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
