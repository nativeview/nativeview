<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shader-compiler`

[![crates.io](https://img.shields.io/crates/v/nativeview-shader-compiler.svg)](https://crates.io/crates/nativeview-shader-compiler)
[![docs.rs](https://docs.rs/nativeview-shader-compiler/badge.svg)](https://docs.rs/nativeview-shader-compiler)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shader-compiler) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shader/compiler)

Portable WGSL/WESL fragment shader compiler (`wesl 0.6` + `naga 31`) targeting all 6
[`ShaderSource`](https://docs.rs/nativeview-shader-compiler/latest/nativeview_shader_compiler/?search=ShaderSource) backend languages (`SkSL`/AGSL, `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`, and
aligned `SPIR-V`) with full uniform reflection and zero-allocation std140 packing.

Virtual in-memory WESL module resolution and single-file WGSL compilation work on both native
targets and `wasm32-unknown-unknown`. Filesystem-backed WESL compilation with exact dependency
tracking ([`compile_wesl_file`](https://docs.rs/nativeview-shader-compiler/latest/nativeview_shader_compiler/?search=compile_wesl_file)) is available on non-`wasm32` targets.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
