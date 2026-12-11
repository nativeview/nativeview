# `nativeview-select-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-select` (`nv.select`).

Paints standalone `Select` nodes onto `nativeview-backend-tui`'s `CellGrid` using the shared
light/dark palette from `nativeview_select::policy`, and provides a cell-multiple
`SelectTuiMeasureHook` for `LaidOutScene`.

- Compact trigger renders `[ Selected Option ▾ ]` (or `[ Selected Option ▴ ]` when
  `Accessibility::expanded` is `AriaTriState::True`), with heavy focus framing, disabled dimming,
  RTL chevron mirroring, and clipped wide-character truncation.
- Expanded standalone nodes (`Accessibility::expanded == True` with height `>= 4` rows) paint a
  bordered inline option list with scroll windowing and disabled-option styling.
- Nodes with visual children defer (`return false`) so composed `nativeview-ui::Select` triggers
  and `OverlayLayer::Popover` listboxes render their own children.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_select_tui::register_on(&mut backend);
```
