<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-select-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-select-tui.svg)](https://crates.io/crates/nativeview-select-tui)
[![docs.rs](https://docs.rs/nativeview-select-tui/badge.svg)](https://docs.rs/nativeview-select-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-select-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/select/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-select` (`nv.select`).

Paints standalone [`Select`](https://docs.rs/nativeview-select-tui/latest/nativeview_select_tui/?search=Select) nodes onto [`TuiPainter`](https://docs.rs/nativeview-select-tui/latest/nativeview_select_tui/?search=TuiPainter) using the shared light/dark color
policy from [`nativeview_select::policy`](https://docs.rs/nativeview-select/latest/nativeview_select/?search=policy) and sizes them to exact cell multiples via
[`SelectTuiMeasureHook`](https://docs.rs/nativeview-select-tui/latest/nativeview_select_tui/?search=SelectTuiMeasureHook).

- Compact trigger renders `[ Selected Option ▾ ]` (or `[ Selected Option ▴ ]` when
  `Accessibility::expanded` is `AriaTriState::True`), with focus framing, disabled dimming,
  RTL chevron mirroring, and clipped wide-character truncation.
- Expanded standalone nodes (`Accessibility::expanded == True` and height `>= 4` rows) paint
  a bordered inline option list with scroll windowing and disabled-option styling.
- Defers (`return false`) whenever visual children exist so composed `nativeview-ui::Select`
  trees (including `OverlayLayer::Popover` listboxes) render directly.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_select_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
