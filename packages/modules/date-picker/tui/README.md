# `nativeview-date-picker-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-date-picker` (`nv.date_picker`).

Paints standalone `DatePicker` nodes onto `nativeview-backend-tui`'s `CellGrid` using the shared
date math from `nativeview-date-picker` and light/dark colors from `nativeview_date_picker::policy`,
with exact cell-multiple sizing via `DatePickerTuiMeasureHook`.

- Compact trigger renders `[ 2026-12-11 ▾ ]` (avoiding ambiguous-width emoji glyphs) with heavy
  focus framing, placeholder fallback, disabled dimming, and RTL chevron mirroring.
- Expanded or tall standalone nodes (`Accessibility::expanded == True` or bounds `>= 22×9` cells)
  paint a zero-allocation Monday-first calendar month grid (`Mo Tu We Th Fr Sa Su`) with month
  navigation arrows (`‹`/`›`), highlighted selected/today cells, and dimmed out-of-bounds days.
- Also exposes `paint_calendar_month` for direct reuse inside custom terminal popovers.
- Nodes with visual children defer (`return false`) so composed `nativeview-ui::DatePicker`
  popovers render their own children.

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_date_picker_tui::register_on(&mut backend);
```
