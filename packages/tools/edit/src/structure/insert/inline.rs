//! Inline single-line sibling insertion and inline-to-multiline container expansion helpers shared
//! by `Insert` and `Move`.

use nativeview_view_syntax::{Lex, ViewBlock};

use crate::change::Change;

use super::super::format::{RawMove, SiblingSep, token_from};
use super::super::locate::LocatedNode;
use super::InsertSnippetPlan;

pub(super) fn insert_inline_sibling(
    lex: &Lex<'_>,
    dest: &LocatedNode<'_>,
    close_tok: usize,
    before: bool,
    sep: SiblingSep,
    snippet: &str,
) -> InsertSnippetPlan {
    let target_span = dest.node.span();
    if before {
        let text = format!("{snippet}{} ", sep.as_str());
        return InsertSnippetPlan {
            changes: vec![Change::new(target_span.start..target_span.start, text)],
            inserted_change_idx: 0,
            inserted_rel_start: 0,
            inserted_rel_end: snippet.len(),
            extra_moves: Vec::new(),
        };
    }

    let tok_after = token_from(lex, target_span.end);
    let sep_tok = (tok_after < close_tok
        && ((sep == SiblingSep::Comma && lex.is_punct(tok_after, b','))
            || (sep == SiblingSep::Semi && lex.is_punct(tok_after, b';'))))
    .then_some(tok_after);

    if sep != SiblingSep::None {
        let is_last = dest.index_in_block + 1 == dest.parent_block.children.len();
        if let Some(st) = sep_tok
            && is_last
        {
            let pos = lex.tokens[st].end;
            let text = format!(" {snippet}{}", sep.as_str());
            return InsertSnippetPlan {
                changes: vec![Change::new(pos..pos, text)],
                inserted_change_idx: 0,
                inserted_rel_start: 1,
                inserted_rel_end: 1 + snippet.len(),
                extra_moves: Vec::new(),
            };
        }
        let prefix = format!("{} ", sep.as_str());
        let text = format!("{prefix}{snippet}");
        return InsertSnippetPlan {
            changes: vec![Change::new(target_span.end..target_span.end, text)],
            inserted_change_idx: 0,
            inserted_rel_start: prefix.len(),
            inserted_rel_end: prefix.len() + snippet.len(),
            extra_moves: Vec::new(),
        };
    }

    let text = format!(" {snippet}");
    InsertSnippetPlan {
        changes: vec![Change::new(target_span.end..target_span.end, text)],
        inserted_change_idx: 0,
        inserted_rel_start: 1,
        inserted_rel_end: 1 + snippet.len(),
        extra_moves: Vec::new(),
    }
}

/// Expands an inline `{ Child1 Child2 }` block to multiline while inserting `snippet` at
/// `insert_idx` and optionally skipping `skip_child_idx` (used when `Move` reorders a child inside
/// its own inline parent).
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_inline_container_with_insert(
    src: &str,
    cb: &ViewBlock,
    open_end: usize,
    close_start: usize,
    parent_indent: &str,
    child_indent: &str,
    nl: &str,
    sep: SiblingSep,
    insert_idx: usize,
    snippet: &str,
    skip_child_idx: Option<usize>,
) -> InsertSnippetPlan {
    let mut out = String::new();
    let mut extra_moves = Vec::new();
    let mut ins_start = 0usize;
    let mut ins_end = 0usize;
    let mut inserted = false;

    let first_start = cb.children[0].span().start;
    let lead = src[open_end..first_start].trim();
    if !lead.is_empty() {
        out.push_str(nl);
        out.push_str(child_indent);
        out.push_str(lead);
    }

    let mut emitted_pos = 0usize;
    for (idx, child) in cb.children.iter().enumerate() {
        if !inserted && emitted_pos == insert_idx {
            out.push_str(nl);
            out.push_str(child_indent);
            ins_start = out.len();
            out.push_str(snippet);
            ins_end = out.len();
            out.push_str(sep.as_str());
            inserted = true;
        }
        if skip_child_idx == Some(idx) {
            continue;
        }
        let sp = child.span();
        out.push_str(nl);
        out.push_str(child_indent);
        let cs = out.len();
        out.push_str(&src[sp.start..sp.end]);
        let ce = out.len();
        out.push_str(sep.as_str());
        extra_moves.push(RawMove {
            change_idx: 0,
            old_start: sp.start,
            old_end: sp.end,
            rel_start: cs,
            rel_end: ce,
        });
        emitted_pos += 1;
    }

    if !inserted {
        out.push_str(nl);
        out.push_str(child_indent);
        ins_start = out.len();
        out.push_str(snippet);
        ins_end = out.len();
        out.push_str(sep.as_str());
    }

    if let Some(last) = cb.children.last() {
        let last_end = last.span().end;
        let tail = src[last_end..close_start]
            .trim()
            .trim_start_matches([',', ';'])
            .trim();
        if !tail.is_empty() {
            out.push_str(nl);
            out.push_str(child_indent);
            out.push_str(tail);
        }
    }

    out.push_str(nl);
    out.push_str(parent_indent);

    InsertSnippetPlan {
        changes: vec![Change::new(open_end..close_start, out)],
        inserted_change_idx: 0,
        inserted_rel_start: ins_start,
        inserted_rel_end: ins_end,
        extra_moves,
    }
}
