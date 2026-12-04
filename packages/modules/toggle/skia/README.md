# `nativeview-toggle-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter painting standalone `nativeview-toggle` `Toggle` switches
directly onto Skia canvases while deferring to fallback children when present.

## Role & API

- Exports `ToggleSkiaSystem` implementing `SkiaTableSystem` for `Toggle` (`nv.toggle`).
- Paints a rounded capsule track and thumb when the node has no children; returns `false`
  immediately when children exist so `nativeview-ui::Switch` renders its own visual subtree cleanly.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero dependency on `nativeview-toggle`.
- Zero heap allocations on the `paint` hot path (verified with `nativeview_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nativeview-toggle-skia
```
