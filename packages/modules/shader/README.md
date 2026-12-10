<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shader`

[![crates.io](https://img.shields.io/crates/v/nativeview-shader.svg)](https://crates.io/crates/nativeview-shader)
[![docs.rs](https://docs.rs/nativeview-shader/badge.svg)](https://docs.rs/nativeview-shader)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/shader) · [API Reference](https://docs.rs/nativeview-shader) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shader)

Portable fragment shader surfaces (`nv.shader`) for Native View Engine apps.

`nativeview-shader` is a `wasm32`-clean specification crate with zero Skia, Web, or OS
dependencies. It provides the [`Shader`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=Shader) node table, [`ShaderView`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=ShaderView) builder, bounded typed
[`ShaderUniforms`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=ShaderUniforms), validated multi-target [`ShaderSource`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=ShaderSource) bundles (`SkSL`, `GLSL ES 3.00`,
`WGSL`, `MSL`, `HLSL`, and binary `SPIR-V`), 5 built-in WESL-lowered [`ShaderPreset`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=ShaderPreset) effects,
and a zero-allocation CPU reference evaluator ([`eval_preset_rgba`](https://docs.rs/nativeview-shader/latest/nativeview_shader/?search=eval_preset_rgba)).

# Quickstart

```rust
use nativeview_abi::ColorRgba;
use nativeview_shader::{
    Shader, ShaderPreset, ShaderUniforms, ShaderView, eval_preset_rgba,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() {
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_float("uSpeed", 1.25);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::preset(ShaderPreset::MeshGradient)
        .uniforms(uniforms)
        .time_s(0.5)
        .animate(true)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Shader>(node).expect("shader row");
    let uview = store.resource::<ShaderUniforms>(row.uniforms());
    let rgba = eval_preset_rgba(row.preset(), 0.5, 0.5, row.time_s(), uview);
    assert_eq!(rgba[3], 255);
}
```

# Platforms & Guides

Pair with `nativeview-shader-skia` (`SkRuntimeEffect`), `nativeview-shader-web` (shared
offscreen WebGL2, Canvas2D fallback, SSR CSS fallback), or the native Apple Metal, Android
AGSL, Windows Direct2D/HLSL, GTK4, Qt 6, and Flutter leaves. For compile-time WESL shaders,
see `nativeview-shader-macros` and the topic guides in `packages/modules/shader/docs/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
