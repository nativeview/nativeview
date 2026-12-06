//! Shared token-stream comparison and `view!` site nesting helpers for `view_diff`.

use std::ops::Range;

use nativeview_view_syntax::{ByteSpan, Lex, Tok, ViewSite};

/// `true` iff `a[ra]` and `b[rb]` hold the same token kinds and texts (comments and whitespace
/// never reach the token stream).
pub(super) fn token_ranges_equal(a: &Lex<'_>, ra: Range<usize>, b: &Lex<'_>, rb: Range<usize>) -> bool {
    ra.len() == rb.len()
        && ra.zip(rb).all(|(i, j)| a.kind(i) == b.kind(j) && a.text(i) == b.text(j))
}

pub(super) fn token_range_for_span(lex: &Lex<'_>, span: ByteSpan) -> std::ops::Range<usize> {
    let start = lex.tokens.partition_point(|t| t.start < span.start);
    let end = lex.tokens.partition_point(|t| t.end <= span.end);
    start..end.max(start)
}

pub(super) fn single_string_token<'a>(lex: Lex<'a>, span: ByteSpan) -> Option<(&'a str, bool)> {
    let range = token_range_for_span(&lex, span);
    if range.len() != 1 {
        return None;
    }
    match lex.kind(range.start) {
        Tok::Str => Some((lex.text(range.start), false)),
        Tok::RawStr => Some((lex.text(range.start), true)),
        _ => None,
    }
}

/// Computes parent and direct-child nesting indices for pre-order `view!` sites.
pub(super) fn compute_site_nesting(calls: &[ViewSite]) -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
    let mut parents = vec![None; calls.len()];
    let mut children = vec![Vec::new(); calls.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (idx, call) in calls.iter().enumerate() {
        while let Some(&top) = stack.last() {
            if calls[top].macro_span.end <= call.macro_span.start {
                stack.pop();
            } else {
                break;
            }
        }
        if let Some(&parent) = stack.last() {
            parents[idx] = Some(parent);
            children[parent].push(idx);
        }
        stack.push(idx);
    }
    (parents, children)
}

/// Verifies every token in `old_lex[old_range]` outside `old_skip` matches 1:1 with every token in
/// `new_lex[new_range]` outside `new_skip`.
pub(super) fn match_tokens_skipping_spans(
    old_lex: &Lex<'_>,
    old_range: std::ops::Range<usize>,
    old_skip: &[ByteSpan],
    new_lex: &Lex<'_>,
    new_range: std::ops::Range<usize>,
    new_skip: &[ByteSpan],
) -> Result<(), String> {
    let mut oi = old_range.start;
    let mut ni = new_range.start;
    let mut os_idx = 0usize;
    let mut ns_idx = 0usize;

    loop {
        oi = advance_past_skips(old_lex, oi, old_range.end, old_skip, &mut os_idx);
        ni = advance_past_skips(new_lex, ni, new_range.end, new_skip, &mut ns_idx);
        match (oi < old_range.end, ni < new_range.end) {
            (false, false) => return Ok(()),
            (true, true) => {
                if old_lex.kind(oi) != new_lex.kind(ni) || old_lex.text(oi) != new_lex.text(ni) {
                    let line = new_lex.line_col(new_lex.tokens[ni].start).line;
                    return Err(format!(
                        "Rust code outside patchable view! blocks changed (line {line})"
                    ));
                }
                oi += 1;
                ni += 1;
            }
            _ => {
                let offset = new_lex
                    .tokens
                    .get(ni)
                    .map_or(new_lex.src.len(), |t| t.start);
                let line = new_lex.line_col(offset).line;
                return Err(format!(
                    "Rust code outside patchable view! blocks changed (line {line})"
                ));
            }
        }
    }
}

fn advance_past_skips(
    lex: &Lex<'_>,
    mut idx: usize,
    end: usize,
    skips: &[ByteSpan],
    skip_idx: &mut usize,
) -> usize {
    while idx < end {
        let tok = lex.tokens[idx];
        while *skip_idx < skips.len() && skips[*skip_idx].end <= tok.start {
            *skip_idx += 1;
        }
        if *skip_idx < skips.len() && tok.start >= skips[*skip_idx].start {
            idx += 1;
            continue;
        }
        break;
    }
    idx
}
