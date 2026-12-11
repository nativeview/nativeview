<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-toggle-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-toggle-tui.svg)](https://crates.io/crates/nativeview-toggle-tui)
[![docs.rs](https://docs.rs/nativeview-toggle-tui/badge.svg)](https://docs.rs/nativeview-toggle-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-toggle-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/toggle/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-toggle` (`nv.toggle`).

Paints standalone [`Toggle`](https://docs.rs/nativeview-toggle-tui/latest/nativeview_toggle_tui/?search=Toggle) switches (`(○─)` off / `(─●)` on, plus optional label) onto
[`TuiPainter`](https://docs.rs/nativeview-toggle-tui/latest/nativeview_toggle_tui/?search=TuiPainter) and sizes them to exact cell multiples via [`ToggleTuiMeasureHook`](https://docs.rs/nativeview-toggle-tui/latest/nativeview_toggle_tui/?search=ToggleTuiMeasureHook). Defers
(`return false`) whenever visual children exist.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_toggle_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
