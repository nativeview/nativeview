# `nativeview-toggle-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-toggle` (`nv.toggle`).

Paints standalone `Toggle` switches (`(○─)` off / `(─●)` on, plus optional inline label) onto
`nativeview-backend-tui`'s `CellGrid` with a cell-multiple `ToggleTuiMeasureHook`. Defers
(`return false`) when visual children exist.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_toggle_tui::register_on(&mut backend);
```
