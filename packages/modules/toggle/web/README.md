# `nve-toggle-web`

Thin Web (`nve-backend-web`) leaf adapter syncing semantic switch attributes for `nve-toggle`
`Toggle` nodes across SSR and live `wasm32` DOM without disturbing children.

## Role & API

- Exports `ToggleWebSystem` implementing `WebTableSystem` for `Toggle` (`nve.toggle`).
- Syncs `role="switch"`, `aria-checked`, `aria-disabled`, `aria-label`, and
  `data-nve-toggle-checked` while leaving the element tag and fallback children untouched so
  `nve-ui::Switch` works seamlessly when `nve.toggle` is attached as a semantic table.

## Invariants

- Leaf backend adapter only; `nve-backend-web` has zero dependency on `nve-toggle`.
- Avoids emitting duplicate SSR ARIA attributes when core `Accessibility` already owns them.

## Verification

```bash
cargo test -p nve-toggle-web
```
