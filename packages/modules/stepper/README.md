<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-stepper`

[![crates.io](https://img.shields.io/crates/v/nativeview-stepper.svg)](https://crates.io/crates/nativeview-stepper)
[![docs.rs](https://docs.rs/nativeview-stepper/badge.svg)](https://docs.rs/nativeview-stepper)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/stepper) · [API Reference](https://docs.rs/nativeview-stepper) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/stepper)

Semantic native stepper primitive (`nv.stepper`), [`StepperEvent`](https://docs.rs/nativeview-stepper/latest/nativeview_stepper/?search=StepperEvent) ABI, bounded/wrapping step
math, single-source default theme policy ([`policy::STEPPER_POLICY`](https://docs.rs/nativeview-stepper/latest/nativeview_stepper/?search=policy%3A%3ASTEPPER_POLICY)), and opt-in intrinsic
layout measurement (`StepperMeasureHook` behind `feature = "layout"`).

# Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_stepper::{
    Stepper, StepperEvent, StepperEventBufExt, StepperValue, step_stepper_value,
    stepper_event_value,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

StepperValue {
    value: 2.0,
    min: 0.0,
    max: 10.0,
    step: 1.0,
    wraps: false,
    disabled: false,
    label: "Quantity".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.edit::<Stepper>(node).listen(StepperEvent::Change);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<Stepper>(node).expect("stepper row");
let next = step_stepper_value(row.value(), row.min(), row.max(), row.step(), row.wraps(), 1)
    .expect("stepped value");
assert_eq!(next, 3.0);

let mut events = EventBatchBuf::new();
events.push_stepper_change(SurfaceId::ROOT, node, TimestampUs(100), next);
let validated = events.as_validated();
assert_eq!(
    stepper_event_value(&validated.get(0).unwrap()),
    Some((StepperEvent::Change, 3.0))
);
```

# Platform Support & Guides

Host adapters cover macOS (`NSStepper`), iOS/visionOS (`UIStepper`), SwiftUI, Web/SSR, Skia,
Windows (Win32 + Direct2D), GTK4, Qt Widgets/Quick, Android Views, Jetpack Compose, Flutter,
and headless Rust tests. See `docs/index.mdx` for full guides, recipes, and platform details.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
