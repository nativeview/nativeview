# `nativeview-blur-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-blur` (`nv.blur_surface`).

## Overview

`BlurTuiSystem` paints in `PluginPaintPhase::BeforeBackground` so underlying terminal cells are
processed before the node's own background, borders, and children render sharp on top:

- Samples underlying cell background colors through `TuiPainter::bg_rgba_at` into reusable scratch
  buffers (zero steady-state heap allocations).
- Applies a separable 2D box blur whose radius scales with `BlurMaterial::blur_radius_px(intensity)`,
  desaturates toward luminance, blends a Light/Dark frosted-glass veil, and composites any optional
  `BlurSurface::tint` while respecting group opacity.
- Handles zero-intensity tint-only surfaces cleanly and leaves sharp foreground children readable.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(60, 20);
nativeview_blur_tui::register_on(&mut backend);
```
