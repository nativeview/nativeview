//! Platform-agnostic AccessKit accessibility tree projection, incremental `ChangeSet` diffing,
//! and epoch-guarded action translation over [`nativeview_store::NodeStore`] for **Native View Engine**.
//!
//! `nativeview-accessibility` bridges `NodeStore` scenes to desktop and native assistive
//! technologies via [`accesskit`] without coupling to any renderer:
//! - **Zero cost when inactive**: before assistive technology activates [`AccessKitTreeBridge`],
//!   frame syncs perform zero tree walks and zero heap allocations.
//! - **O(dirty) incremental updates**: targeted edits emit only modified nodes; structural changes
//!   diff against per-node `XXH64` content hashes ([`A11yNodeHash`]).
//! - **Epoch-safe actions**: [`StoreEpoch`]-tagged IDs reject stale in-flight AT actions after
//!   Tier-2 hot reloads or keyframe resets.
//!
//! Most applications inherit accessibility automatically through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`features = ["desktop"]`),
//! while custom host shells integrate [`AccessKitTreeBridge`] and [`A11yGeometryProvider`] directly.
//!
//! ![Platform Host Accessibility Architecture](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Encode epoch-tagged IDs, project a [`NodeStore`](nativeview_store::NodeStore) into an AccessKit
//! `TreeUpdate`, and translate an incoming `ActionRequest`:
//!
//! ```rust
//! use accesskit::{Action, ActionRequest, TreeId};
//! use nativeview_accessibility::{
//!     A11yAction, A11yGeometryProvider, AccessKitTreeBridge,
//! };
//! use nativeview_engine::LayoutRect;
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_tables::tables::{Accessibility, AriaRole};
//!
//! struct StaticGeo;
//! impl A11yGeometryProvider for StaticGeo {
//!     fn layout_rect(&self, _id: NodeId) -> Option<LayoutRect> {
//!         Some(LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 40.0 })
//!     }
//! }
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let button = tx.create();
//! tx.set_children(NodeId::ROOT, &[button]);
//! tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Save");
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let mut bridge = AccessKitTreeBridge::new();
//! bridge.activate();
//! let update = bridge.build_full_tree_update(&store, &StaticGeo, "App");
//! assert!(update.nodes.len() >= 2);
//!
//! let req = ActionRequest {
//!     action: Action::Click,
//!     target_tree: TreeId::ROOT,
//!     target_node: bridge.encode_store_node_id(button),
//!     data: None,
//! };
//! let resolved = bridge.translate_action(&req).expect("valid action");
//! assert_eq!(resolved.target, button);
//! assert_eq!(resolved.action, A11yAction::Click);
//! ```
//!
//! ## Key Types & Modules
//!
//! - [`AccessKitTreeBridge`] ([`tree`]) — Stateful incremental `NodeStore` → `accesskit::TreeUpdate` bridge.
//! - [`A11yGeometryProvider`] ([`geometry`]) — Renderer-agnostic layout, scroll, focus, and overlay query trait.
//! - [`StoreEpoch`] / [`encode_store_node_id`] / [`decode_a11y_id`] ([`id`]) — Epoch-tagged AccessKit node IDs.
//! - [`translate_action_request`] / [`A11yAction`] ([`action`]) — Epoch-validated `ActionRequest` translation.
//! - [`resolve_node_role`] / [`aria_role_to_accesskit`] ([`role`]) — Single-source ARIA/native role mapping.
//! - [`TableSemantics`] / [`AriaSortDirection`] ([`table_semantics`]) — Sparse `nv.table_semantics` table.
//! - [`A11yOverlayInfo`] ([`overlay`]) — Top-layer overlay and modal inerting projection.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Translation from platform `accesskit::ActionRequest`s into epoch-validated host actions.
pub mod action;
mod dirty;
/// Renderer-agnostic geometry, scroll, focus, and live `TextInput` query trait.
pub mod geometry;
/// Epoch-tagged `accesskit::NodeId` encoding and validation.
pub mod id;
mod inline;
/// Single-node AccessKit projection and deterministic `XXH64` content hashing.
pub mod node_build;
/// Top-layer overlay hoisting, modal background inerting, and viewport affine helpers.
pub mod overlay;
/// Exhaustive ARIA / native / `TextInput` role projection to `accesskit::Role`.
pub mod role;
/// Sparse cross-platform collection/set ARIA & AccessKit metadata (`nv.set_semantics`).
pub mod set_semantics;
/// Sparse cross-platform table/grid ARIA & AccessKit metadata (`nv.table_semantics`).
pub mod table_semantics;
/// Stateful incremental [`AccessKitTreeBridge`] syncing `NodeStore` updates to AccessKit.
pub mod tree;

pub use action::{
    A11yAction, DEFAULT_SCROLL_STEP_ITEM, DEFAULT_SCROLL_STEP_PAGE, ResolvedA11yAction,
    byte_offset_to_char_index, char_index_to_byte_offset, translate_action_request,
};
pub use geometry::{A11yGeometryProvider, A11yNodeHash, transform_2d_to_affine};
pub use overlay::A11yOverlayInfo;
pub use id::{
    DecodedA11yId, StoreEpoch, decode_a11y_id, decode_store_node_id, encode_store_node_id,
    encode_text_run_id,
};
pub use role::{
    aria_role_to_accesskit, resolve_node_role, resolved_role_to_accesskit, text_input_role,
};
pub use set_semantics::{
    ALL_SET_SEMANTICS_ATTRS, SetSemantics, SetSemanticsMut, SetSemanticsRef,
};
pub use table_semantics::{
    ALL_TABLE_SEMANTICS_ATTRS, AriaSortDirection, TableSemantics, TableSemanticsMut,
    TableSemanticsRef, TableSortDirection,
};
pub use tree::AccessKitTreeBridge;

#[cfg(test)]
mod tests;
