<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gauge-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-gauge-skia.svg)](https://crates.io/crates/nativeview-gauge-skia)
[![docs.rs](https://docs.rs/nativeview-gauge-skia/badge.svg)](https://docs.rs/nativeview-gauge-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gauge-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gauge/skia)

Skia adapter for `nativeview-gauge` (`SkiaTableSystem`).

Paints circular ring gauges (`draw_circle` + `draw_arc`) and linear bar gauges (`draw_rrect`)
directly through the Skia API with zero heap allocations on the paint hot path.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
