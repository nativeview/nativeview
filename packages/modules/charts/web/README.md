# `nativeview-charts-web`

Web DOM & SSR adapter (`WebTableSystem`) for `nativeview-charts` (`nv.chart`).

- `owns_children() -> true` so hydration and live commits preserve plugin-rendered SVG cleanly (`data-nv-html-hash` zero-clobber hydration).
- `resolve_style` emits deduplicated `--nv-chart-*` CSS custom properties and nested hover/focus crosshair/tile rules via `StyleSheetCache` (zero inline `<style>`, strict CSP nonce compliant, 4-polarity SSR diffable).
- `write_ssr_inner` and `commit_node` emit semantic `<svg role="img">` via `nativeview_charts::write_web_svg_inner`.
