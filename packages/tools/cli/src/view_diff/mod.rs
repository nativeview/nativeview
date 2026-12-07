//! Additive Tier-1 hot-patch differ for `view! { ... }` Rust source files powered by
//! [`nativeview_view_syntax`].
//!
//! Compares old vs new `.rs` source files containing `view!` blocks:
//! - Single-sources lexing, `view!` scanning/parsing, deterministic `XXH64`
//!   [`nativeview_view_syntax::AnchorKey`] computation, string interpolation analysis, and the
//!   Tier-1 direct-root allowlist (`Node`, `LeafNode`, `Text`, bare string literals) directly from
//!   `nativeview-view-syntax`.
//! - Keeps the last accepted version of every watched file as a warm `ViewSource` baseline: a
//!   save lexes only the new text (into recycled token tables) and parses only the `view!` bodies
//!   whose tokens changed.
//! - Reuses `hot_diff`'s typed attribute specs, const evaluator, `TypedStyle`/`Style` chain
//!   scanner, and direct binary `RowPatch` word lowering (zero CSS string emission).
//! - Emits [`nativeview_engine::HotPatchMsg::TemplatePatch`] with `template_key = anchor_key.0` and
//!   `node_path = Vec::new()`, matching `nativeview_hot_reload::HotPatchIndex`'s O(1) contract.
//! - Falls back cleanly to `ViewDiffOutcome::NeedsRebuild` for non-`view!` Rust code edits,
//!   structural tree edits, control-flow changes, dynamic expressions, interpolated strings, or
//!   component (`Row`, `Button`, `Card`, path-qualified tags) edits.

mod diff;
pub mod patch;
mod prop_specs;
mod props;
mod source;
mod tokens;

#[cfg(test)]
mod tests;

use nativeview_engine::HotPatchMsg;

pub use diff::diff_view_source;
pub use patch::{TypedViewPatch, ViewAnchorTarget, ViewAttrChange, ViewTextChange};
pub use source::{ViewIndex, ViewSource};

/// Classification of a watched `.rs` file save containing `view! { ... }` blocks.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewDiffOutcome {
    /// Comment-only, whitespace-only, or semantically identical save (no patch or rebuild needed).
    NoOp,
    /// Static text/style/prop edits on direct-root patchable `view!` nodes, lowered directly to
    /// `AnchorKey`-addressed binary `HotPatchMsg::TemplatePatch` messages (`node_path: vec![]`).
    Tier1Patch {
        /// Typed attribute and text diffs extracted from the edit.
        patch: TypedViewPatch,
        /// Lowered binary `HotPatchMsg::TemplatePatch` wire payloads.
        messages: Vec<HotPatchMsg>,
    },
    /// Non-`view!` Rust edit, structural/control-flow/dynamic change, composite component edit,
    /// or syntax error requiring a Tier-2 rebuild.
    NeedsRebuild {
        /// Human-readable explanation of why Tier-1 patching could not handle the edit.
        reason: String,
    },
}
