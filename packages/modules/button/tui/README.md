# `nativeview-button-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-button` (`nv.button`).

Paints standalone `Button` nodes onto `nativeview-backend-tui`'s `CellGrid` using the shared
variant palette from `nativeview_button::policy`, and provides a cell-multiple
`ButtonTuiMeasureHook` for `LaidOutScene`. Nodes with visual children defer (`return false`) so
composed `nativeview-ui::Button` trees render their own children.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_button_tui::register_on(&mut backend);
```
