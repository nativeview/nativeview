# `nve-charts-web`

Web DOM & SSR adapter (`WebTableSystem`) for `nve-charts` (`nve.chart`).

- `owns_children() -> true` so hydration and live commits preserve plugin-rendered SVG cleanly (`data-nve-html-hash` zero-clobber hydration).
- `resolve_style` emits deduplicated `--nve-chart-*` CSS custom properties and nested hover/focus crosshair/tile rules via `StyleSheetCache` (zero inline `<style>`, strict CSP nonce compliant, 4-polarity SSR diffable).
- `write_ssr_inner` and `commit_node` emit semantic `<svg role="img">` via `nve_charts::write_web_svg_inner`.
