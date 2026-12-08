# `nativeview-stepper-skia`

Skia `SkiaTableSystem` leaf adapter (`StepperSkiaSystem`) for `nativeview-stepper` (`nv.stepper`).

Paints a rounded split pill (`− | +`), vertical center divider, light/dark colors via `PluginCanvas::is_dark_color_scheme()`, per-half boundary dimming when at `min`/`max` with `!wraps`, RTL ordering, and disabled dimming with zero steady-state heap allocations. Also provides zero-allocation RTL-aware hit-testing and keyboard/pointer dispatch helpers.
