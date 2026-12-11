# `nativeview-time-picker-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-time-picker` (`nv.time_picker`).

Paints standalone `TimePicker` nodes onto `nativeview-backend-tui`'s `CellGrid` using the shared
wall-clock math from `nativeview-time-picker` and light/dark colors from
`nativeview_time_picker::policy`, with exact cell-multiple sizing via `TimePickerTuiMeasureHook`.

- Compact trigger renders `[ 14:30 ▾ ]` (24-hour) or `[ 2:30 PM ▾ ]` (12-hour, plus `:SS` when
  `step_seconds % 60 != 0`).
- Focused triggers highlight editable time segments (`Hour`, `Minute`, optional `Second`, and
  `AM`/`PM` period) with an accented active segment and underlined sibling segments, plus an
  expanded segment stepper panel when `Accessibility::expanded == True` or bounds `>= 16×5`.
- Exports `TimeSegment`, `step_time_segment`, and `paint_time_segments` for zero-allocation
  segment stepping and custom popover rendering.
- Nodes with visual children defer (`return false`).

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_time_picker_tui::register_on(&mut backend);
```
