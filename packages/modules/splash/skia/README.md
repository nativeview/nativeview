<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-splash-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-splash-skia.svg)](https://crates.io/crates/nativeview-splash-skia)
[![docs.rs](https://docs.rs/nativeview-splash-skia/badge.svg)](https://docs.rs/nativeview-splash-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-splash-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/splash/skia)

Skia desktop leaf of `nativeview-splash`: thread-safe [`SkiaSplashHost`](https://docs.rs/nativeview-splash-skia/latest/nativeview_splash_skia/?search=SkiaSplashHost) implementing
[`SplashBackend`](https://docs.rs/nativeview-splash-skia/latest/nativeview_splash_skia/?search=SplashBackend) with viewport-centered icon geometry, animated `Fade`/`ScaleFade` progress
tracking via [`SkiaSplashHost::tick`](https://docs.rs/nativeview-splash-skia/latest/nativeview_splash_skia/?search=SkiaSplashHost%3A%3Atick), dark-mode background selection, reduced-motion
fallback, and a post-scene [`SkiaSplashPaintLayer`](https://docs.rs/nativeview-splash-skia/latest/nativeview_splash_skia/?search=SkiaSplashPaintLayer) (`PaintLayer`) for Skia compositors.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
