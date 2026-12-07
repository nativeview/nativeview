<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-hot-reload`

[![crates.io](https://img.shields.io/crates/v/nativeview-hot-reload.svg)](https://crates.io/crates/nativeview-hot-reload)
[![docs.rs](https://docs.rs/nativeview-hot-reload/badge.svg)](https://docs.rs/nativeview-hot-reload)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-hot-reload) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/hot-reload)

Direct O(1) [`AnchorKey`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=AnchorKey)-keyed Tier-1 hot-patching directly over [`Transaction`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=Transaction).

`nativeview-hot-reload` applies live text and binary style/property patches straight onto
`NodeStore` transactions without rebuilding views or walking tree indices. Most applications
enable hot-reload through the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate or `nativeview-view`'s `hot-reload` feature; depend on this crate directly when wiring
custom dev hosts or hot-patch transports.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/reactivity-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
  <img alt="Native View Engine Reactivity &amp; Hot-Patch Flow" src="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
</picture>

## Architecture

- [`HotPatchIndex`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=HotPatchIndex) maps each [`AnchorKey`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=AnchorKey) directly to its live mounted [`NodeId`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=NodeId) instances
  ([`InlineNodes`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=InlineNodes), stored inline for up to 2 instances and spilling to `Vec<NodeId>` only for
  multi-instance `For` loops), eliminating positional child-index suffix walking.
- A generation-checked reverse [`NodeSlotTable`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=NodeSlotTable) evicts unmounted nodes in O(1) via swap-remove
  without ever aliasing recycled generations.
- [`PendingHotPatchQueue`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=PendingHotPatchQueue) buffers incoming [`HotPatchMsg::TemplatePatch`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=HotPatchMsg%3A%3ATemplatePatch) messages in a flat,
  bounded ([`MAX_QUEUED_PATCHES`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=MAX_QUEUED_PATCHES) / [`MAX_QUEUE_ARENA_BYTES`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=MAX_QUEUE_ARENA_BYTES)) reusable arena and drains them
  directly against `&mut Transaction<'_>` with zero steady-state heap allocations.

## Quick Start

```rust
use nativeview_engine::HotPatchMsg;
use nativeview_hot_reload::{AnchorKey, HotPatchIndex, PendingHotPatchQueue};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, TextContent};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut index = HotPatchIndex::new();
let mut queue = PendingHotPatchQueue::new();
let anchor = AnchorKey::new(0xA11C_0001);

// Mount a text node and bind it to its source-derived anchor key.
let text_node = {
    let mut tx = store.tx();
    let nid = tx.create();
    tx.set_children(NodeId::ROOT, &[nid]);
    tx.edit::<TextContent>(nid).text("Hello");
    tx.commit_into(&mut changes);
    nid
};
index.register_anchor(text_node, anchor);

// Queue a Tier-1 text hot patch and apply it directly inside the next transaction.
let patch = HotPatchMsg::TemplatePatch {
    generation: 1,
    template_key: anchor.raw(),
    node_path: Vec::new(),
    target_test_id: None,
    row_patch_words: Vec::new(),
    text_updates: vec![(0, "Hello, hot reload!".to_owned())],
    text_replacements: Vec::new(),
};
assert!(queue.push(&patch));

{
    let mut tx = store.tx();
    assert!(queue.apply_all(&mut index, &mut tx));
    tx.commit_into(&mut changes);
}
assert_eq!(store.row::<TextContent>(text_node).text(), "Hello, hot reload!");
```

## Key Types

- [`AnchorKey`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=AnchorKey) — deterministic 64-bit `XXH64` key identifying a `view!` call site.
- [`HotPatchIndex`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=HotPatchIndex) — per-surface forward and generation-checked reverse anchor index.
- [`InlineNodes`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=InlineNodes) — small-buffer storage backing each anchor's mounted [`NodeId`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=NodeId) list.
- [`PendingHotPatchQueue`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=PendingHotPatchQueue) — bounded, reusable arena for queuing [`HotPatchMsg::TemplatePatch`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=HotPatchMsg%3A%3ATemplatePatch)es.
- [`apply_hot_patch_now`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=apply_hot_patch_now) — immediate single-patch application onto a [`Transaction`](https://docs.rs/nativeview-hot-reload/latest/nativeview_hot_reload/?search=Transaction).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
