<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-segmented-control-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-segmented-control-skia.svg)](https://crates.io/crates/nativeview-segmented-control-skia)
[![docs.rs](https://docs.rs/nativeview-segmented-control-skia/badge.svg)](https://docs.rs/nativeview-segmented-control-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-segmented-control-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/segmented-control/skia)

Skia adapter for `nativeview-segmented-control` (`SkiaTableSystem`).

Paints a rounded track, elevated active pill (tinted when `tint` is set, otherwise using the
light/dark pill surface color), subtle dividers between adjacent unselected segments, and crisp
centered segment labels when a [`SegmentedControl`](https://docs.rs/nativeview-segmented-control-skia/latest/nativeview_segmented_control_skia/?search=SegmentedControl) node has no visual children. Also provides
zero-allocation pointer click hit-testing and RTL-aware keyboard dispatch helpers emitting
[`SegmentedControlEvent::Change`](https://docs.rs/nativeview-segmented-control-skia/latest/nativeview_segmented_control_skia/?search=SegmentedControlEvent%3A%3AChange).

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_segmented_control_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
