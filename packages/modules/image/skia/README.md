<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-image-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-image-skia.svg)](https://crates.io/crates/nativeview-image-skia)
[![docs.rs](https://docs.rs/nativeview-image-skia/badge.svg)](https://docs.rs/nativeview-image-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-image-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/image/skia)

Skia direct-paint leaf adapter for `nv.image` (`ImageSkiaSystem`).

Connects [`nativeview_image::Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image) and [`nativeview_image::ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache) to `nativeview-backend-skia` through the
generic `SkiaTableSystem::draw_direct` + `DirectPluginCache` extension point.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
