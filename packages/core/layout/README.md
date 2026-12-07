<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-layout`

[![crates.io](https://img.shields.io/crates/v/nativeview-layout.svg)](https://crates.io/crates/nativeview-layout)
[![docs.rs](https://docs.rs/nativeview-layout/badge.svg)](https://docs.rs/nativeview-layout)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-layout) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/layout)

Shared `NodeStore` layout engine, CSS stacking/scroll/overlay/focus scene graph, paragraph
compilation, and visual inspector primitives for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture Overview" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate. Depend on `nativeview-layout` directly when implementing custom [`StoreLayoutEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=StoreLayoutEngine)
backends (e.g., Yoga), custom [`TextMeasurer`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=TextMeasurer) or [`ScrollPhysicsEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=ScrollPhysicsEngine) integrations, or
renderer/host runtimes built around [`LaidOutScene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=LaidOutScene).

## Quick Start

Build a tree in [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore), commit it into a [`LaidOutScene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=LaidOutScene) backed by
[`TaffyStoreLayout`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=TaffyStoreLayout), and query resolved layout rectangles:

```rust
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();

let child = {
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column)
        .padding_top(Length::points(16.0))
        .padding_left(Length::points(16.0));
    let child = tx.create();
    tx.append_child(NodeId::ROOT, child);
    tx.edit::<Layout>(child)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.commit_into(&mut changes);
    child
};

let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
scene.set_viewport(Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 });
let outcome = scene.commit_frame(&store, &changes);
assert!(outcome.layout_ran);

let rect = scene.layout_of(child).expect("child laid out");
assert_eq!((rect.x, rect.y, rect.width, rect.height), (16.0, 16.0, 120.0, 40.0));
```

## Architecture & Key Modules

- [`LaidOutScene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=LaidOutScene) — Per-surface laid-out view combining a [`StoreLayoutEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=StoreLayoutEngine), viewport,
  [`TextMeasurer`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=TextMeasurer), scroll offsets & [`ScrollPhysicsEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=ScrollPhysicsEngine), top-layer [`OverlayState`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=OverlayState),
  CSS 2.1 Appendix E [`StackingPlan`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=StackingPlan), hit-testing, and [`FocusTraversalPolicy`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=FocusTraversalPolicy).
- [`TaffyStoreLayout`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=TaffyStoreLayout) — Default incremental Taffy 0.16 layout engine operating directly over
  `NodeStore` word columns with zero tree copies.
- [`ParagraphStore`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=ParagraphStore) — Zero-allocation steady-state inline paragraph compiler and run slabs.
- [`overlay`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=overlay) — Pure-Rust anchored overlay flip/shift/auto-size solver and submenu safe-polygon
  hover corridor math.
- [`inspector`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=inspector) — Backend-agnostic box-model edges, stacking-reason diagnostics, layout
  warnings, and zero-allocation paint-flash heat tracking.
- [`scene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=scene) — Stacking trees, style cascade, pointer/gesture resolution, and top-layer
  conformance helpers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
