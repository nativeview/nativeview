<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg-skia.svg)](https://crates.io/crates/nativeview-svg-skia)
[![docs.rs](https://docs.rs/nativeview-svg-skia/badge.svg)](https://docs.rs/nativeview-svg-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg/skia)

Skia adapter for `nativeview-svg` (`SkiaTableSystem`).

Converts [`SvgPictureView`](https://docs.rs/nativeview-svg-skia/latest/nativeview_svg_skia/?search=SvgPictureView) shapes into Skia paths (`nonzero` / `evenodd` fills, round-capped
strokes matching the Web leaf) recorded once per `(content_hash, tint)` into a resolution-
independent `skia_safe::Picture` in viewBox space, held in the byte-budgeted [`SvgCache`](https://docs.rs/nativeview-svg-skia/latest/nativeview_svg_skia/?search=SvgCache) and
drawn with the node's `xMidYMid meet` transform. `nativeview-backend-skia` carries zero SVG code.

- Draws only through the Skia API: no CPU rasterizer, no bitmap cache, no texture upload; zoom
  and HiDPI changes replay vectors.
- A cache hit verifies the picture words, so a `content_hash` collision never serves another
  picture.
- Empty and degenerate pictures (zero view box, non-finite coordinates) draw nothing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
