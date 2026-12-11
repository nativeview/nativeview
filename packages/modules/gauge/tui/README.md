# `nativeview-gauge-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-gauge` (`nv.gauge`).

## Overview

`GaugeTuiSystem` renders all four `GaugeStyle` variants (`Circular`, `CircularCapacity`, `Linear`,
and `LinearCapacity`) onto `nativeview-backend-tui`:

- Rasterizes anti-aliased circular rings/arcs and rounded capsule linear bars through `tiny-skia`
  into `TuiPainter::paint_raster_keyed` (Kitty `U=1`, iTerm2, Sixel, or Unicode sub-cell blocks).
- Overlays crisp terminal text for `label` and `value_text` with contrast enforcement and falls
  back cleanly to compact Unicode ring/block indicators in narrow bounds.
- Caches rendered RGBA8 gauge buffers in a bounded `SlabLru` (`GaugeTuiCache`) so steady-state
  repaints perform zero heap allocations.
- Registers `GaugeTuiMeasureHook` to snap intrinsic gauge sizes to live terminal cell multiples
  queried from `LeafMeasureContext::text_measurer`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(40, 10);
nativeview_gauge_tui::register_on(&mut backend);
```
