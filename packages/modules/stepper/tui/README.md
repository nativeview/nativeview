# `nativeview-stepper-tui`

Terminal (`TuiBackend`) leaf adapter for `nv.stepper` (`nativeview-stepper`).

Registers [`StepperTuiSystem`] (`TuiTableSystem`) and [`StepperTuiMeasureHook`] (cell-multiple
intrinsic sizing) onto `TuiBackend`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_stepper_tui::register_on(&mut backend);
```

## Capabilities

- Compact `[-] value [+]` cell chrome (with `[-|+]` narrow fallback)
- Per-half disabled dimming at `min`/`max` when `!wraps`, RTL half ordering, and focus highlight
- Zero-allocation stack number formatting and `hit_test_stepper_cell` helper
- Defers (`return false`) when visual children are present
