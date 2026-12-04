# `nativeview-progress-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter painting `nativeview-progress` `Progress` bars directly onto
Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `ProgressSkiaSystem` implementing `SkiaTableSystem` for `Progress` (`nv.progress`).
- Paints a rounded pill track and clipped determinate fill bar (or centered indeterminate segment)
  with zero allocations per `paint`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero dependency on `nativeview-progress`.
- Zero heap allocations on the `paint` hot path (verified with `nativeview_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nativeview-progress-skia
```
