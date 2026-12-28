<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lottie`

[![crates.io](https://img.shields.io/crates/v/nativeview-lottie.svg)](https://crates.io/crates/nativeview-lottie)
[![docs.rs](https://docs.rs/nativeview-lottie/badge.svg)](https://docs.rs/nativeview-lottie)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/lottie) · [API Reference](https://docs.rs/nativeview-lottie) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/lottie)

Standalone Lottie-class vector animation player (`nv.lottie` / `nv.res.lottie`) for
Native View Engine.

Parses standard Lottie JSON into a flat validated [`LottieAsset`](https://docs.rs/nativeview-lottie/latest/nativeview_lottie/?search=LottieAsset) (`FlatResource`, `NVLT` v2)
with Lottie 2.0 Property Slots, Named Markers, Stroke Dashes, RTL Mirroring, Linear/Radial
Gradients, and Track Mattes, evaluates frames into reusable scratch buffers with **0 heap
allocations per frame**, idles at **0 Hz** when paused, scrubbed, finished, or under
`prefers-reduced-motion`, and renders natively across Skia, Web Canvas2D, Apple CoreGraphics /
SwiftUI, Android Views / Compose, Flutter, Direct2D, GTK4, Qt 6, and TUI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
