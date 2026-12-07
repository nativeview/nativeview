//! Shared Tier-1 (`< 10ms`) hot-patch infrastructure for `view! { ... }` sources:
//! - `lexer`: zero-dependency compact Rust tokenizer for attribute value spans.
//! - `eval`: pure const evaluator limiting Tier-1 edits to literal leaves.
//! - `attrs` / `typed_style_chain`: patchable style attribute registry and literal
//!   `TypedStyle` builder chain scanner.
//! - `patch`: direct binary `RowPatch` word lowering.
//! - [`crate::hot_diff::cache`]: [`crate::hot_diff::WatchCache`] file baselines with atomic two-phase batch classification through
//!   [`crate::view_diff`].

pub(crate) mod attrs;
pub mod cache;
pub(crate) mod eval;
pub(crate) mod lexer;
pub(crate) mod patch;
mod strings;
pub(crate) mod typed_style_chain;
mod value_lower;
pub(crate) mod workspace;

#[cfg(test)]
mod tests;

pub use cache::WatchCache;
