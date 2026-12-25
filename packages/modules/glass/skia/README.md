<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-glass-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-glass-skia.svg)](https://crates.io/crates/nativeview-glass-skia)
[![docs.rs](https://docs.rs/nativeview-glass-skia/badge.svg)](https://docs.rs/nativeview-glass-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-glass-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/glass/skia)

Skia `SkiaTableSystem` adapter for `nativeview-glass` (`nv.glass`).

Renders Liquid Glass directly onto the live Skia canvas in [`SkiaPaintPhase::BeforeBackground`](https://docs.rs/nativeview-glass-skia/latest/nativeview_glass_skia/?search=SkiaPaintPhase%3A%3ABeforeBackground)
using an **O(1) shared 3-level Dual-Kawase backdrop blur pyramid** (rebuilt at most once per
dirty frame/layer via `Surface::image_snapshot`, 0 Hz at rest, 0 Rust heap allocations on warm
frames):
- Downsamples the live backdrop once into reusable `1/2`, `1/4`, and `1/8` surfaces using a
  5-tap Dual-Kawase SkSL kernel (`DUAL_KAWASE_DOWN_SKSL`).
- Every glass surface in the layer samples the matching pyramid level directly (no per-node
  `save_layer` or full-resolution Gaussian blur) through an analytical rounded-rect / G2
  superellipse SDF with polynomial smooth-union (`smin`) shape merging across up to 8 siblings.
- Applies analytical SDF-gradient lens refraction + RGB chromatic edge dispersion, backdrop
  saturation boost, luminance lift, variant body wash + optional tint, and dual opposing
  directional specular rim highlights (key `-π/4` + fill `+3π/4`).
- Falls back cleanly to `SaveLayerRec::backdrop` when painting into a recording canvas without
  a backing `Surface` (e.g. `PictureRecorder`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
