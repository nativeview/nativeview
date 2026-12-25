<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-text-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-text-skia.svg)](https://crates.io/crates/nativeview-date-text-skia)
[![docs.rs](https://docs.rs/nativeview-date-text-skia/badge.svg)](https://docs.rs/nativeview-date-text-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-text-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-text/skia)

Skia adapter for `nativeview-date-text` (`SkiaTableSystem`).

Formats [`DateText`](https://docs.rs/nativeview-date-text-skia/latest/nativeview_date_text_skia/?search=DateText) rows into a fixed stack buffer (zero heap allocations) and paints glyphs
via `nativeview_backend_skia::gpu::skia_primitives::draw_bitmap_text_skia`, honoring `Typography`
font size, weight, alignment, and color when attached.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
