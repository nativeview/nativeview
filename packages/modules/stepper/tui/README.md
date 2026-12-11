<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-stepper-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-stepper-tui.svg)](https://crates.io/crates/nativeview-stepper-tui)
[![docs.rs](https://docs.rs/nativeview-stepper-tui/badge.svg)](https://docs.rs/nativeview-stepper-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-stepper-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/stepper/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-stepper-tui/latest/nativeview_stepper_tui/?search=TuiTableSystem) leaf adapter painting standalone [`Stepper`](https://docs.rs/nativeview-stepper-tui/latest/nativeview_stepper_tui/?search=Stepper) (`nv.stepper`) controls
as compact `[-] value [+]` cell chrome with zero hot-path heap allocations.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_stepper_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
