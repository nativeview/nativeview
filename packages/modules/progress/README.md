<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-progress`

[![crates.io](https://img.shields.io/crates/v/nativeview-progress.svg)](https://crates.io/crates/nativeview-progress)
[![docs.rs](https://docs.rs/nativeview-progress/badge.svg)](https://docs.rs/nativeview-progress)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/progress) · [API Reference](https://docs.rs/nativeview-progress) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/progress)

Determinate, indeterminate, and wall-clock timer progress indicators (`nv.progress`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-progress` defines the published [`Progress`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress) node table, deterministic fraction
math ([`Progress::compute_fraction`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=Progress%3A%3Acompute_fraction), [`ProgressRef::fraction_at`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressRef%3A%3Afraction_at)), the adaptive
[`ProgressTickHook`](https://docs.rs/nativeview-progress/latest/nativeview_progress/?search=ProgressTickHook) for timer-interval updates, and the opt-in `ProgressMeasureHook`
(`layout` feature) for intrinsic `120 × 8` logical px sizing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-progress-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-progress-light.svg">
  <img alt="nativeview-progress Determinate and Indeterminate Indicators" src="https://nativeview.org/assets/docs/module-progress-light.svg">
</picture>

## Quick Start

```rust
use nativeview_engine::{FrameTickHook, TickDemand};
use nativeview_progress::{Progress, ProgressTickHook, ProgressValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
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

    let mut hook = ProgressTickHook::with_epoch_offset_ms(1_700_000_000_000);
    let mut tx = store.tx();
    assert_eq!(hook.tick(&mut tx, 0.016, 0), TickDemand::Idle);
}
```

## Platform Support & Guides

Native host adapters render `nv.progress` on Web (`<progress>`), Skia, macOS (`NSProgressIndicator`),
iOS/visionOS (`UIProgressView` / `UIActivityIndicatorView`), SwiftUI (`ProgressView`), Android
Views (`ProgressBar`), Jetpack Compose (`LinearProgressIndicator`), Linux GTK4 (`GtkProgressBar`),
Qt (`QProgressBar` / `QQuickPaintedItem`), Windows (`msctls_progress32` / Direct2D), and Flutter
(`LinearProgressIndicator`).

See the [Progress module guide](https://nativeview.org/docs/modules/progress) for recipes,
`wasm32` clock wiring, accessibility details, and headless testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
