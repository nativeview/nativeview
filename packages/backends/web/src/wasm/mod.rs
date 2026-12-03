//! Live `wasm32` DOM reconciliation, state-preserving moves, focus recovery, microtasks, and scroll sync.

pub(crate) mod anchors;
pub(crate) mod dom;
pub(crate) mod dom_move;
pub(crate) mod focus_recovery;
pub(crate) mod inline;
pub mod microtask;
pub(crate) mod scroll_dom;
