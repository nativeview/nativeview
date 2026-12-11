<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-slider-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-slider-tui.svg)](https://crates.io/crates/nativeview-slider-tui)
[![docs.rs](https://docs.rs/nativeview-slider-tui/badge.svg)](https://docs.rs/nativeview-slider-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-slider-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/slider/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-slider-tui/latest/nativeview_slider_tui/?search=TuiTableSystem) leaf adapter painting standalone [`Slider`](https://docs.rs/nativeview-slider-tui/latest/nativeview_slider_tui/?search=Slider) (`nv.slider`) controls onto
terminal cell grids with zero hot-path heap allocations.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_slider_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
