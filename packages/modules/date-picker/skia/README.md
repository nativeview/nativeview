# `nativeview-date-picker-skia`

Skia `SkiaTableSystem` leaf adapter for `nativeview-date-picker` (`nv.date_picker`).

## Behavior

- Paints the rounded trigger box, ISO-8601 `YYYY-MM-DD` date text (formatted onto a stack `[u8; 10]` buffer with zero allocations) or muted placeholder text, and trailing calendar glyph (mirrored to the left in `Direction::Rtl`) when a `DatePicker` node has no visual children.
- Honors `tint`, explicit `Visual::background`, `Visual::border_width`, `Visual::border_radius(0.0)`, and `Interaction::disabled` via a single `canvas.save_layer_alpha_f` pass without double-applying explicit `Visual::opacity`.
- Defers (`return false`) when visual children exist.
