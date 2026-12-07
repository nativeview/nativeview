# `nativeview-checkbox-skia`

Skia `SkiaTableSystem` leaf adapter for `nativeview-checkbox` (`nv.checkbox`).

## Behavior

- Paints a rounded square checkbox with a checkmark (`Checked`) or horizontal dash (`Indeterminate`) directly onto `PluginCanvas` with zero heap allocations on the paint hot path.
- Insets drawing by explicit `Layout` padding and `Visual::border_width`, respects `tint`, explicit `Visual::background` / `Visual::border_radius`, and lets the compositor apply explicit `Visual::opacity` once.
- Watches `Visual`, `Interaction`, and `Layout` for automatic repaint invalidation, and defers (`return false`) whenever visual children exist.

## Registration

```rust
use nativeview_backend_skia::SkiaTableRegistry;

let mut registry = SkiaTableRegistry::new();
nativeview_checkbox_skia::register(&mut registry);
```
