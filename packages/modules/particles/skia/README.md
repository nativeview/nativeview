# `nativeview-particles-skia`

Skia `SkiaTableSystem` leaf for `nativeview-particles` (`nv.particles`).

Steps deterministic particle pools in place with zero steady-state heap allocation, draws shapes onto Skia canvases, and returns to 0 Hz idle once burst particles expire.

## Integration

- Register `ParticlesSkiaSystem::new()` on `SkiaBackend` via `register_table_system`.
- Reads `nv.particles` rows directly from `NodeStore`.
