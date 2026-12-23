# `nativeview-glass-skia`

Skia `SkiaTableSystem` leaf for `nativeview-glass` (`nv.glass`).

Renders Liquid Glass surfaces with backdrop Gaussian blur, saturation, refraction lens displacement, specular rim highlights, and smooth-union shape merging for nearby siblings in a `GlassEffectContainer`.

## Integration

- Register `GlassSkiaSystem::new()` on `SkiaBackend` via `register_table_system`.
- Shares optical defaults and merge-group policy with `nativeview-glass`.
