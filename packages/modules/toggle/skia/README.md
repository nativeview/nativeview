# `nve-toggle-skia`

Thin Skia (`nve-backend-skia`) leaf adapter painting standalone `nve-toggle` `Toggle` switches
directly onto Skia canvases while deferring to fallback children when present.

## Role & API

- Exports `ToggleSkiaSystem` implementing `SkiaTableSystem` for `Toggle` (`nve.toggle`).
- Paints a rounded capsule track and thumb when the node has no children; returns `false`
  immediately when children exist so `nve-ui::Switch` renders its own visual subtree cleanly.

## Invariants

- Leaf backend adapter only; `nve-backend-skia` has zero dependency on `nve-toggle`.
- Zero heap allocations on the `paint` hot path (verified with `nve_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nve-toggle-skia
```
