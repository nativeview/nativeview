//! Structural `Remove` operation and shared clean node-deletion [`Change`] builder reused by
//! `Move`.

use nativeview_view_syntax::{Lex, LexTables, SyntaxError};

use crate::change::Change;
use crate::edit::EditError;

use super::StructuralEdit;
use super::format::{finalize_edit, line_start, token_from};
use super::locate::{LocatedNode, ParentBlockKind, ParsedViewDoc};

/// Plans removing the `view!` node at `target_offset`.
pub(crate) fn plan_remove_in(src: &str, target_offset: usize) -> Result<StructuralEdit, EditError> {
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);
    let doc = ParsedViewDoc::parse(&lex);
    let target = doc.locate(&lex, target_offset).ok_or(EditError::NoCode)?;
    let changes = plan_remove_changes(&lex, &target);
    finalize_edit(src, changes, Vec::new(), None)
}

/// Computes the minimal non-overlapping byte deletion [`Change`]s removing `target` cleanly:
///
/// - Unbraced `match` arm (`Pat => Target()`): replaces `target` with `()` so `match` stays valid.
/// - Multiline owned line(s): deletes the full owned line(s) and trailing `,`/`;` while preserving
///   surrounding comments and inline trailing comments on other lines.
/// - Inline siblings (`Node { A() B() }` or `Node { A(), B() }`): deletes only the node + one
///   separator/whitespace gap, never eating the line or neighboring comments.
pub(crate) fn plan_remove_changes(lex: &Lex<'_>, target: &LocatedNode<'_>) -> Vec<Change> {
    let src = lex.src;
    let span = target.node.span();

    // Unbraced `match` arm (`Pat => Target()`): replace with `()` so the match arm stays valid Rust.
    if matches!(
        target.parent_kind,
        ParentBlockKind::MatchArm { braced: None, .. }
    ) {
        return vec![Change::new(span.start..span.end, "()")];
    }

    let close_tok = target.parent_kind.braces().map_or(lex.len(), |(_, c)| c);
    let sep_tok = immediate_trailing_sep(lex, span.end, close_tok);
    let end_with_sep = sep_tok.map_or(span.end, |t| lex.tokens[t].end);

    let ls = line_start(src, span.start);
    let only_ws_before = src[ls..span.start].bytes().all(|b| b == b' ' || b == b'\t');

    let next_nl = src[end_with_sep..].find('\n').map(|i| end_with_sep + i + 1);
    let raw_line_end = next_nl.map_or(src.len(), |e| e - 1);
    let rest_of_line = src[end_with_sep..raw_line_end]
        .strip_suffix('\r')
        .unwrap_or(&src[end_with_sep..raw_line_end]);

    // Check if the node owns its line(s): nothing before it on its start line, and after it on its
    // end line only whitespace (or a single-line `//` comment on that deleted line with no other
    // tokens on the line).
    let rest_trimmed = rest_of_line.trim();
    let owns_lines = only_ws_before
        && (rest_trimmed.is_empty()
            || (rest_trimmed.starts_with("//")
                && !has_token_before(lex, end_with_sep, raw_line_end)));

    if owns_lines {
        let del_end = next_nl.unwrap_or(src.len());
        return vec![Change::new(ls..del_end, "")];
    }

    // Inline sibling removal: never delete the whole line!
    let siblings = &target.parent_block.children;
    let idx = target.index_in_block;

    // Case A: sole inline child inside `{ Target() }` — keep braces clean.
    if siblings.len() == 1 {
        if let Some((open_tok, close_tok)) = target.parent_kind.braces() {
            let open_end = lex.tokens[open_tok].end;
            let close_start = lex.tokens[close_tok].start;
            let before_blank = src[open_end..span.start].trim().is_empty();
            let after_blank = src[end_with_sep..close_start].trim().is_empty();
            if before_blank && after_blank && !src[open_end..close_start].contains('\n') {
                return vec![Change::new(open_end..close_start, "")];
            }
        }
        return vec![Change::new(span.start..end_with_sep, "")];
    }

    // Case B: has a next sibling on the same line (e.g. `A() B()` or `A(), B()`).
    if let Some(next_sib) = siblings.get(idx + 1) {
        let next_start = next_sib.span().start;
        if let Some(st) = sep_tok {
            let sep_start = lex.tokens[st].start;
            let sep_end = lex.tokens[st].end;
            let gap_before_sep = src[span.end..sep_start].trim().is_empty();
            let gap_after_sep = src[sep_end..next_start].trim().is_empty();
            if gap_before_sep && gap_after_sep && !src[sep_end..next_start].contains('\n') {
                return vec![Change::new(span.start..next_start, "")];
            }
            if gap_before_sep {
                return vec![Change::new(span.start..sep_end, "")];
            }
            return vec![
                Change::new(span.start..span.end, ""),
                Change::new(sep_start..sep_end, ""),
            ];
        }
        if src[span.end..next_start].trim().is_empty() && !src[span.end..next_start].contains('\n')
        {
            return vec![Change::new(span.start..next_start, "")];
        }
        return vec![Change::new(span.start..span.end, "")];
    }

    // Case C: last inline sibling (`A() B()` or `A(), B()`): eat preceding separator/space if clean.
    if let Some(prev_sib) = idx.checked_sub(1).map(|p| &siblings[p]) {
        let prev_end = prev_sib.span().end;
        let prev_sep = immediate_trailing_sep(lex, prev_end, close_tok);
        if let Some(pst) = prev_sep {
            let ps_start = lex.tokens[pst].start;
            let ps_end = lex.tokens[pst].end;
            let gap_after = src[ps_end..span.start].trim().is_empty();
            if ps_start == prev_end && gap_after && !src[prev_end..span.start].contains('\n') {
                return vec![Change::new(prev_end..end_with_sep, "")];
            }
            if gap_after && !src[ps_start..span.start].contains('\n') {
                return vec![Change::new(ps_start..end_with_sep, "")];
            }
            // Keep any comment between prev_sib's comma and target.
            return vec![
                Change::new(ps_start..ps_end, ""),
                Change::new(span.start..end_with_sep, ""),
            ];
        }
        if src[prev_end..span.start].trim().is_empty() && !src[prev_end..span.start].contains('\n')
        {
            return vec![Change::new(prev_end..end_with_sep, "")];
        }
    }

    vec![Change::new(span.start..end_with_sep, "")]
}

fn immediate_trailing_sep(lex: &Lex<'_>, end_offset: usize, close_tok: usize) -> Option<usize> {
    let tok = token_from(lex, end_offset);
    if tok >= close_tok {
        return None;
    }
    if !(lex.is_punct(tok, b',') || lex.is_punct(tok, b';')) {
        return None;
    }
    if lex.src[end_offset..lex.tokens[tok].start].contains('\n') {
        return None;
    }
    Some(tok)
}

fn has_token_before(lex: &Lex<'_>, from_offset: usize, limit_offset: usize) -> bool {
    let tok = token_from(lex, from_offset);
    tok < lex.len() && lex.tokens[tok].start < limit_offset
}
