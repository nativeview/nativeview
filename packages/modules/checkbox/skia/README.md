<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-checkbox-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-checkbox-skia.svg)](https://crates.io/crates/nativeview-checkbox-skia)
[![docs.rs](https://docs.rs/nativeview-checkbox-skia/badge.svg)](https://docs.rs/nativeview-checkbox-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-checkbox-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/checkbox/skia)

Skia adapter for `nativeview-checkbox` (`SkiaTableSystem`).

Paints a rounded checkbox with a checkmark (`Checked`) or horizontal dash (`Indeterminate`)
inset by explicit `Layout` padding and `Visual::border_width` when a [`Checkbox`](https://docs.rs/nativeview-checkbox-skia/latest/nativeview_checkbox_skia/?search=Checkbox) node has no
visual children, honoring `tint`, explicit `Visual::background` / `Visual::border_radius`, and
`Interaction::disabled` without double-applying explicit `Visual::opacity`. Defers
(`return false`) when visual children exist.

Repaints whenever the node's `Visual`, `Interaction`, or `Layout` row changes.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_checkbox_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
