<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-glass-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-glass-tui.svg)](https://crates.io/crates/nativeview-glass-tui)
[![docs.rs](https://docs.rs/nativeview-glass-tui/badge.svg)](https://docs.rs/nativeview-glass-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-glass-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/glass/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-glass-tui/latest/nativeview_glass_tui/?search=TuiTableSystem) leaf adapter for `nativeview-glass` (`nv.glass`).

Runs in [`PluginPaintPhase::BeforeBackground`](https://docs.rs/nativeview-glass-tui/latest/nativeview_glass_tui/?search=PluginPaintPhase%3A%3ABeforeBackground), sampling the underlying terminal cell
backgrounds, applying a zero-allocation separable blur + luminous glass wash + optional tint +
subtle top-left specular rim brightening so terminal UIs preserve crisp glass card contrast.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
