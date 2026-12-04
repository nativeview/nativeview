# `nativeview-progress-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-progress` `Progress` nodes as semantic
HTML `<progress>` elements across SSR and live `wasm32` DOM.

## Role & API

- Exports `ProgressWebSystem` implementing `WebTableSystem` for `Progress` (`nv.progress`).
- Syncs `value` and `max` for determinate / timer-interval rows and omits/removes `value` for
  indeterminate rows (matching the HTML `<progress>` specification).
- Supports `ProgressWebSystem::with_fixed_now(epoch_s)` for deterministic SSR and tests.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-progress`.
- Works cleanly on both native SSR and `wasm32-unknown-unknown` without panicking on clocks.

## Verification

```bash
cargo test -p nativeview-progress-web
```
