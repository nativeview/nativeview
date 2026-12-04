# `nativeview-gauge`

Pure-spec capability crate for bounded value gauges: the `Gauge` (`nv.gauge`) sparse `NvTable`
and `GaugeStyle` (`Circular`, `CircularCapacity`, `Linear`, `LinearCapacity`) word enum.

## Role & API

- `Gauge { value: f32, min: f32, max: f32, style: GaugeStyle, label: Str, value_text: Str, tint: Option<Rgba> }`
  publishes flat word-table rows read uniformly by Web, Skia, Apple, Android, and Windows hosts.
- `Gauge::normalize(value, min, max)` and `GaugeRef::normalized_fraction(&self)` compute a finite,
  clamped `0.0..=1.0` ratio that safely returns `0.0` for `NaN`, infinities, or `max <= min`.
- `GaugeRow` provides a value-compared write helper (`GaugeRow::write`) for zero-churn updates.

## Invariants

- Pure specification crate with zero backend, Dioxus, `nativeview-ui`, or platform dependencies.
- Leaf backend adapters live in `web/` (`nativeview-gauge-web`) and `skia/` (`nativeview-gauge-skia`).

## Verification

```bash
cargo test -p nativeview-gauge -p nativeview-gauge-web -p nativeview-gauge-skia
```
