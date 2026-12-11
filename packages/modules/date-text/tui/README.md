# `nativeview-date-text-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-date-text` (`nv.date_text`).

Formats live countdowns, timers, relative durations, signed offsets, UTC times, UTC dates, and
verbatim fallbacks using `nativeview_date_text::StackTextBuf`, paints them onto
`nativeview-backend-tui`'s `CellGrid` honoring `Typography` color, weight, slant, and alignment,
and provides a cell-multiple `DateTextTuiMeasureHook` for `LaidOutScene`.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_date_text_tui::register_on(&mut backend);
```
