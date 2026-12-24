<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text`

[![crates.io](https://img.shields.io/crates/v/nativeview-text.svg)](https://crates.io/crates/nativeview-text)
[![docs.rs](https://docs.rs/nativeview-text/badge.svg)](https://docs.rs/nativeview-text)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-text) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/text)

Skia-free system font discovery, HarfBuzz/Unicode shaping, cached vector glyph outlines,
and layout measurement powered by `cosmic-text` and `skrifa`.

Shared across raster (`nativeview-backend-skia`) and vector (`nativeview-backend-svg`)
backends with graceful fallback to the embedded 5x7 bitmap font when zero system fonts are
installed.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
