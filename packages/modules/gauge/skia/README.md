# `nativeview-gauge-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter painting `nativeview-gauge` `Gauge` nodes directly onto
Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `GaugeSkiaSystem` implementing `SkiaTableSystem` for `Gauge` (`nv.gauge`).
- Draws circular ring tracks + swept arcs (`Circular`, `CircularCapacity`) and rounded pill
  tracks + clipped fills (`Linear`, `LinearCapacity`) directly via `skia_safe::Canvas`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` has zero dependency on `nativeview-gauge`.
- Zero heap allocations on the `paint` hot path (verified with `nativeview_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nativeview-gauge-skia
```
