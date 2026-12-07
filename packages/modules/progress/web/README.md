# `nativeview-progress-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering standalone `nativeview-progress` (`nv.progress`)
nodes as native HTML `<progress>` elements across SSR and live `wasm32` DOM.

## Role & API

- Exports `ProgressWebSystem` (and `register`) implementing `WebTableSystem` for `Progress` (`nv.progress`).
- For standalone progress bars (`!has_visual_children`): emits `<progress>` with `max` and `value`
  for determinate / timer-interval rows, omits `value` for indeterminate rows, and emits `@layer nv-base`
  styles (static `nv-progress` plus hashed `nv-p-` tint rules for dark/light SSR polarity diffing)
  strictly below user `TypedStyle` (`@layer nv-s`).
- Defers tag and base styling when visual children exist.
- Supports `ProgressWebSystem::with_fixed_now(epoch_s)` for deterministic SSR and tests.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-progress`.
- Works cleanly on both native SSR and `wasm32-unknown-unknown` without panicking on clocks.

## Verification

```bash
cargo test -p nativeview-progress-web
```
