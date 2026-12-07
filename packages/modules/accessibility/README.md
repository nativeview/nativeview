<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-accessibility`

[![crates.io](https://img.shields.io/crates/v/nativeview-accessibility.svg)](https://crates.io/crates/nativeview-accessibility)
[![docs.rs](https://docs.rs/nativeview-accessibility/badge.svg)](https://docs.rs/nativeview-accessibility)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-accessibility) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/accessibility)

Platform-agnostic AccessKit accessibility tree projection, incremental `ChangeSet` diffing,
and epoch-guarded action translation over [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) for **Native View Engine**.

`nativeview-accessibility` bridges `NodeStore` scenes to desktop and native assistive
technologies via [`accesskit`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=accesskit) without coupling to any renderer:
- **Zero cost when inactive**: before assistive technology activates [`AccessKitTreeBridge`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AccessKitTreeBridge),
  frame syncs perform zero tree walks and zero heap allocations.
- **O(dirty) incremental updates**: targeted edits emit only modified nodes; structural changes
  diff against per-node `XXH64` content hashes ([`A11yNodeHash`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yNodeHash)).
- **Epoch-safe actions**: [`StoreEpoch`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=StoreEpoch)-tagged IDs reject stale in-flight AT actions after
  Tier-2 hot reloads or keyframe resets.

Most applications inherit accessibility automatically through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`features = ["desktop"]`),
while custom host shells integrate [`AccessKitTreeBridge`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AccessKitTreeBridge) and [`A11yGeometryProvider`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yGeometryProvider) directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Platform Host Accessibility Architecture" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Encode epoch-tagged IDs, project a [`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) into an AccessKit
`TreeUpdate`, and translate an incoming `ActionRequest`:

```rust
use accesskit::{Action, ActionRequest, TreeId};
use nativeview_accessibility::{
    A11yAction, A11yGeometryProvider, AccessKitTreeBridge,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole};

struct StaticGeo;
impl A11yGeometryProvider for StaticGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<LayoutRect> {
        Some(LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 40.0 })
    }
}

let mut store = NodeStore::new();
let mut tx = store.tx();
let button = tx.create();
tx.set_children(NodeId::ROOT, &[button]);
tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Save");
tx.commit_into(&mut ChangeSet::default());

let mut bridge = AccessKitTreeBridge::new();
bridge.activate();
let update = bridge.build_full_tree_update(&store, &StaticGeo, "App");
assert!(update.nodes.len() >= 2);

let req = ActionRequest {
    action: Action::Click,
    target_tree: TreeId::ROOT,
    target_node: bridge.encode_store_node_id(button),
    data: None,
};
let resolved = bridge.translate_action(&req).expect("valid action");
assert_eq!(resolved.target, button);
assert_eq!(resolved.action, A11yAction::Click);
```

## Key Types & Modules

- [`AccessKitTreeBridge`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AccessKitTreeBridge) ([`tree`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=tree)) — Stateful incremental `NodeStore` → `accesskit::TreeUpdate` bridge.
- [`A11yGeometryProvider`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yGeometryProvider) ([`geometry`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=geometry)) — Renderer-agnostic layout, scroll, focus, and overlay query trait.
- [`StoreEpoch`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=StoreEpoch) / [`encode_store_node_id`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=encode_store_node_id) / [`decode_a11y_id`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=decode_a11y_id) ([`id`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=id)) — Epoch-tagged AccessKit node IDs.
- [`translate_action_request`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=translate_action_request) / [`A11yAction`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yAction) ([`action`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=action)) — Epoch-validated `ActionRequest` translation.
- [`resolve_node_role`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=resolve_node_role) / [`aria_role_to_accesskit`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=aria_role_to_accesskit) ([`role`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=role)) — Single-source ARIA/native role mapping.
- [`TableSemantics`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=TableSemantics) / [`AriaSortDirection`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=AriaSortDirection) ([`table_semantics`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=table_semantics)) — Sparse `nv.table_semantics` table.
- [`A11yOverlayInfo`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=A11yOverlayInfo) ([`overlay`](https://docs.rs/nativeview-accessibility/latest/nativeview_accessibility/?search=overlay)) — Top-layer overlay and modal inerting projection.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
