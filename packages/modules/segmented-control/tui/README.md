# `nativeview-segmented-control-tui`

Terminal (`TuiBackend`) leaf adapter for `nv.segmented_control` (`nativeview-segmented-control`).

Registers [`SegmentedControlTuiSystem`] (`TuiTableSystem`) and
[`SegmentedControlTuiMeasureHook`] (cell-multiple intrinsic sizing) onto `TuiBackend`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_segmented_control_tui::register_on(&mut backend);
```

## Capabilities

- Compact single-row `[ Opt A │ Opt B │ Opt C ]` and multi-row bordered tab rendering
- Active selection fill with contrasting label ink, focus indicator, per-segment disabled dimming,
  custom `tint`, and RTL ordering
- Zero-allocation `hit_test_segment_cell` helper matching `segment_index_from_norm`
- Defers (`return false`) when visual children are present
