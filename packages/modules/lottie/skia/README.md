# `nativeview-lottie-skia`

Skia `SkiaTableSystem` leaf for `nativeview-lottie` (`nv.lottie`).

Evaluates flat `nv.res.lottie` vector assets with zero steady-state heap allocation, paints paths, shapes, strokes, fills, and trim paths onto Skia canvases, and idles at 0 Hz when paused, scrubbed, or finished.

## Integration

- Register `LottieSkiaSystem::new()` on `SkiaBackend` via `register_table_system`.
- Honors `prefers-reduced-motion` poster frames and `LottieLoopMode`.
