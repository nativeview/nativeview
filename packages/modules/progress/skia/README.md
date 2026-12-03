# `nve-progress-skia`

Thin Skia (`nve-backend-skia`) leaf adapter painting `nve-progress` `Progress` bars directly onto
Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `ProgressSkiaSystem` implementing `SkiaTableSystem` for `Progress` (`nve.progress`).
- Paints a rounded pill track and clipped determinate fill bar (or centered indeterminate segment)
  with zero allocations per `paint`.

## Invariants

- Leaf backend adapter only; `nve-backend-skia` has zero dependency on `nve-progress`.
- Zero heap allocations on the `paint` hot path (verified with `nve_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nve-progress-skia
```
