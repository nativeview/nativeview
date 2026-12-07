<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-compositor`

[![crates.io](https://img.shields.io/crates/v/nativeview-compositor.svg)](https://crates.io/crates/nativeview-compositor)
[![docs.rs](https://docs.rs/nativeview-compositor/badge.svg)](https://docs.rs/nativeview-compositor)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-compositor) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/compositor)

Skia-free, `wasm32`-clean local-space retained compositor scene, flat `Copy` property trees,
display lists, and zero-allocation CSS 2.1 Appendix E replay traversal for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends &amp; Compositor Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate. Depend on `nativeview-compositor` directly when building custom 2D renderers (Skia GPU,
software rasterizers, WebGL/WebGPU, or test oracles) that consume a [`CompositorScene`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=CompositorScene) through
[`ReplaySink`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=ReplaySink) or materialized [`DisplayList`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=DisplayList)s.

## Quick Start

Synchronize a [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) + [`nativeview_layout::LaidOutScene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=LaidOutScene) into a
retained [`CompositorScene`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=CompositorScene) and materialize its CSS 2.1 Appendix E [`DisplayList`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=DisplayList):

```rust
use nativeview_compositor::{
    CompositorScene, DisplayList, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Visual};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    let root = NodeId::ROOT;
    tx.edit::<Layout>(root)
        .width(Length::points(200.0))
        .height(Length::points(100.0));
    tx.edit::<Visual>(root).background(Rgba::rgb(30, 64, 175));
    tx.commit_into(&mut changes);
}

let viewport = Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 };
let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
layout_scene.set_viewport(viewport);
layout_scene.commit_frame(&store, &changes);

let mut scene = CompositorScene::new();
let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
let params = SyncCommitParams {
    changes: &changes,
    viewport,
    viewport_dirty: true,
    layout_ran: true,
    plugin_dirty_nodes: &[],
    plugin_base_epoch_changed: false,
};
scene.sync_commit(&env, params, None);

let mut dl = DisplayList::default();
scene.materialize_display_list(1.0, &mut dl);
assert!(!dl.ops.is_empty());
```

## Architecture & Key Modules

- [`CompositorScene`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=CompositorScene) — Retained local-space compositor supporting 120 Hz zero-alloc `COMPOSITE`
  updates (scroll, opacity, transform, z-index) and dirty-only `PAINT` chunk rebuilds.
- [`property_tree`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=property_tree) — Flat `Copy` SoA [`PropertyTrees`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=PropertyTrees) (`TransformNode`, `ClipNode`,
  `EffectNode`, sparse `ScrollPropertyNode`).
- [`chunks`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=chunks) — Node-local [`LocalPaintOp`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=LocalPaintOp) chunks and compacted [`ChunkArenas`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=ChunkArenas).
- [`replay`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=replay) — Zero-allocation iterative CSS 2.1 Appendix E [`replay_scene_into`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=replay_scene_into) driver and
  [`ReplaySink`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=ReplaySink) trait.
- [`paint_op`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=paint_op) — Materialized [`DisplayList`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=DisplayList) and [`PaintOp`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=PaintOp) sequence.
- [`hooks`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=hooks) — Static-dispatch [`CompositorFrameHooks`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=CompositorFrameHooks) and [`CompositorPlugins`](https://docs.rs/nativeview-compositor/latest/nativeview_compositor/?search=CompositorPlugins) seams.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
