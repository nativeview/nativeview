# `nativeview-checkbox-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-checkbox` (`nv.checkbox`).

Paints standalone tri-state `Checkbox` nodes (`[ ]`, `[✓]`, `[─]`, plus optional inline label)
onto `nativeview-backend-tui`'s `CellGrid` reusing colors from `nativeview_checkbox::policy`,
with a cell-multiple `CheckboxTuiMeasureHook`. Defers (`return false`) when visual children exist.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_checkbox_tui::register_on(&mut backend);
```
