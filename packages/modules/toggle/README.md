# `nativeview-toggle`

Pure-spec capability crate for semantic boolean toggle switches: the `Toggle` (`nv.toggle`)
sparse `NvTable`.

## Role & API

- `Toggle { checked: bool, disabled: bool, label: Str, tint: Option<Rgba> }` publishes every
  field needed by native hosts and widget lowerers in O(1) without inspecting fallback children.
- `ToggleRow` provides a value-compared write helper (`ToggleRow::write`) for zero-churn updates.

## Invariants

- Pure specification crate with zero backend, Dioxus, `nativeview-ui`, or platform dependencies.
- Leaf backend adapters live in `web/` (`nativeview-toggle-web`) and `skia/` (`nativeview-toggle-skia`).

## Verification

```bash
cargo test -p nativeview-toggle -p nativeview-toggle-web -p nativeview-toggle-skia
```
