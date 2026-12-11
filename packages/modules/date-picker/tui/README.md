<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-picker-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-picker-tui.svg)](https://crates.io/crates/nativeview-date-picker-tui)
[![docs.rs](https://docs.rs/nativeview-date-picker-tui/badge.svg)](https://docs.rs/nativeview-date-picker-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-picker-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-picker/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-date-picker` (`nv.date_picker`).

Paints standalone [`DatePicker`](https://docs.rs/nativeview-date-picker-tui/latest/nativeview_date_picker_tui/?search=DatePicker) triggers (`[ 2026-12-11 ▾ ]`) and Monday-first calendar month
grids onto [`TuiPainter`](https://docs.rs/nativeview-date-picker-tui/latest/nativeview_date_picker_tui/?search=TuiPainter) using the shared date math from [`nativeview_date_picker`](https://docs.rs/nativeview-date-picker/latest/nativeview_date_picker/) and color
policy from [`nativeview_date_picker::policy`](https://docs.rs/nativeview-date-picker/latest/nativeview_date_picker/?search=policy), sized to exact cell multiples via
[`DatePickerTuiMeasureHook`](https://docs.rs/nativeview-date-picker-tui/latest/nativeview_date_picker_tui/?search=DatePickerTuiMeasureHook).

- Compact trigger renders `[ 2026-12-11 ▾ ]` with focus framing, placeholder fallback,
  disabled dimming, and RTL chevron mirroring.
- Expanded standalone nodes (`Accessibility::expanded == True` and bounds `>= 22×10` cells)
  paint a zero-allocation Monday-first calendar month grid (`Mo Tu We Th Fr Sa Su`) with month
  navigation arrows (`‹`/`›`), highlighted selected/today cells, and dimmed out-of-bounds days.
- Exports [`paint_calendar_month`](https://docs.rs/nativeview-date-picker-tui/latest/nativeview_date_picker_tui/?search=paint_calendar_month) for direct reuse inside custom terminal popovers.
- Defers (`return false`) whenever visual children exist so composed `nativeview-ui::DatePicker`
  popovers render their own children.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_date_picker_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
