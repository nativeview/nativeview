# `nativeview-time-picker-skia`

Skia `SkiaTableSystem` leaf adapter (`TimePickerSkiaSystem`) for `nativeview-time-picker` (`nv.time_picker`).

Paints a rounded trigger box, formatted 12-hour or 24-hour wall-clock text (or muted placeholder text), and a trailing clock glyph (mirrored in RTL) using light/dark color-scheme colors from `TIME_PICKER_POLICY` and disabled dimming with zero steady-state heap allocations. Also provides zero-allocation keyboard and pointer helpers emitting `TimePickerEvent::Change`.
