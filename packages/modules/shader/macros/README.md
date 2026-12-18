<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shader-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-shader-macros.svg)](https://crates.io/crates/nativeview-shader-macros)
[![docs.rs](https://docs.rs/nativeview-shader-macros/badge.svg)](https://docs.rs/nativeview-shader-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shader-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shader/macros)

Compile-time `shader!` and `include_shader!` proc-macros for Native View Engine.

Compiles inline WGSL/WESL or multi-file WESL fragment shaders at build time via
`nativeview-shader-compiler` into pre-compiled 6-target `nativeview_shader::ShaderSource`
bundles with reflection-generated typed uniform builders and zero runtime compilation overhead.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
