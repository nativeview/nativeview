# `nativeview-slider-tui`

Terminal (`TuiBackend`) leaf adapter for `nv.slider` (`nativeview-slider`).

Registers [`SliderTuiSystem`] (`TuiTableSystem`) and [`SliderTuiMeasureHook`] (cell-multiple
intrinsic sizing) onto `TuiBackend`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_slider_tui::register_on(&mut backend);
```

## Capabilities

- Horizontal (LTR and RTL) and vertical cell track rendering (`━━━●───` / `┃`/`│`)
- Focus, disabled, and custom `tint` styling derived from `nativeview_slider::policy`
- Cell-to-fraction pointer helper (`slider_fraction_at_cell`) for click/drag hit mapping
- Defers (`return false`) when visual children are present
