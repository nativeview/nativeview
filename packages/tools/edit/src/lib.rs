//! Edits of Rust source for tools: DevTools, Studio, and coding agents.
//!
//! - An [`Edit`] says what changes at a place (a class, a text, an input), and only the bytes of that
//!   value change. Comments and formatting stay.
//! - A [`Document`] is one source file while an app built from it runs. It finds a place of the
//!   running app again after the text changed.
//! - A [`Project`] holds tracked [`Document`]s keyed by path, applies atomic multi-file edits, and
//!   keeps a single unified cross-file undo/redo history.
//! - [`live_edits`] compares the source an app was built from with the source of now, and says what
//!   the app has to show without a build.
//! - [`read`] says what stands at a place, and which value somebody can type over.
//! - [`params`] reads the inputs of a component from its `#[component]` function.
//!
//! ```rust
//! use std::path::Path;
//! use nativeview_edit::{Edit, Input, Project};
//!
//! let path = Path::new("src/card.rs");
//! let source = "view! { Card(title: \"Plans\", class: \"p-4 gap-2\") } // main card";
//! let mut project = Project::new();
//! project.insert(path, source);
//! project.built(1);
//! // The running app reports lines and columns of build 1.
//! let column = |of: &str| source.find(of).unwrap() as u32 + 1;
//!
//! let class = project.find(path, 1, 1, column("\"p-4")).unwrap();
//! project.edit(path, class, &[], &Edit::Classes { remove: vec!["p-4".into()], add: vec!["p-6".into()] })?;
//! let card = project.find(path, 1, 1, column("Card")).unwrap();
//! project.edit(path, card, &[], &Edit::Set { input: Input::Named("wide".into()), value: "true".into() })?;
//! assert_eq!(
//!     project.document(path).unwrap().text(),
//!     "view! { Card(title: \"Plans\", class: \"p-6 gap-2\", wide: true) } // main card"
//! );
//!
//! project.undo();
//! project.undo();
//! assert_eq!(project.document(path).unwrap().text(), source);
//! # Ok::<(), nativeview_edit::EditError>(())
//! ```

#![warn(missing_docs)]

mod change;
mod document;
mod edit;
mod literal;
mod live;
mod project;
mod read;
mod rollback;
mod signature;
mod source;
mod structure;
#[cfg(test)]
mod tests;
mod variant;

pub use change::{Change, Hunk, Patch};
pub use document::Document;
pub use edit::{Edit, EditError, Input, made_by_position};
pub use live::{LiveEdit, NeedsBuild, live_edits, live_edits_with_elements};
pub use project::{DiskOp, Project, RollbackOutcome, StepId, StepOp};
pub use read::{Asked, Code, Value, read};
pub use signature::{Param, component, is_literal, params};
pub use structure::{
    ElementId, ElementMap, MovedRange, ParsedSite, PlaceMove, Placement, StructuralApplied,
    StructuralEdit, TreeNode, TreeNodeId, ViewForest, ViewNodeKind, compute_place_moves,
    plan_extract_component, plan_insert, plan_move, plan_remove, plan_unwrap, plan_wrap,
};
pub use variant::is_component_attr;
pub use variant::{
    ComponentAxisSummary, ComponentPropSummary, ComponentRecipeSummary, ComponentSummary,
    ComponentUseSummary, SharedStyle, VariantAdded, component_has_recipe, enclosing_component,
    shared_styles,
};

/// A decoded Rust string's whitespace-delimited words and their byte ranges within the literal.
/// Includes raw strings and Unicode escapes. Accepts a single complete string literal token.
pub fn literal_words(
    token: &str,
) -> Option<impl Iterator<Item = (std::ops::Range<usize>, String)>> {
    let tables = nativeview_view_syntax::LexTables::tokenize(token).ok()?;
    let lex = tables.lex(token);
    if lex.len() != 1 || !lex.is_string_lit(0) || lex.text(0) != token {
        return None;
    }
    Some(
        literal::words(token)?
            .into_iter()
            .map(|word| (word.range, word.text)),
    )
}

/// Translate a byte span in a decoded word back into its original escaped Rust spelling.
/// The input is the source fragment between the quotes, without delimiters.
pub fn literal_word_range(
    raw: &str,
    decoded: std::ops::Range<usize>,
) -> Option<std::ops::Range<usize>> {
    if decoded.start > decoded.end {
        return None;
    }
    let literal = format!("\"{raw}\"");
    let mut offset = 0;
    let mut start = None;
    let mut prev_end = 0;
    for (bytes, c) in literal::chars(&literal)? {
        if offset == decoded.start {
            if decoded.is_empty() {
                let pos = bytes.start - 1;
                return Some(pos..pos);
            }
            start = Some(bytes.start - 1);
        }
        offset += c.len_utf8();
        prev_end = bytes.end - 1;
        if !decoded.is_empty() && offset == decoded.end {
            return Some(start?..prev_end);
        }
    }
    if decoded.is_empty() && offset == decoded.start {
        return Some(prev_end..prev_end);
    }
    None
}

#[cfg(test)]
mod mapped_words {
    #[test]
    fn only_the_requested_segment_is_replaced() {
        let raw = r#"h\u{6f}vre:content-[\"a\\b\"]"#;
        let range = super::literal_word_range(raw, 0..5).expect("variant span");
        let mut fixed = raw.to_owned();
        fixed.replace_range(range, "hover");
        assert_eq!(fixed, r#"hover:content-[\"a\\b\"]"#);
    }

    #[test]
    fn empty_decoded_ranges_map_across_escapes_and_boundaries() {
        assert_eq!(super::literal_word_range(r"\u{3a}flex", 0..0), Some(0..0));
        assert_eq!(
            super::literal_word_range(r"hover:\u{3a}flex", 6..6),
            Some(6..6)
        );
        assert_eq!(
            super::literal_word_range(r"dark\u{3a}:flex", 5..5),
            Some(10..10)
        );
        assert_eq!(
            super::literal_word_range(r"dark\u{3a}/50", 5..5),
            Some(10..10)
        );
        assert_eq!(
            super::literal_word_range(r"dark\u{3a}", 5..5),
            Some(10..10)
        );
        assert_eq!(super::literal_word_range("", 0..0), Some(0..0));
        assert_eq!(super::literal_word_range(r"\u{1f600}a", 0..0), Some(0..0));
        assert_eq!(super::literal_word_range(r"\u{1f600}a", 4..4), Some(9..9));
        assert_eq!(super::literal_word_range(r"\u{1f600}a", 2..2), None);
        assert_eq!(
            super::literal_word_range(r"dark\u{3a}:flex", std::ops::Range { start: 6, end: 4 }),
            None
        );
        assert_eq!(super::literal_word_range(r"dark\u{3a}:flex", 99..99), None);
        assert_eq!(super::literal_word_range(r"bad\q", 0..0), None);
    }
}
