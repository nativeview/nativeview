<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-button-skia.svg)](https://crates.io/crates/nativeview-button-skia)
[![docs.rs](https://docs.rs/nativeview-button-skia/badge.svg)](https://docs.rs/nativeview-button-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button/skia)

Skia adapter for `nativeview-button` (`SkiaTableSystem`).

Paints a native-style rounded button (fill, border for `Outline`/`Secondary`, disabled/loading
opacity modulation, centered `label` or three loading dots) when an [`Button`](https://docs.rs/nativeview-button-skia/latest/nativeview_button_skia/?search=Button) (`nv.button`)
node has no visual children, respecting explicit `Visual` and `Typography` overrides and
falling back to [`nativeview_button::policy::BUTTON_POLICY`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=policy%3A%3ABUTTON_POLICY). Defers (`return false`) when
visual children exist.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
