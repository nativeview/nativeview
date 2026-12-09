//! Canonical zero-bloat `view!` syntax AST, parser, deterministic `XXH64` [`AnchorKey`] hasher,
//! Tier-1 direct-root allowlist, and string interpolation analyzer.
//!
//! `nativeview-view-syntax` is single-sourced between `nativeview-view-macros` (compile-time macro
//! expansion) and `nativeview-cli`'s `view_diff` (hot-reload patch generation) with only
//! `nativeview-hash` as a dependency — no `syn` or `proc-macro2` required. Most applications use
//! the `view!` macro through the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate rather than depending on this parser directly.
//!
//! ![Native View Engine View Syntax & Reactivity Flow](https://nativeview.org/assets/docs/reactivity-flow.svg)
//!
//! ## Quick Start
//!
//! Parse a `view!` body and assign deterministic [`AnchorKey`]s for hot-patching or tooling:
//!
//! ```rust
//! use nativeview_view_syntax::{parse_view_with_anchors, ViewNode};
//!
//! let src = r#"
//!     Node(test_id: "card") {
//!         Text("Count: {count}")
//!     }
//! "#;
//! let block = parse_view_with_anchors(src, "src/app.rs", 0).expect("valid view! syntax");
//! assert_eq!(block.children.len(), 1);
//!
//! let ViewNode::Element(card) = &block.children[0] else {
//!     panic!("expected Node element");
//! };
//! assert_eq!(card.tag_name(), "Node");
//! assert!(card.is_direct_root_patchable());
//! assert!(card.anchor.is_some());
//! ```
//!
//! Analyze string literals for static vs reactive interpolation:
//!
//! ```rust
//! use nativeview_view_syntax::{analyze_string_literal, InterpClassification};
//!
//! let analysis = analyze_string_literal(r#""Hello, {name}!""#, false).expect("valid string");
//! assert!(!analysis.is_static());
//! assert_eq!(
//!     analysis.classify_with_reactive(|id| id == "name"),
//!     InterpClassification::Reactive,
//! );
//! ```
//!
//! ## Key Types & Functions
//!
//! - [`parse_view_body`] & [`parse_view_with_anchors`] — parse a `view!` macro body into a [`ViewBlock`].
//! - [`scan_file_views`] & [`scan_lex_views`] — discover and parse every `view!` invocation in a `.rs` file.
//! - [`compute_anchor_key`] & [`assign_anchors`] — deterministic `XXH64` [`AnchorKey`] assignment.
//! - [`analyze_string_literal`] & [`StringAnalysis`] — static vs reactive `{...}` string interpolation analysis.
//! - [`LexTables`] & [`Lex`] — reusable zero-dependency Rust source lexer with O(1) delimiter matching.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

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
    is_rust_keyword, unescape_rust_string, InterpClassification, InterpPart, InterpSlot,
    InterpSlotKind, InterpolatedString, StringAnalysis,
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
    /// Zero-based UTF-8 byte offset where the syntax error occurred.
    pub offset: usize,
    /// Human-readable description of the syntax error.
    pub message: String,
}

impl SyntaxError {
    /// Creates a new [`SyntaxError`] at `offset` with the given diagnostic `message`.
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
