# `nativeview-toggle-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter painting standalone `nativeview-toggle` (`nv.toggle`)
switches directly onto Skia canvases while deferring to visual children when present.

## Role & API

- Exports `ToggleSkiaSystem` (and `register`) implementing `SkiaTableSystem` for `Toggle` (`nv.toggle`).
- Paints a rounded capsule track and thumb inset by explicit `Layout` padding and `Visual::border_width`
  when the node has no visual children (ignoring `Display::None` children), honors `Interaction::disabled`
  without double-applying explicit `Visual::opacity`, and returns `false` when visual children exist so
  `nativeview-ui::Switch` renders its own subtree cleanly.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero dependency on `nativeview-toggle`.
- Zero heap allocations on the `paint` hot path (verified with `nativeview_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nativeview-toggle-skia
```
