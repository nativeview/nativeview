# `nve-charts`

Pure-spec standalone data-visualization capability module (`packages/modules/charts`) with zero backend, Dioxus, `nve-ui`, or `serde_json` dependencies.

Defines:
- `Chart` (`#[derive(NveTable)]`, `nve.chart`, sparse, published)
- `ChartSpec` (`FlatResource`, `CHART_SPEC_CODEC_DESC` generating C++20, Swift 6, Java 11, Dart 3, and TypeScript decoders via `nve codegen abi`)
- `ChartPalette` (`FlatResource`, 14 semantic `Rgba` slots + `--nve-chart-*` CSS custom-property mapping)
- Deterministic pure-Rust nice-tick axis layout (`axes`), Bruls–Huizing–van Wijk nested squarified treemap layout (`treemap`), shared chart geometry (`geometry`), and dual-mode SVG emitter (`svg`: GitHub-safe standalone SVG + CSP-safe CSS-var interactive Web SVG).

## Platform Leaves

- `packages/modules/charts/web` (`nve-charts-web`) — `WebTableSystem` with deduplicated CSS variables, nested hover/focus crosshair rules, and 4-polarity SSR style diffing.
- `packages/modules/charts/skia` (`nve-charts-skia`) — `SkiaTableSystem` painting all chart kinds natively onto `PluginCanvas` + `PluginPictureCache`.
