<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lottie-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-lottie-skia.svg)](https://crates.io/crates/nativeview-lottie-skia)
[![docs.rs](https://docs.rs/nativeview-lottie-skia/badge.svg)](https://docs.rs/nativeview-lottie-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-lottie-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/lottie/skia)

Skia [`SkiaTableSystem`](https://docs.rs/nativeview-lottie-skia/latest/nativeview_lottie_skia/?search=SkiaTableSystem) adapter for `nativeview-lottie` (`nv.lottie`).

Steps each node's [`LottiePlaybackState`](https://docs.rs/nativeview-lottie-skia/latest/nativeview_lottie_skia/?search=LottiePlaybackState) on VSync via [`CoalescedWake`](https://docs.rs/nativeview-lottie-skia/latest/nativeview_lottie_skia/?search=CoalescedWake), evaluates frames into
a reusable per-node [`LottieEvalScratch`](https://docs.rs/nativeview-lottie-skia/latest/nativeview_lottie_skia/?search=LottieEvalScratch) (zero steady-state heap allocations) with property
slots, inherited text color, RTL mirroring, gradients, dashes, and track mattes, paints
directly onto `skia_safe::Canvas`, and idles at **0 Hz** when paused, scrubbed, finished, or
under reduced motion.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
