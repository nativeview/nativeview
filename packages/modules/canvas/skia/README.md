# `nativeview-canvas-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter drawing `Canvas` nodes — direct `DirectCanvasRegistry` closures and flat `nv.res.draw_list` (`FlatResource`) draw lists — through one `SkiaCanvasPainter` (`GuardedPainter<SkiaCanvasSink>`) onto the renderer's `PluginCanvas`.

## Role & API

- Exports `CanvasSkiaSystem::{new, with_direct, direct}` implementing `SkiaTableSystem` (`paint`, `remove_node`, `reset`) for `Canvas`.
- Exports `SkiaCanvasPainter::new(&PluginCanvas) -> (painter, CanvasPaintSize)` and `SkiaCanvasSink`, which emit native Skia vector calls in logical units.
- The renderer records the drawing into a cached `skia_safe::Picture` per node ([INV:plugins-native-skia]): warm frames, zoom and HiDPI changes replay it; only an invalidation (plugin epoch), a resize or a new inherited text color records again.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero compile-time dependency on `nativeview-canvas`.
- Draws only through the Skia API: no pixel buffer, no CPU rasterization, no texture upload.
- `clear` replaces only the canvas's own pixels: before any draw it composites as `SrcOver`; afterwards a non-opaque clear isolates the picture into its own layer.
- Validates and sanitizes all geometry and clip stacks identically across direct and recorded paths with zero Rust allocations on steady-state painting.

## Verification

```bash
cargo test -p nativeview-canvas-skia
```
