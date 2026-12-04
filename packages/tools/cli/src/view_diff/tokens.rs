//! Shared token-stream comparison, macro pre-scan, and `ParsedViewCall` nesting helpers for
//! `view_diff`.

use nativeview_view_syntax::{ByteSpan, Lex, ParsedViewCall, Tok};

/// Zero-allocation byte scan checking whether `view` (as a standalone identifier, not preceded by
/// `.`) followed by `!` and `{`, `(`, or `[` appears anywhere in `src`. Rejects `rsx! { view { } }`
/// and `obj.view! { }` immediately without lexing.
pub(super) fn may_contain_view_macro(src: &str) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i + 5 <= len {
        let Some(rel) = src[i..].find("view") else {
            return false;
        };
        let pos = i + rel;
        let prev_ok = pos == 0 || (!is_ident_byte(bytes[pos - 1]) && bytes[pos - 1] != b'.');
        let after_view = pos + 4;
        let next_ok = after_view < len && !is_ident_byte(bytes[after_view]);
        if prev_ok && next_ok {
            let mut j = skip_ascii_ws(bytes, after_view);
            if j < len && bytes[j] == b'!' {
                j = skip_ascii_ws(bytes, j + 1);
                if j < len && matches!(bytes[j], b'{' | b'(' | b'[') {
                    return true;
                }
            }
        }
        i = after_view;
    }
    false
}

/// Returns `true` iff `lex` contains at least one `view! { ... }` / `view!(...)` / `view![...]`
/// invocation outside `macro_rules!` definitions, comments, string literals, and `.view!` method
/// positions (matching `nativeview_view_syntax::scanner::is_view_macro_at`).
pub(super) fn lex_has_view_macro(lex: &Lex<'_>) -> bool {
    let end = lex.len();
    let mut pos = 0usize;
    while pos + 2 < end {
        if let Some(after) = skip_macro_rules_at(lex, pos, end) {
            pos = after;
            continue;
        }
        if lex.is_ident(pos, "view")
            && lex.is_punct(pos + 1, b'!')
            && matches!(lex.punct_byte(pos + 2), Some(b'{' | b'(' | b'['))
            && lex.close(pos + 2) < end
            && !(pos > 0 && lex.is_punct(pos - 1, b'.'))
        {
            return true;
        }
        pos += 1;
    }
    false
}

/// Returns `true` iff `lex` contains at least one `rsx! { ... }` macro invocation outside
/// `macro_rules!` definitions, comments, string literals, and `.rsx!` positions.
pub(super) fn lex_has_rsx_macro(lex: &Lex<'_>) -> bool {
    let end = lex.len();
    let mut pos = 0usize;
    while pos + 2 < end {
        if let Some(after) = skip_macro_rules_at(lex, pos, end) {
            pos = after;
            continue;
        }
        if lex.is_ident(pos, "rsx")
            && lex.is_punct(pos + 1, b'!')
            && lex.is_punct(pos + 2, b'{')
            && lex.close(pos + 2) < end
            && !(pos > 0 && lex.is_punct(pos - 1, b'.'))
        {
            return true;
        }
        pos += 1;
    }
    false
}

fn skip_macro_rules_at(lex: &Lex<'_>, pos: usize, end: usize) -> Option<usize> {
    if pos + 3 < end
        && lex.is_ident(pos, "macro_rules")
        && lex.is_punct(pos + 1, b'!')
        && lex.ident(pos + 2).is_some()
        && matches!(lex.punct_byte(pos + 3), Some(b'{' | b'(' | b'['))
    {
        let close = lex.close(pos + 3);
        if close < end {
            return Some(close + 1);
        }
    }
    None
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

pub(super) fn lex_streams_equal(a: &Lex<'_>, b: &Lex<'_>) -> bool {
    a.len() == b.len()
        && (0..a.len()).all(|i| a.kind(i) == b.kind(i) && a.text(i) == b.text(i))
}

pub(super) fn token_range_for_span(lex: &Lex<'_>, span: ByteSpan) -> std::ops::Range<usize> {
    let start = lex.tokens.partition_point(|t| t.start < span.start);
    let end = lex.tokens.partition_point(|t| t.end <= span.end);
    start..end.max(start)
}

pub(super) fn single_string_token<'a>(lex: &'a Lex<'a>, span: ByteSpan) -> Option<(&'a str, bool)> {
    let range = token_range_for_span(lex, span);
    if range.len() != 1 {
        return None;
    }
    match lex.kind(range.start) {
        Tok::Str => Some((lex.text(range.start), false)),
        Tok::RawStr => Some((lex.text(range.start), true)),
        _ => None,
    }
}

/// Computes parent and direct-child nesting indices for pre-order `ParsedViewCall`s.
pub(super) fn compute_call_nesting(calls: &[ParsedViewCall]) -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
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
