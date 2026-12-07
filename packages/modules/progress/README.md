<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-progress`

[![crates.io](https://img.shields.io/crates/v/nativeview-progress.svg)](https://crates.io/crates/nativeview-progress)
[![docs.rs](https://docs.rs/nativeview-progress/badge.svg)](https://docs.rs/nativeview-progress)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-progress) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/progress)

Determinate, indeterminate, and timer-interval progress indicators (`nv.progress`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-progress` is a pure-spec capability module with zero backend or UI-kit dependencies.
It defines the published [`Progress`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress) word table (`#[derive(NvTable)]`), deterministic fraction
evaluation ([`Progress::compute_fraction`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress%3A%3Acompute_fraction), [`ProgressRef::fraction_at`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressRef%3A%3Afraction_at)), and the
zero-allocation [`ProgressTickHook`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressTickHook) that wakes frames on an adaptive cadence only while
timer-interval bars are active. Native rendering leaves (Skia, Web, Apple, Android, GTK, Qt,
Windows, and Flutter) consume this schema directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-progress-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-progress-light.svg">
  <img alt="nativeview-progress Determinate and Indeterminate Indicators" src="https://nativeview.org/assets/docs/module-progress-light.svg">
</picture>

## Quick Start

Author a [`Progress`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress) row into a `NodeStore`, evaluate its fraction at any timestamp, and drive
timer-interval updates with [`ProgressTickHook`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressTickHook):

```rust
use nativeview_engine::{FrameTickHook, TickDemand};
use nativeview_progress::{Progress, ProgressTickHook, ProgressValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let node = {
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    ProgressValue {
        value: 35.0,
        total: 100.0,
        tint: Some(Rgba::rgb(0, 122, 255)),
        ..ProgressValue::default()
    }
    .write(&mut tx, n);
    tx.commit_into(&mut changes);
    n
};

let row = store.try_row::<Progress>(node).expect("progress row");
assert_eq!(row.fraction_at(0), Some(0.35));

// Determinate progress bars require zero background ticks.
let mut hook = ProgressTickHook::with_epoch_offset_ms(1_700_000_000_000);
let mut tx = store.tx();
assert_eq!(hook.tick(&mut tx, 0.016, 0), TickDemand::Idle);
```

## Key Types

- [`Progress`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress) — published sparse `nv.progress` table schema supporting determinate values,
  indeterminate spinners, and `[timer_start_s, timer_end_s]` intervals with optional countdown.
- [`ProgressValue`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressValue) — owned authoring struct for writing a complete [`Progress`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress) row.
- [`ProgressRef`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressRef) — zero-copy row reader with [`ProgressRef::fraction_at`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressRef%3A%3Afraction_at) and
  [`ProgressRef::has_timer_interval`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressRef%3A%3Ahas_timer_interval).
- [`ProgressTickHook`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressTickHook) — zero-allocation `FrameTickHook` scheduling repaints for active
  timer-interval progress bars.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
