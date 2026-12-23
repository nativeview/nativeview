# `nativeview-glass-web`

Web DOM and SSR `WebTableSystem` leaf for `nativeview-glass` (`nv.glass`).

Emits CSS `backdrop-filter` rules and Chromium SVG displacement-map lens filters for Liquid Glass surfaces and containers, with zero DOM read-back during live reconciliation.

## Integration

- Register `GlassWebSystem::new()` on `WebBackend` via `register_table_system`.
- Supports both SSR inline style output and live `wasm32` DOM decoration sync.
