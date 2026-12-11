<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-time-picker-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-time-picker-tui.svg)](https://crates.io/crates/nativeview-time-picker-tui)
[![docs.rs](https://docs.rs/nativeview-time-picker-tui/badge.svg)](https://docs.rs/nativeview-time-picker-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-time-picker-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/time-picker/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-time-picker` (`nv.time_picker`).

Paints standalone [`TimePicker`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=TimePicker) triggers (`[ 14:30 ▾ ]`, `[ 2:30 PM ▾ ]`) with focused
hour/minute/second/AM-PM segment highlighting onto [`TuiPainter`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=TuiPainter) using the shared time math
from [`nativeview_time_picker`](https://docs.rs/nativeview-time-picker/latest/nativeview_time_picker/) and light/dark palette from
[`nativeview_time_picker::policy`](https://docs.rs/nativeview-time-picker/latest/nativeview_time_picker/?search=policy), sized to exact cell multiples via
[`TimePickerTuiMeasureHook`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=TimePickerTuiMeasureHook).

- Compact trigger renders `[ 14:30 ▾ ]` (24-hour) or `[ 2:30 PM ▾ ]` (12-hour, plus `:SS` when
  `step_seconds % 60 != 0`).
- Focused triggers highlight editable time segments (`Hour`, `Minute`, optional `Second`, and
  `AM`/`PM` period) with an accented active segment and underlined sibling segments, plus an
  expanded segment stepper panel when `Accessibility::expanded == True` and bounds `>= 14×5`
  cells.
- Exports [`TimeSegment`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=TimeSegment), [`step_time_segment`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=step_time_segment), [`paint_time_segments`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=paint_time_segments), and
  [`paint_time_stepper_popup`](https://docs.rs/nativeview-time-picker-tui/latest/nativeview_time_picker_tui/?search=paint_time_stepper_popup) for zero-allocation segment stepping and custom popover
  rendering.
- Defers (`return false`) whenever visual children exist.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_time_picker_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
