# `nve-gauge-web`

Thin Web (`nve-backend-web`) leaf adapter rendering `nve-gauge` `Gauge` nodes across SSR and
live `wasm32` DOM.

## Role & API

- Exports `GaugeWebSystem` implementing `WebTableSystem` for `Gauge` (`nve.gauge`).
- Linear styles emit native `<meter min max value>` elements; circular styles emit an accessible
  `<div role="meter" aria-valuemin aria-valuemax aria-valuenow aria-label>` with an inline SVG ring.

## Invariants

- Leaf backend adapter only; `nve-backend-web` has zero dependency on `nve-gauge`.
- Escapes all user-supplied label and value text before emitting SSR or live inner HTML.

## Verification

```bash
cargo test -p nve-gauge-web
```
