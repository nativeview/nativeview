<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lottie-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-lottie-tui.svg)](https://crates.io/crates/nativeview-lottie-tui)
[![docs.rs](https://docs.rs/nativeview-lottie-tui/badge.svg)](https://docs.rs/nativeview-lottie-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-lottie-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/lottie/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-lottie-tui/latest/nativeview_lottie_tui/?search=TuiTableSystem) leaf adapter for `nativeview-lottie` (`nv.lottie`).

Evaluates each frame with zero steady-state heap allocations, rasterizes vector vertices onto
terminal cells with color fidelity (supporting slots, inherited text color, RTL mirroring,
gradients, and mattes), and idles at 0 Hz when paused, scrubbed, finished, or under reduced
motion.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
