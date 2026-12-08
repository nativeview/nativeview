# `nativeview-color-picker-skia`

Skia `SkiaTableSystem` leaf adapter (`ColorPickerSkiaSystem`) for `nativeview-color-picker` (`nv.color_picker`).

Paints a rounded swatch with an alpha checkerboard underlay when `alpha < 255`, fill rect, border, optional hex label when width is at least `100px`, dark-mode contrast, and disabled dimming with zero steady-state heap allocations. Also provides zero-allocation keyboard and pointer interaction helpers emitting `ColorPickerEvent::Change` and `ColorPickerEvent::Commit`.
