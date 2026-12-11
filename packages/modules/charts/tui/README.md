# `nativeview-charts-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-charts` (`nv.chart`).

## Overview

`ChartsTuiSystem` renders all seven `ChartKind` variants (`Bar`, `StackedBar`, `Line`, `Area`,
`Sparkline`, `Treemap`, and `Heatmap`) onto `nativeview-backend-tui`:

- Rasterizes plot geometry (bars, stacked bars, polylines, area fills, dashed series, reference
  lines, treemap groups/tiles with hatching and selection borders, and heatmap cells) via
  `tiny-skia` into `TuiPainter::paint_raster_keyed` (Kitty `U=1`, iTerm2, Sixel, or Unicode
  sub-cell blocks).
- Draws crisp terminal text overlays for titles, series legends, axis ticks, category labels, axis
  titles, and narrow-terminal fallbacks with contrast enforcement against the active palette.
- Caches rendered RGBA8 plot buffers and precomputed label stamps inside a bounded `SlabLru`
  (`ChartsTuiCache`) so steady-state repaints allocate zero bytes on the heap.
- Registers `ChartsTuiMeasureHook` to snap intrinsic chart dimensions to live terminal cell
  multiples queried from `LeafMeasureContext::text_measurer`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_charts_tui::register_on(&mut backend);
```
