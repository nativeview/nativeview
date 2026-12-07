<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-headless`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-headless.svg)](https://crates.io/crates/nativeview-backend-headless)
[![docs.rs](https://docs.rs/nativeview-backend-headless/badge.svg)](https://docs.rs/nativeview-backend-headless)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-headless) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/headless)

Pure-Rust headless [`nativeview_engine::StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) for testing, layout inspection,
hit-testing, accessibility semantics, and deterministic Frame-0 verification without creating
an OS window or GPU context.

[`HeadlessBackend`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend) wraps [`nativeview_layout::LaidOutScene`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=LaidOutScene) directly over
[`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) word columns (generic over any
[`nativeview_layout::StoreLayoutEngine`](https://docs.rs/nativeview-layout/latest/nativeview_layout/?search=StoreLayoutEngine), defaulting to `TaffyStoreLayout`), adding mutation
diffing ([`HeadlessMutation`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessMutation)), synthetic pointer/focus dispatch, hit testing, semantic tree
queries, and ASCII layout dumps.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate with `features = ["headless"]` (re-exported as `nativeview::headless`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Add `nativeview-backend-headless` to your `[dev-dependencies]` (or `[dependencies]`):

```toml
[dev-dependencies]
nativeview-backend-headless = "0.1"
```

Commit a [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) transaction, compute real Taffy Flexbox/Grid layout,
and inspect rects, hit-testing, and the ASCII tree:

```rust
use nativeview_abi::{EventSet, InteractionEvent, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    core_realization_order, Interaction, Layout, TextContent, Visual,
};

let mut store = NodeStore::new();
store.set_realization_order(core_realization_order());
let mut changes = ChangeSet::default();
let button = {
    let mut tx = store.tx();
    let id = tx.create();
    tx.set_children(NodeId::ROOT, &[id]);
    tx.edit::<Layout>(id)
        .width(Length::points(160.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(id).background(Rgba::rgb(30, 41, 59));
    tx.edit::<Interaction>(id).listeners(EventSet::one(InteractionEvent::Press));
    tx.edit::<TextContent>(id).text("Hello Headless");
    tx.commit_into(&mut changes);
    id
};

let mut backend = HeadlessBackend::new();
backend.set_viewport(
    SurfaceId::ROOT,
    Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
);
backend.commit(&store, &changes).expect("commit");

let rect = backend.layout_of(button).expect("computed layout");
assert_eq!((rect.width, rect.height), (160.0, 40.0));
assert_eq!(backend.hit_test(&store, 10.0, 10.0), Some(button));
assert!(backend.render_ascii_tree(&store).contains("Hello Headless"));
```

## Key Types & Capabilities

- [`HeadlessBackend`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend): Zero-copy [`nativeview_engine::StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) backed by
  `LaidOutScene<TaffyStoreLayout>`, supporting hot-swappable layout engines via
  [`HeadlessBackend::swap_layout_engine`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Aswap_layout_engine).
- [`HeadlessMutation`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessMutation): Diff records captured on each commit when mutation tracking is enabled.
- **Interaction & Hit-Testing**: [`HeadlessBackend::dispatch_mouse`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Adispatch_mouse),
  [`HeadlessBackend::dispatch_pointer`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Adispatch_pointer), [`HeadlessBackend::set_focus`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Aset_focus),
  [`HeadlessBackend::hit_test`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Ahit_test), and [`HeadlessBackend::effective_visual`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Aeffective_visual).
- **Inspection & Semantics**: [`HeadlessBackend::render_ascii_tree`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Arender_ascii_tree),
  [`HeadlessBackend::dump_tree`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=HeadlessBackend%3A%3Adump_tree), [`SemanticTree`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=SemanticTree), and [`RoleQuery`](https://docs.rs/nativeview-backend-headless/latest/nativeview_backend_headless/?search=RoleQuery).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
