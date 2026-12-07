# `nativeview-shader-skia`

Skia `SkiaTableSystem` adapter for `nativeview-shader` (`nv.shader`).

Compiles built-in preset SkSL and custom `ShaderSource::sksl` programs through `skia_safe::RuntimeEffect::make_for_shader`, caches compiled effects in a byte-budgeted `SlabLru` (`ShaderEffectCache`, integrated with `MemoryPressureHub`), packs `iResolution`, `iTime`, and typed `ShaderUniformsView` entries into a stack buffer with zero per-frame Rust heap allocations on cache hit, and paints into `PluginCanvas` respecting node bounds and `Visual::border_radius`.

## Usage

```rust,no_run
use nativeview_backend_skia::SkiaBackend;
use nativeview_shader_skia::ShaderSkiaSystem;

let mut backend = SkiaBackend::new();
backend.register_table_system(ShaderSkiaSystem::new());
```
