<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-text-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-text-tui.svg)](https://crates.io/crates/nativeview-date-text-tui)
[![docs.rs](https://docs.rs/nativeview-date-text-tui/badge.svg)](https://docs.rs/nativeview-date-text-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-text-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-text/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-date-text` (`nv.date_text`).

Formats [`DateText`](https://docs.rs/nativeview-date-text-tui/latest/nativeview_date_text_tui/?search=DateText) rows into [`StackTextBuf`](https://docs.rs/nativeview-date-text-tui/latest/nativeview_date_text_tui/?search=StackTextBuf) (zero heap allocations) and paints them onto
[`TuiPainter`](https://docs.rs/nativeview-date-text-tui/latest/nativeview_date_text_tui/?search=TuiPainter) honoring `Typography` color, font weight, font style, and horizontal alignment,
with cell-multiple intrinsic sizing via [`DateTextTuiMeasureHook`](https://docs.rs/nativeview-date-text-tui/latest/nativeview_date_text_tui/?search=DateTextTuiMeasureHook).

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_date_text_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
