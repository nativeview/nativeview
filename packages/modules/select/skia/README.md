<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-select-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-select-skia.svg)](https://crates.io/crates/nativeview-select-skia)
[![docs.rs](https://docs.rs/nativeview-select-skia/badge.svg)](https://docs.rs/nativeview-select-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-select-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/select/skia)

Skia adapter for `nativeview-select` (`SkiaTableSystem`).

Paints a rounded trigger box, selected option label (or muted placeholder text), and trailing
downward chevron (mirrored to the left in `Direction::Rtl`) when a [`Select`](https://docs.rs/nativeview-select-skia/latest/nativeview_select_skia/?search=Select) node has no
visual children, honoring `tint`, explicit `Visual::background` / `Visual::border_width` /
`Visual::border_radius(0.0)`, and `Interaction::disabled` via a single `save_layer_alpha_f`
pass without double-applying explicit `Visual::opacity`. Defers (`return false`) when visual
children exist.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_select_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
