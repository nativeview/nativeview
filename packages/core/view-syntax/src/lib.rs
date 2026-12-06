//! Canonical zero-bloat `view!` syntax AST, parser, deterministic `XXH64` [`AnchorKey`] hasher,
//! Tier-1 direct-root allowlist, and string interpolation analyzer.
//!
//! Single-sourced between `packages/core/view-macros` and `packages/tools/cli/src/view_diff` with
//! only `nativeview-hash` as a dependency (zero `syn`, zero full `wasm32` support).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod anchor;
mod ast;
mod control_flow;
mod interp;
mod lexer;
mod parser;
mod scanner;
mod workspace;

use core::fmt;

pub use anchor::{
    compute_anchor_key, is_direct_root_patchable, normalize_rel_file, workspace_rel_file,
    AnchorKey, DIRECT_ROOT_PATCHABLE_TAGS,
};
pub use ast::{
    assign_anchors, ElementNode, ExprNode, ExprSpan, ForNode, IfBranch, IfCond, IfNode, MatchArm,
    MatchNode, ParsedViewCall, TextLitNode, ViewArg, ViewBlock, ViewNode,
};
pub use interp::{
    analyze_string_literal, analyze_unescaped_template, expr_has_reactive_read_call,
    unescape_rust_string, InterpClassification, InterpPart, InterpSlot, InterpSlotKind,
    InterpolatedString, StringAnalysis,
};
pub use lexer::{ByteSpan, Lex, LexError, LexTables, LineCol, Tok, Token};
pub use parser::parse_view_body;
pub use scanner::{is_macro_rules_at, scan_file_views, scan_lex_view_sites, scan_lex_views, ViewSite};
pub use workspace::{
    canonicalize_preserving_missing, find_crate_root, find_workspace_root,
    resolve_workspace_rel_file,
};

/// Parse or lex error returned by [`parse_view_body`], [`scan_file_views`], or
/// [`analyze_string_literal`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub offset: usize,
    pub message: String,
}

impl SyntaxError {
    #[inline]
    pub fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "view! syntax error at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for SyntaxError {}

impl From<LexError> for SyntaxError {
    fn from(err: LexError) -> Self {
        match err {
            LexError::UnterminatedComment { offset } => {
                Self::new(offset, "unterminated block comment")
            }
            LexError::UnterminatedString { offset } => {
                Self::new(offset, "unterminated string literal")
            }
            LexError::UnterminatedChar { offset } => {
                Self::new(offset, "unterminated character literal")
            }
            LexError::UnmatchedClose { offset, found } => {
                Self::new(offset, format!("unmatched closing delimiter `{found}`"))
            }
            LexError::UnclosedDelimiter { offset, open } => {
                Self::new(offset, format!("unclosed opening delimiter `{open}`"))
            }
        }
    }
}

/// Parses one `view!` body and immediately assigns deterministic `AnchorKey`s for
/// `(rel_file, ordinal)`.
pub fn parse_view_with_anchors(
    src: &str,
    rel_file: &str,
    ordinal: u32,
) -> Result<ViewBlock, SyntaxError> {
    let mut block = parse_view_body(src)?;
    assign_anchors(&mut block, rel_file, ordinal);
    Ok(block)
}
