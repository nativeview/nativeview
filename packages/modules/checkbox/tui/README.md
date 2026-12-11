<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-checkbox-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-checkbox-tui.svg)](https://crates.io/crates/nativeview-checkbox-tui)
[![docs.rs](https://docs.rs/nativeview-checkbox-tui/badge.svg)](https://docs.rs/nativeview-checkbox-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-checkbox-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/checkbox/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-checkbox` (`nv.checkbox`).

Paints standalone tri-state [`Checkbox`](https://docs.rs/nativeview-checkbox-tui/latest/nativeview_checkbox_tui/?search=Checkbox) nodes (`[ ]`, `[✓]`, `[─]` plus optional label) onto
[`TuiPainter`](https://docs.rs/nativeview-checkbox-tui/latest/nativeview_checkbox_tui/?search=TuiPainter) using the shared color policy from [`nativeview_checkbox::policy`](https://docs.rs/nativeview-checkbox/latest/nativeview_checkbox/?search=policy) and sizes
them to exact cell multiples via [`CheckboxTuiMeasureHook`](https://docs.rs/nativeview-checkbox-tui/latest/nativeview_checkbox_tui/?search=CheckboxTuiMeasureHook). Defers (`return false`) whenever
visual children exist.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_checkbox_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
