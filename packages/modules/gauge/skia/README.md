# `nve-gauge-skia`

Thin Skia (`nve-backend-skia`) leaf adapter painting `nve-gauge` `Gauge` nodes directly onto
Skia canvases with zero hot-path heap allocations.

## Role & API

- Exports `GaugeSkiaSystem` implementing `SkiaTableSystem` for `Gauge` (`nve.gauge`).
- Draws circular ring tracks + swept arcs (`Circular`, `CircularCapacity`) and rounded pill
  tracks + clipped fills (`Linear`, `LinearCapacity`) directly via `skia_safe::Canvas`.

## Invariants

- Leaf backend adapter only; `nve-backend-skia` has zero dependency on `nve-gauge`.
- Zero heap allocations on the `paint` hot path (verified with `nve_test_support::CountingAlloc`).

## Verification

```bash
cargo test -p nve-gauge-skia
```
