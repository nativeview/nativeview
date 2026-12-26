<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-adaptive-paint-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-adaptive-paint-web.svg)](https://crates.io/crates/nativeview-adaptive-paint-web)
[![docs.rs](https://docs.rs/nativeview-adaptive-paint-web/badge.svg)](https://docs.rs/nativeview-adaptive-paint-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-adaptive-paint-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/adaptive-paint/web)

Light and dark colors of adaptive paint in the browser.

Every channel with a dark color becomes a CSS `light-dark()` declaration after the fixed light
one, so the browser picks the color from the inherited `color-scheme` and switches without a
commit. A browser without `light-dark()` keeps the light color.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
