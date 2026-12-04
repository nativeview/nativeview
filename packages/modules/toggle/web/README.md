# `nativeview-toggle-web`

Thin Web (`nativeview-backend-web`) leaf adapter syncing semantic switch attributes for `nativeview-toggle`
`Toggle` nodes across SSR and live `wasm32` DOM without disturbing children.

## Role & API

- Exports `ToggleWebSystem` implementing `WebTableSystem` for `Toggle` (`nv.toggle`).
- Syncs `role="switch"`, `aria-checked`, `aria-disabled`, `aria-label`, and
  `data-nv-toggle-checked` while leaving the element tag and fallback children untouched so
  `nativeview-ui::Switch` works seamlessly when `nv.toggle` is attached as a semantic table.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-toggle`.
- Avoids emitting duplicate SSR ARIA attributes when core `Accessibility` already owns them.

## Verification

```bash
cargo test -p nativeview-toggle-web
```
