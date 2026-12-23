# `nativeview-particles-web`

Web DOM and Canvas2D `WebTableSystem` leaf for `nativeview-particles` (`nv.particles`).

Mounts non-interactive (`pointer-events: none`) `<canvas>` decoration overlays for particle bursts and streams on `wasm32`, automatically stopping `requestAnimationFrame` when idle.

## Integration

- Register `ParticlesWebSystem::new()` on `WebBackend` via `register_table_system`.
- Supports SSR attribute emission and live browser `prefers-reduced-motion`.
