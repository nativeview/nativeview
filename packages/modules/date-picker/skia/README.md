<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-picker-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-picker-skia.svg)](https://crates.io/crates/nativeview-date-picker-skia)
[![docs.rs](https://docs.rs/nativeview-date-picker-skia/badge.svg)](https://docs.rs/nativeview-date-picker-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-picker-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-picker/skia)

Skia adapter for `nativeview-date-picker` (`SkiaTableSystem`).

Paints a rounded trigger box, ISO-8601 `YYYY-MM-DD` date text (formatted onto a stack
`[u8; 10]` buffer with zero allocations) or muted placeholder text, and a trailing calendar
glyph (mirrored to the left in `Direction::Rtl`) when a [`DatePicker`](https://docs.rs/nativeview-date-picker-skia/latest/nativeview_date_picker_skia/?search=DatePicker) node has no visual
children, honoring `tint`, explicit `Visual::background` / `Visual::border_width` /
`Visual::border_radius(0.0)`, and `Interaction::disabled` via a single `save_layer_alpha_f`
pass without double-applying explicit `Visual::opacity`. Defers (`return false`) when visual
children exist.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_date_picker_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
