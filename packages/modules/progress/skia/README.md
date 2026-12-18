<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-progress-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-progress-skia.svg)](https://crates.io/crates/nativeview-progress-skia)
[![docs.rs](https://docs.rs/nativeview-progress-skia/badge.svg)](https://docs.rs/nativeview-progress-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-progress-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/progress/skia)

Skia adapter for `nativeview-progress` (`SkiaTableSystem`).

Paints a rounded track + filled progress bar (or centered indeterminate capsule) inset by
explicit `Layout` padding and `Visual::border_width` directly onto a Skia `Canvas` with zero
heap allocations on the paint hot path, skipping the default track fill when `Visual` already
paints an explicit background, deferring when visual children exist, and letting the compositor
apply `Visual::opacity` once on `effect_node`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
