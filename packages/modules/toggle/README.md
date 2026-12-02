# `nve-toggle`

Pure-spec capability crate for semantic boolean toggle switches: the `Toggle` (`nve.toggle`)
sparse `NveTable`.

## Role & API

- `Toggle { checked: bool, disabled: bool, label: Str, tint: Option<Rgba> }` publishes every
  field needed by native hosts and widget lowerers in O(1) without inspecting fallback children.
- `ToggleRow` provides a value-compared write helper (`ToggleRow::write`) for zero-churn updates.

## Invariants

- Pure specification crate with zero backend, Dioxus, `nve-ui`, or platform dependencies.
- Leaf backend adapters live in `web/` (`nve-toggle-web`) and `skia/` (`nve-toggle-skia`).

## Verification

```bash
cargo test -p nve-toggle -p nve-toggle-web -p nve-toggle-skia
```
