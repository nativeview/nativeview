<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-slider-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-slider-skia.svg)](https://crates.io/crates/nativeview-slider-skia)
[![docs.rs](https://docs.rs/nativeview-slider-skia/badge.svg)](https://docs.rs/nativeview-slider-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-slider-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/slider/skia)

Skia adapter for `nativeview-slider` (`SkiaTableSystem`).

Paints a horizontal (LTR or RTL) or vertical rounded rail, active fill segment, and circular
thumb inset by explicit `Layout` padding and `Visual::border_width` when a [`Slider`](https://docs.rs/nativeview-slider-skia/latest/nativeview_slider_skia/?search=Slider) node has
no visual children, honoring `tint`, `Layout::direction` RTL mirroring, explicit
`Visual::background`, and `Interaction::disabled` via a single `save_layer_alpha_f` pass
without double-applying explicit `Visual::opacity`. Defers (`return false`) when visual
children exist.

Repaints whenever the node's `Visual`, `Interaction`, or `Layout` row changes.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_slider_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
