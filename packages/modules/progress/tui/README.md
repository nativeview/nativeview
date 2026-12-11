<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-progress-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-progress-tui.svg)](https://crates.io/crates/nativeview-progress-tui)
[![docs.rs](https://docs.rs/nativeview-progress-tui/badge.svg)](https://docs.rs/nativeview-progress-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-progress-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/progress/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-progress-tui/latest/nativeview_progress_tui/?search=TuiTableSystem) leaf adapter painting determinate and indeterminate [`Progress`](https://docs.rs/nativeview-progress-tui/latest/nativeview_progress_tui/?search=Progress)
(`nv.progress`) bars onto terminal cell grids with eighth-cell sub-block precision and zero
hot-path heap allocations.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_progress_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
