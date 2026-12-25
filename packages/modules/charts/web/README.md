<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts-web.svg)](https://crates.io/crates/nativeview-charts-web)
[![docs.rs](https://docs.rs/nativeview-charts-web/badge.svg)](https://docs.rs/nativeview-charts-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-charts-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts/web)

Web DOM & SSR adapter for `nativeview-charts` (`WebTableSystem`).

Emits CSP-safe semantic `<svg>` referencing `--nv-chart-*` CSS custom properties
contributed through `StyleSheetCache` (zero inline `<style>` tags, 4-polarity SSR diffable),
with discrete zero-JS hover/focus crosshair bands and keyboard-focusable treemap/heatmap tiles.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
