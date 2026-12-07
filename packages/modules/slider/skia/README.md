# `nativeview-slider-skia`

Skia `SkiaTableSystem` leaf adapter for `nativeview-slider` (`nv.slider`).

## Behavior

- Paints a horizontal or vertical rail, active fill track, and circular thumb directly onto `PluginCanvas` with zero heap allocations on the paint hot path.
- Insets drawing by explicit `Layout` padding and `Visual::border_width`, honors `tint`, explicit `Visual::background`, and single-applied `Visual::opacity` without double-dimming.
- Watches `Visual`, `Interaction`, and `Layout` for repaint invalidation, and defers (`return false`) whenever visual children exist.

## Registration

```rust
use nativeview_backend_skia::SkiaTableRegistry;

let mut registry = SkiaTableRegistry::new();
nativeview_slider_skia::register(&mut registry);
```
