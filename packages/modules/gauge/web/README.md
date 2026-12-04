# `nativeview-gauge-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-gauge` `Gauge` nodes across SSR and
live `wasm32` DOM.

## Role & API

- Exports `GaugeWebSystem` implementing `WebTableSystem` for `Gauge` (`nv.gauge`).
- Linear styles emit native `<meter min max value>` elements; circular styles emit an accessible
  `<div role="meter" aria-valuemin aria-valuemax aria-valuenow aria-label>` with an inline SVG ring.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-gauge`.
- Escapes all user-supplied label and value text before emitting SSR or live inner HTML.

## Verification

```bash
cargo test -p nativeview-gauge-web
```
