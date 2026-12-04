#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Platform-agnostic AccessKit accessibility tree projection, incremental `ChangeSet` diffing,
//! and epoch-guarded action translation over [`nativeview_store::NodeStore`].

pub mod action;
mod dirty;
pub mod geometry;
pub mod id;
mod inline;
pub mod node_build;
pub mod overlay;
pub mod role;
pub mod table_semantics;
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
pub use table_semantics::{
    ALL_TABLE_SEMANTICS_ATTRS, AriaSortDirection, TableSemantics, TableSemanticsMut,
    TableSemanticsRef, TableSortDirection,
};
pub use tree::AccessKitTreeBridge;

#[cfg(test)]
mod tests;
