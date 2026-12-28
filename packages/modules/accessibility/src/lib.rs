//! Platform-agnostic AccessKit accessibility tree projection, incremental `ChangeSet` diffing,
//! and epoch-guarded action translation over [`nativeview_store::NodeStore`] for **Native View Engine**.
//!
//! `nativeview-accessibility` projects `NodeStore` scenes into [`accesskit::TreeUpdate`] batches
//! without coupling to any renderer: inactive bridges and opacity-only `COMPOSITE` frames perform
//! zero tree walks and zero heap allocations, targeted edits rebuild only dirty nodes in `O(dirty)`
//! time, and [`StoreEpoch`]-tagged IDs reject stale in-flight assistive-technology actions after
//! store resets or hot reloads.
//!
//! **Rust-only crate:** `nativeview-accessibility` couples directly to `NodeStore` and AccessKit
//! for the Skia desktop shell, Windows UI Automation bridge, and Web ARIA table attributes, so it
//! does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings. Native host backends
//! (Apple, Android, GTK4, Qt 6, Flutter, Web) map `NodeStore` accessibility tables directly to OS
//! accessibility APIs; see [Platform Hosts Overview](https://nativeview.org/docs/hosts/overview)
//! and [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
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
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let button = tx.create();
//!     tx.set_children(NodeId::ROOT, &[button]);
//!     tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Save");
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let mut bridge = AccessKitTreeBridge::new();
//!     bridge.activate();
//!     let update = bridge.build_full_tree_update(&store, &StaticGeo, "App");
//!     assert!(update.nodes.len() >= 2);
//!
//!     let req = ActionRequest {
//!         action: Action::Click,
//!         target_tree: TreeId::ROOT,
//!         target_node: bridge.encode_store_node_id(button),
//!         data: None,
//!     };
//!     let resolved = bridge.translate_action(&req).expect("valid action");
//!     assert_eq!(resolved.target, button);
//!     assert_eq!(resolved.action, A11yAction::Click);
//! }
//! ```
//!
//! ## Platform Support
//!
//! - **Desktop (Skia / winit)**: `hosts/skia-shell` wires [`AccessKitTreeBridge`] to `accesskit_winit`
//!   (VoiceOver on macOS, UI Automation on Windows, AT-SPI on Linux).
//! - **Windows (native shell)**: `nativeview-accessibility-windows` bridges `NvSceneView` snapshots
//!   to Windows UI Automation (`accesskit_windows`).
//! - **Web (WASM & SSR)**: `nativeview-accessibility-web` projects [`TableSemantics`] and
//!   [`SetSemantics`] onto DOM/SSR `aria-*` attributes alongside `nativeview-backend-web`.
//! - **macOS, iOS, GTK4, Qt 6, Android**: native backends read the same `NodeStore` semantic tables
//!   directly into `NSAccessibility`, `UIAccessibility`, `GtkAccessibleRole`, `QAccessible`, and
//!   `View.AccessibilityDelegate`.
//! - **Headless / CI**: run [`AccessKitTreeBridge`] with a custom [`A11yGeometryProvider`] without a
//!   window or screen reader.
//!
//! ## Guides
//!
//! See the [Accessibility module guides](https://nativeview.org/docs/modules/accessibility)
//! (`packages/modules/accessibility/docs/`) for full walkthroughs covering tree geometry and
//! overlays, roles and live regions, action translation and epochs, incremental diffing, and
//! platform wiring.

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
    ALL_TABLE_SEMANTICS_ATTRS, AriaSortDirection, AriaTableIndex, TableSemantics,
    TableSemanticsMut, TableSemanticsRef, TableSortDirection,
};
pub use tree::AccessKitTreeBridge;

#[cfg(test)]
mod tests;

#[cfg(doctest)]
#[allow(missing_docs)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/tree-and-geometry.mdx")]
    mod tree_and_geometry {}
    #[doc = include_str!("../docs/semantics-and-live-regions.mdx")]
    mod semantics_and_live_regions {}
    #[doc = include_str!("../docs/actions-and-epochs.mdx")]
    mod actions_and_epochs {}
    #[doc = include_str!("../docs/incremental-diffing.mdx")]
    mod incremental_diffing {}
    #[doc = include_str!("../docs/platforms-and-testing.mdx")]
    mod platforms_and_testing {}
}
