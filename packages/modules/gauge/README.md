<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gauge`

[![crates.io](https://img.shields.io/crates/v/nativeview-gauge.svg)](https://crates.io/crates/nativeview-gauge)
[![docs.rs](https://docs.rs/nativeview-gauge/badge.svg)](https://docs.rs/nativeview-gauge)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/gauge) · [API Reference](https://docs.rs/nativeview-gauge) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gauge)

Circular and linear bounded gauge primitives for **Native View Engine**.

`nativeview-gauge` defines the platform-agnostic [`Gauge`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=Gauge) (`nv.gauge`) sparse `NodeStore`
table, [`GaugeStyle`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeStyle) presentation variants, owned [`GaugeValue`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeValue) snapshots, and branch-safe
fraction normalization (`f64` span arithmetic, clamping, and `NaN`/degenerate-bound safety)
shared across Web, Skia, Apple (CoreGraphics / SwiftUI), Android (Views / Compose / RemoteViews),
Windows (Direct2D), Linux (GTK4), Qt 6, and Flutter renderers.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-gauge-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-gauge-light.svg">
  <img alt="nativeview-gauge Circular, Arc, and Linear Styles" src="https://nativeview.org/assets/docs/module-gauge-light.svg">
</picture>

## Quick Start

Normalize arbitrary ranges safely and author a [`Gauge`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=Gauge) row in [`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore):

```rust
use nativeview_gauge::{Gauge, GaugeStyle, GaugeValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    // Clamp and normalize values into [0.0, 1.0] (NaN / inverted bounds safely yield 0.0).
    assert_eq!(Gauge::normalize(72.0, 0.0, 100.0), 0.72);
    assert_eq!(Gauge::normalize(f32::NAN, 0.0, 100.0), 0.0);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    GaugeValue {
        value: 72.0,
        min: 0.0,
        max: 100.0,
        style: GaugeStyle::CircularCapacity,
        label: "Battery".into(),
        value_text: "72%".into(),
        tint: Some(Rgba::rgb(52, 199, 89)),
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Gauge>(node).expect("gauge row");
    assert!((row.normalized_fraction() - 0.72).abs() < 1e-6);
    assert!(row.style().is_circular());
}
```

## Key Types & Guides

- [`Gauge`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=Gauge) — Sparse `nv.gauge` table storing numeric bounds, presentation style, labels, and tint.
- [`GaugeValue`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeValue) / [`GaugeRef`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeRef) / [`GaugeMut`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeMut) — Generated owned snapshot, zero-copy reader, and fluent writer.
- [`GaugeStyle`](https://docs.rs/nativeview-gauge/latest/nativeview_gauge/?search=GaugeStyle) — Circular arc, circular capacity ring, linear bar, and linear capacity bar styles.
- Full platform matrix, `view!` recipes, and troubleshooting: [Gauge Guide](https://nativeview.org/docs/modules/gauge).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
