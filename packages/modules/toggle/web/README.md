# `nativeview-toggle-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering standalone `nativeview-toggle` (`nv.toggle`)
nodes as native `<input type="checkbox" role="switch">` controls across SSR and live `wasm32` DOM,
while staying non-destructive for composite switches with visual children.

## Role & API

- Exports `ToggleWebSystem` (and `register`) implementing `WebTableSystem` for `Toggle` (`nv.toggle`).
- For standalone switches (`!has_visual_children`): emits `<input type="checkbox" role="switch">`
  with `checked`, `disabled`, `aria-checked`, `aria-label`, `data-nv-toggle-checked`, live `wasm32`
  `HtmlInputElement` `.checked`/`.disabled` IDL sync, controlled click `preventDefault()`, and
  `@layer nv-base` styles (static `nv-toggle`/`nv-toggle-dis` plus hashed `nv-t-` tint rules for
  dark/light SSR polarity diffing) strictly below user `TypedStyle` (`@layer nv-s`).
- For composite switches (`has_visual_children`, e.g. `nativeview-ui::Switch`): leaves the element
  tag and fallback children untouched while syncing ARIA and `data-nv-toggle-*` attributes.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-toggle`.
- Avoids emitting duplicate SSR ARIA attributes when core `Accessibility` or `Interaction` already owns them.

## Verification

```bash
cargo test -p nativeview-toggle-web
```
