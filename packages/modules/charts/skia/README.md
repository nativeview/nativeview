# `nativeview-charts-skia`

Skia native plugin adapter (`SkiaTableSystem`) for `nativeview-charts` (`nv.chart`).

## Capabilities

- Paints `Bar`, `StackedBar` (vertical and horizontal), `Line`, `Area`, `Sparkline`, Bruls–Huizing–van Wijk squarified `Treemap`, and 2D `Heatmap` charts directly via Skia (`PluginCanvas`).
- Renders axis ticks, legends, threshold labels, treemap group pills, and tile/cell labels via `PluginCanvas::{measure_text, draw_text}` (`CosmicTextEngine` + `FontMgr` with bitmap fallback).
- Records into `PluginPictureCache` so warm frames replay with zero heap allocations (`CountingAlloc` verified).
