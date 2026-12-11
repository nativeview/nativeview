<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-segmented-control-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-segmented-control-tui.svg)](https://crates.io/crates/nativeview-segmented-control-tui)
[![docs.rs](https://docs.rs/nativeview-segmented-control-tui/badge.svg)](https://docs.rs/nativeview-segmented-control-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-segmented-control-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/segmented-control/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-segmented-control-tui/latest/nativeview_segmented_control_tui/?search=TuiTableSystem) leaf adapter painting standalone [`SegmentedControl`](https://docs.rs/nativeview-segmented-control-tui/latest/nativeview_segmented_control_tui/?search=SegmentedControl)
(`nv.segmented_control`) controls onto terminal cell grids with zero hot-path allocations.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_segmented_control_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
