# `nativeview-select-skia`

Skia `SkiaTableSystem` leaf adapter for `nativeview-select` (`nv.select`).

## Behavior

- Paints the rounded trigger box, selected option label (or muted placeholder text), and trailing downward chevron (mirrored to the left in `Direction::Rtl`) when a `Select` node has no visual children.
- Honors `tint`, explicit `Visual::background`, `Visual::border_width`, `Visual::border_radius(0.0)`, and `Interaction::disabled` via a single `canvas.save_layer_alpha_f` pass without double-applying explicit `Visual::opacity`.
- Defers (`return false`) when visual children exist.
