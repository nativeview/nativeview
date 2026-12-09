# `nativeview-gpu-canvas-web`

Web DOM and SSR leaf adapter (`WebTableSystem`) for `nv.gpu_surface` (`nativeview-gpu-canvas`).

## Role & API

- Exports `GpuSurfaceWebSystem::{new, with_hub, hub}` implementing `WebTableSystem` for `GpuSurface`.
- Renders `<canvas>` elements with `object-fit:contain;` (`ImageFit::Contain`) and `data-nv-gpu-surface` attributes for deterministic SSR hydration.
- Uploads CPU RGBA8/BGRA8 frames from `GpuSurfaceFrameHub` into HTML5 `<canvas>` 2D contexts via `putImageData` during connected DOM sync on `wasm32`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has no compile-time dependency on `nativeview-gpu-canvas`.
- Validates frame dimensions, stride, and byte bounds against integer overflow before normalizing pixel rows.

## Verification

```bash
cargo test -p nativeview-gpu-canvas-web
```
