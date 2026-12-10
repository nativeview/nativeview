# `nativeview-shader-macros`

Compile-time procedural macros (`shader!` and `include_shader!`) for compiling portable WGSL and WESL fragment shaders into pre-compiled `nativeview_shader::ShaderSource` bundles with typed uniform builders.

Because `nativeview-shader-macros` runs `nativeview-shader-compiler` at macro-expansion time (and `nativeview-shader-compiler` depends on `nativeview-shader`), this crate is imported alongside `nativeview-shader`:

```toml
[dependencies]
nativeview-shader = "0.1"
nativeview-shader-macros = "0.1"
```

## Inline WGSL/WESL (`shader!`)

```rust,ignore
use nativeview_shader::ColorRgba;
use nativeview_shader_macros::shader;

shader! {
    pub struct PlasmaShader;
    source = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            iTime: f32,
            uTint: vec4<f32>,
            uSpeed: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
            let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
            let wave = 0.5 + 0.5 * sin(uv.x * 6.28318 + u.iTime * u.uSpeed);
            return vec4<f32>(u.uTint.rgb * wave, 1.0);
        }
    "#;
    // Optional: restrict target languages (defaults to all 6)
    // targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
    // Optional: WESL `@if(...)` conditional compilation flags
    // features = [high_quality = true, debug_grid = false];
}

let view = PlasmaShader::view()
    .u_tint_color(ColorRgba::rgb(64, 180, 255))
    .u_speed(1.5)
    .animate(true)
    .into_view();
```

## Multi-file WESL (`include_shader!`)

```rust,ignore
use nativeview_shader_macros::include_shader;

include_shader! {
    pub struct AuroraShader;
    path = "shaders/aurora.wesl";
    // Optional: module root directory relative to CARGO_MANIFEST_DIR
    // (defaults to the parent directory of `path`)
    root = "shaders";
    targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
    features = [vivid = true];
}
```

`include_shader!` resolves every WESL import relative to `root` and emits `include_bytes!` markers for the entry shader and all resolved dependencies so Cargo rebuilds automatically whenever any imported `.wesl` file changes.

## Generated API

For `pub struct FooShader;`, both macros generate:

- `pub struct FooShader;` (`Debug`, `Clone`, `Copy`, `Default`)
- Associated constants on `FooShader`:
  - `SKSL: Option<&'static str>`
  - `GLSL_ES300: Option<&'static str>`
  - `WGSL: Option<&'static str>`
  - `MSL: Option<&'static str>`
  - `HLSL: Option<&'static str>`
  - `SPIRV: Option<&'static [u32]>`
  - `ENTRY_POINT: &'static str`
  - `STD140_SIZE_BYTES: u32`
- `FooShader::source() -> nativeview_shader::ShaderSource` built directly from the pre-compiled static outputs without runtime parsing or compilation
- `FooShader::view() -> FooShaderBuilder` with reflection-generated snake_case setters for each non-builtin uniform field (`f32`, `[f32; 2]`, `[f32; 3]`, `[f32; 4]` plus `<field>_color(ColorRgba)`, `i32`, `u32`), forwarding methods (`time_s`, `animate`, `clip_to_bounds`, `paused`, `into_view`), and `From<FooShaderBuilder> for ShaderView`
