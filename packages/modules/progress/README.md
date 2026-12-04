# `nativeview-progress`

Pure-spec capability crate for determinate, indeterminate, and timer-interval progress bars:
the `Progress` (`nv.progress`) sparse `NvTable`.

## Role & API

- `Progress { value: f32, total: f32, indeterminate: bool, timer_start_s: i64, timer_end_s: i64, tint: Option<Rgba> }`
  publishes flat word-table rows read uniformly by Web, Skia, Apple, Android, and Windows hosts.
- `ProgressRef::fraction_at(now_epoch_s: i64) -> Option<f32>` returns `None` when indeterminate,
  interpolates `[timer_start_s, timer_end_s]` when `timer_end_s > timer_start_s`, or clamps
  `value / total` into `0.0..=1.0` for determinate progress.
- `ProgressRow` provides a value-compared write helper (`ProgressRow::write`).

## Invariants

- Pure specification crate with zero backend, Dioxus, `nativeview-ui`, or platform dependencies.
- Leaf backend adapters live in `web/` (`nativeview-progress-web`) and `skia/` (`nativeview-progress-skia`).

## Verification

```bash
cargo test -p nativeview-progress -p nativeview-progress-web -p nativeview-progress-skia
```
