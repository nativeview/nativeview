# `nativeview-shader`

Standalone portable fragment shader module (`nv.shader`) for Native View Engine.

`nativeview-shader` is a platform-agnostic, `wasm32`-clean specification crate with zero Skia, Web, or OS dependencies. Pair it with `nativeview-shader-skia` for Skia `SkRuntimeEffect` rendering or `nativeview-shader-web` for WebGL2, Canvas2D fallback, and SSR CSS fallback rendering.

## Features

- **`Shader` (`nv.shader`)**: Sparse `NvTable` holding `preset`, custom `source`, typed `uniforms`, `time_s`, and bitflags (`animate`, `clip_to_bounds`, `paused`).
- **`ShaderUniforms` (`nv.res.shader_uniforms`)**: Canonical, `xxh64`-sorted, finite-sanitized `FlatResource` supporting `Float`, `Vec2`, `Vec3`, `Vec4`, `Color`, and `Int` uniforms (up to 32 per buffer) with zero-allocation `ShaderUniformsView` iteration.
- **`ShaderSource` (`nv.res.shader_source`)**: Validated multi-target custom shader bundle (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`, and 4-byte-aligned binary `SPIR-V`).
- **Built-in presets & multi-target lowering**: `MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, and `ChromaticGlass` compiled from single-source WESL (`shaders/*.wesl`) to SkSL, GLSL ES 3.00, WGSL, MSL, HLSL, aligned SPIR-V (`lower_preset` / `lower_preset_spirv`), and a zero-allocation CPU reference evaluator (`eval_preset_rgba`).

## Quick Start

```rust
use nativeview_abi::ColorRgba;
use nativeview_shader::{
    Shader, ShaderLanguage, ShaderPreset, ShaderUniforms, ShaderView, eval_preset_rgba,
    lower_preset,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let uniforms = ShaderUniforms::new()
    .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
    .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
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
assert!(lower_preset(ShaderPreset::MeshGradient, ShaderLanguage::Sksl).is_some());
```
