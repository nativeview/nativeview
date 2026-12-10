# `nativeview-shader-compiler`

Portable WGSL and WESL fragment shader compiler (`wesl 0.6` + `naga 31`) targeting all six `nativeview-shader` `ShaderSource` backends (`SkSL`/AGSL, `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`, and aligned 32-bit `SPIR-V`) with uniform reflection and zero-allocation std140 packing.

Virtual module compilation (`compile_wesl_virtual`) and single-file WGSL compilation (`compile_wgsl`) build on both native targets and `wasm32-unknown-unknown`. Filesystem-backed WESL compilation (`compile_wesl_file`) is available on non-`wasm32` targets and returns every resolved `.wesl`/`.wgsl` dependency path.

## Usage

```rust,no_run
use nativeview_shader_compiler::{CompileOptions, compile_wgsl};

let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    return vec4<f32>(uv, 0.5 + 0.5 * sin(u.iTime), 1.0);
}
"#;

let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile");
assert!(compiled.reflection.uses_resolution);
assert!(compiled.reflection.uses_time);
```
