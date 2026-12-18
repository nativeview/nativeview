<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-button-skia.svg)](https://crates.io/crates/nativeview-button-skia)
[![docs.rs](https://docs.rs/nativeview-button-skia/badge.svg)](https://docs.rs/nativeview-button-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button/skia)

Skia adapter for `nativeview-button` (`SkiaTableSystem`).

Paints a native-style rounded button (policy fill/border only when `Visual` does not already
paint them, disabled opacity modulation only when `Visual::opacity` is unset, centered `label`
clipped to horizontal padding, or three loading dots) when a [`Button`](https://docs.rs/nativeview-button-skia/latest/nativeview_button_skia/?search=Button) (`nv.button`) node has
no visual children. Defers (`return false`) when visual children exist.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
