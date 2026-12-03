# `nve-progress-web`

Thin Web (`nve-backend-web`) leaf adapter rendering `nve-progress` `Progress` nodes as semantic
HTML `<progress>` elements across SSR and live `wasm32` DOM.

## Role & API

- Exports `ProgressWebSystem` implementing `WebTableSystem` for `Progress` (`nve.progress`).
- Syncs `value` and `max` for determinate / timer-interval rows and omits/removes `value` for
  indeterminate rows (matching the HTML `<progress>` specification).
- Supports `ProgressWebSystem::with_fixed_now(epoch_s)` for deterministic SSR and tests.

## Invariants

- Leaf backend adapter only; `nve-backend-web` has zero dependency on `nve-progress`.
- Works cleanly on both native SSR and `wasm32-unknown-unknown` without panicking on clocks.

## Verification

```bash
cargo test -p nve-progress-web
```
