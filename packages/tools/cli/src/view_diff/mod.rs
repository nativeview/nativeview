//! Additive Tier-1 hot-patch differ for `view! { ... }` Rust source files powered by
//! [`nativeview_view_syntax`].
//!
//! Compares old vs new `.rs` source files containing `view!` blocks:
//! - Single-sources lexing, `view!` scanning/parsing, deterministic `XXH64` [`AnchorKey`]
//!   computation, string interpolation analysis, and the Tier-1 direct-root allowlist
//!   (`Node`, `LeafNode`, `Text`, `Pressable`, `ScrollView`, `Column`, `Row`, bare string literals)
//!   directly from `nativeview-view-syntax`.
//! - Reuses `rsx_diff`'s typed attribute specs, const evaluator, `TypedStyle`/`Style` chain
//!   scanner, and direct binary `RowPatch` word lowering (zero CSS string emission).
//! - Emits [`HotPatchMsg::TemplatePatch`] with `template_key = anchor_key.0` and
//!   `node_path = Vec::new()`, matching `nativeview_hot_reload::HotPatchIndex`'s O(1) contract.
//! - Falls back cleanly to [`ViewDiffOutcome::NeedsRebuild`] for non-`view!` Rust code edits,
//!   structural tree edits, control-flow changes, dynamic expressions, interpolated strings, or
//!   composite component (`Button`, `Card`, `Dialog`, path-qualified tags) edits.

mod diff;
pub mod patch;
mod props;

#[cfg(test)]
mod tests;

use nativeview_engine::HotPatchMsg;
use nativeview_view_syntax::{Lex, Tok, scan_file_views};

use crate::rsx_diff::cache::CustomFileDiff;

pub use diff::diff_view_source;
pub use patch::{TypedViewPatch, ViewAnchorTarget, ViewAttrChange, ViewTextChange};

/// Classification of a watched `.rs` file save containing `view! { ... }` blocks.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewDiffOutcome {
    /// Comment-only, whitespace-only, or semantically identical save (no patch or rebuild needed).
    NoOp,
    /// Static text/style/prop edits on direct-root patchable `view!` nodes, lowered directly to
    /// `AnchorKey`-addressed binary `HotPatchMsg::TemplatePatch` messages (`node_path: vec![]`).
    Tier1Patch {
        patch: TypedViewPatch,
        messages: Vec<HotPatchMsg>,
    },
    /// Non-`view!` Rust edit, structural/control-flow/dynamic change, composite component edit,
    /// or syntax error requiring a Tier-2 rebuild.
    NeedsRebuild { reason: String },
}

/// Fast, zero-allocation pre-check followed by token confirmation returning `true` iff `src`
/// contains at least one `view! { ... }` macro invocation outside comments and string literals.
pub fn has_view_macro(src: &str) -> bool {
    if !may_contain_view_bang_brace(src) {
        return false;
    }
    let Ok(lex) = Lex::tokenize(src) else {
        // Unbalanced/unterminated syntax while `view! {` pattern is present: let `diff_view_source`
        // surface the syntax error cleanly as Tier-2.
        return true;
    };
    (0..lex.len().saturating_sub(2)).any(|i| {
        lex.is_ident(i, "view")
            && lex.is_punct(i + 1, b'!')
            && lex.is_punct(i + 2, b'{')
            && lex.close(i + 2) < lex.len()
    })
}

/// Zero-allocation byte scan checking whether `view` (as a standalone identifier) followed by `!`
/// and `{` appears anywhere in `src`. Rejects `rsx! { view { ... } }` immediately without lexing.
fn may_contain_view_bang_brace(src: &str) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i + 5 < len {
        let Some(rel) = src[i..].find("view") else {
            return false;
        };
        let pos = i + rel;
        let prev_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let after_view = pos + 4;
        let next_ok = after_view < len && !is_ident_byte(bytes[after_view]);
        if prev_ok && next_ok {
            let mut j = skip_ascii_ws(bytes, after_view);
            if j < len && bytes[j] == b'!' {
                j = skip_ascii_ws(bytes, j + 1);
                if j < len && bytes[j] == b'{' {
                    return true;
                }
            }
        }
        i = after_view;
    }
    false
}

#[inline]
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn skip_ascii_ws(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    idx
}

/// Returns `true` iff `src` contains an `rsx! { ... }` macro invocation outside comments/strings.
fn has_rsx_macro(src: &str) -> bool {
    if !src.contains("rsx") || !src.contains('!') {
        return false;
    }
    let Ok(lex) = Lex::tokenize(src) else {
        return false;
    };
    (0..lex.len().saturating_sub(2)).any(|i| {
        lex.kind(i) == Tok::Ident
            && lex.text(i) == "rsx"
            && lex.is_punct(i + 1, b'!')
            && lex.is_punct(i + 2, b'{')
            && lex.close(i + 2) < lex.len()
    })
}

/// Dual-dispatch watch-loop adapter plugged into [`crate::rsx_diff::RsxWatchCache::classify_batch_with`].
///
/// - Files without `view! { ... }` in either `old_src` or `new_src` return [`CustomFileDiff::UseRsx`]
///   immediately so existing `rsx!` files follow `rsx_diff` with zero overhead or regression.
/// - Pure `view!` files are classified exclusively by `view_diff`.
/// - Hybrid files containing both `view!` and `rsx!` try `view_diff` first and fall back to
///   `rsx_diff` on `NeedsRebuild` so edits strictly inside either macro can still Tier-1 patch.
pub fn classify_for_watch(
    rel_file: &str,
    old_src: &str,
    new_src: &str,
    generation: u64,
) -> CustomFileDiff {
    if !has_view_macro(old_src) && !has_view_macro(new_src) {
        return CustomFileDiff::UseRsx;
    }
    // Confirm at least one real `view!` call exists in the baseline or edited source when both lex.
    if let (Ok(old_calls), Ok(new_calls)) = (
        scan_file_views(old_src, rel_file),
        scan_file_views(new_src, rel_file),
    ) && old_calls.is_empty()
        && new_calls.is_empty()
    {
        return CustomFileDiff::UseRsx;
    }

    match diff_view_source(rel_file, old_src, new_src, generation) {
        ViewDiffOutcome::NoOp => CustomFileDiff::NoOp,
        ViewDiffOutcome::Tier1Patch { patch, messages } => CustomFileDiff::Tier1 {
            logs: patch.log_lines(),
            messages,
        },
        ViewDiffOutcome::NeedsRebuild { reason } => {
            if has_rsx_macro(old_src) || has_rsx_macro(new_src) {
                CustomFileDiff::UseRsx
            } else {
                CustomFileDiff::Tier2(reason)
            }
        }
    }
}
