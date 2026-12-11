<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-button-tui.svg)](https://crates.io/crates/nativeview-button-tui)
[![docs.rs](https://docs.rs/nativeview-button-tui/badge.svg)](https://docs.rs/nativeview-button-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-button` (`nv.button`).

Paints standalone [`Button`](https://docs.rs/nativeview-button-tui/latest/nativeview_button_tui/?search=Button) nodes onto [`TuiPainter`](https://docs.rs/nativeview-button-tui/latest/nativeview_button_tui/?search=TuiPainter) using the shared color policy from
[`nativeview_button::policy`](https://docs.rs/nativeview-button/latest/nativeview_button/?search=policy) and sizes them to exact cell multiples via
[`ButtonTuiMeasureHook`](https://docs.rs/nativeview-button-tui/latest/nativeview_button_tui/?search=ButtonTuiMeasureHook). Defers (`return false`) whenever visual children exist so composed
`nativeview-ui::Button` trees render their own children.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_button_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
