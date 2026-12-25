<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shader-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-shader-skia.svg)](https://crates.io/crates/nativeview-shader-skia)
[![docs.rs](https://docs.rs/nativeview-shader-skia/badge.svg)](https://docs.rs/nativeview-shader-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shader-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shader/skia)

Skia `SkiaTableSystem` adapter for `nativeview-shader` (`nv.shader`).

Compiles built-in preset SkSL and custom [`ShaderSource`](https://docs.rs/nativeview-shader-skia/latest/nativeview_shader_skia/?search=ShaderSource) SkSL programs via
`skia_safe::RuntimeEffect::make_for_shader`, caches compiled (and failed) effects in
[`ShaderEffectCache`](https://docs.rs/nativeview-shader-skia/latest/nativeview_shader_skia/?search=ShaderEffectCache), binds `iResolution`, `iTime`, `iScale`, and typed [`ShaderUniforms`](https://docs.rs/nativeview-shader-skia/latest/nativeview_shader_skia/?search=ShaderUniforms)
into a stack buffer with zero per-frame Rust heap allocations on cache hit, and paints in
[`SkiaPaintPhase::BeforeBorders`](https://docs.rs/nativeview-shader-skia/latest/nativeview_shader_skia/?search=SkiaPaintPhase%3A%3ABeforeBorders) respecting `Visual::border_radius` and
[`CornerCurve::Continuous`](https://docs.rs/nativeview-shader-skia/latest/nativeview_shader_skia/?search=CornerCurve%3A%3AContinuous) squircles.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
