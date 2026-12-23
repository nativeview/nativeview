# `nativeview-lottie-web`

Web DOM and Canvas2D `WebTableSystem` leaf for `nativeview-lottie` (`nv.lottie`).

Drives DPR-scaled `<canvas>` decoration elements for live Lottie playback on `wasm32`, pauses `requestAnimationFrame` at 0 Hz when idle or scrubbed, and emits data attributes during SSR.

## Integration

- Register `LottieWebSystem::new()` on `WebBackend` via `register_table_system`.
- Honors browser `prefers-reduced-motion` media queries and poster frames.
