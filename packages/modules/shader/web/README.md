# `nativeview-shader-web`

Web DOM, WebGL2/Canvas2D, and SSR adapter (`WebTableSystem`) for `nativeview-shader` (`nv.shader`).

Emits `<canvas data-nv-shader="..." data-nv-shader-preset="...">` markup plus deterministic CSS gradient fallbacks for zero-JS SSR. On `wasm32`, mounts a WebGL2 fragment shader using the single-sourced GLSL ES 3.00 lowering (or custom `ShaderSource::glsl_es300`) with an automatic Canvas2D CPU-reference fallback when WebGL2 is unavailable.

## Usage

```rust
use nativeview_backend_web::WebBackend;
use nativeview_shader_web::ShaderWebSystem;

let mut backend = WebBackend::new();
backend.register_table_system(ShaderWebSystem::new());
```
