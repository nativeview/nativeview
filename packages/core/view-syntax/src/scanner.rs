//! Full-file `view!` scanner and Rust expression-boundary helpers shared by the parser.

use crate::SyntaxError;
use crate::ast::{ParsedViewCall, ViewBlock};
use crate::lexer::{ByteSpan, Lex, LexTables, Tok};
use crate::parser::parse_block_tokens;

/// Location of one `view!` invocation in a [`Lex`], found without parsing its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewSite {
    /// 0-based file-order (pre-order) ordinal; equals the site's index in the scan output.
    pub ordinal: u32,
    /// Token index of the opening delimiter (`{`, `(`, `[`).
    pub open: usize,
    /// Token index of the matching closing delimiter.
    pub close: usize,
    /// Byte span from `view` identifier through the closing delimiter.
    pub macro_span: ByteSpan,
    /// Byte span of the inner body tokens between the delimiters.
    pub body_span: ByteSpan,
}

impl ViewSite {
    /// Parses this site's body.
    pub fn parse(&self, lex: &Lex<'_>) -> Result<ViewBlock, SyntaxError> {
        parse_block_tokens(lex, self.open + 1, self.close, self.body_span)
    }
}

/// Scans an entire `.rs` source file for every `view! { ... }` / `view!(...)` / `view![...]`
/// invocation (skipping `macro_rules!` definitions, including nested invocations inside
/// expressions/closures), isolates per-call parse errors into [`ParsedViewCall::body`], and
/// assigns deterministic file-order ordinals and 1-based `LineCol` spans.
pub fn scan_file_views(src: &str) -> Result<Vec<ParsedViewCall>, SyntaxError> {
    let tables = LexTables::tokenize(src).map_err(SyntaxError::from)?;
    Ok(scan_lex_views(&tables.lex(src)))
}

/// Scans an already-tokenized [`Lex`] for every `view!` invocation and parses each body.
pub fn scan_lex_views(lex: &Lex<'_>) -> Vec<ParsedViewCall> {
    let mut sites = Vec::new();
    scan_lex_view_sites(lex, &mut sites);
    sites
        .iter()
        .map(|site| ParsedViewCall {
            ordinal: site.ordinal,
            macro_span: site.macro_span,
            macro_start: lex.line_col(site.macro_span.start),
            macro_end: lex.line_col(site.macro_span.end),
            body_span: site.body_span,
            body: site.parse(lex),
        })
        .collect()
}

/// Replaces `out` with every `view!` invocation site of `lex` in pre-order (outer before nested),
/// without parsing any body.
pub fn scan_lex_view_sites(lex: &Lex<'_>, out: &mut Vec<ViewSite>) {
    out.clear();
    scan_range(lex, 0, lex.len(), out);
}

/// If `lex` starts a `macro_rules! <name> { ... }` definition at `pos`, returns the token index
/// immediately after its closing delimiter.
pub fn is_macro_rules_at(lex: &Lex<'_>, pos: usize, end: usize) -> Option<usize> {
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

fn is_view_macro_at(lex: &Lex<'_>, pos: usize, end: usize) -> bool {
    pos + 2 < end
        && lex.is_ident(pos, "view")
        && lex.is_punct(pos + 1, b'!')
        && matches!(lex.punct_byte(pos + 2), Some(b'{' | b'(' | b'['))
        && lex.close(pos + 2) < end
        && !(pos > 0 && lex.is_punct(pos - 1, b'.'))
}

fn scan_range(lex: &Lex<'_>, start: usize, end: usize, out: &mut Vec<ViewSite>) {
    let mut pos = start;
    while pos + 2 < end {
        if let Some(after_macro_def) = is_macro_rules_at(lex, pos, end) {
            pos = after_macro_def;
            continue;
        }
        if is_view_macro_at(lex, pos, end) {
            let open = pos + 2;
            let close = lex.close(open);
            out.push(ViewSite {
                ordinal: out.len() as u32,
                open,
                close,
                macro_span: ByteSpan::new(lex.tokens[pos].start, lex.tokens[close].end),
                body_span: ByteSpan::new(lex.tokens[open].end, lex.tokens[close].start),
            });
            // Recursively discover nested `view!` invocations inside expressions/args.
            scan_range(lex, open + 1, close, out);
            pos = close + 1;
            continue;
        }
        pos += 1;
    }
}

pub(crate) fn find_fat_arrow(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    let mut cur = start;
    while cur + 1 < end {
        if lex.is_punct(cur, b'=') && lex.is_punct(cur + 1, b'>') {
            return Some(cur);
        }
        cur = lex.step_over(cur);
    }
    None
}

pub(crate) fn find_binding_eq(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    let mut cur = start;
    while cur < end {
        if lex.is_punct(cur, b'=')
            && !lex.is_punct(cur + 1, b'=')
            && !lex.is_punct(cur + 1, b'>')
            && !(cur > 0
                && matches!(
                    lex.punct_byte(cur - 1),
                    Some(
                        b'=' | b'!'
                            | b'<'
                            | b'>'
                            | b'+'
                            | b'-'
                            | b'*'
                            | b'/'
                            | b'%'
                            | b'^'
                            | b'&'
                            | b'|'
                            | b'.'
                    )
                ))
        {
            return Some(cur);
        }
        cur = lex.step_over(cur);
    }
    None
}

/// Header kind controlling `find_head_body_brace` disambiguation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadKind {
    IfCond,
    MatchScrutinee,
    ForTail,
}

/// Finds the opening `{` of an `if`, `match`, or `for` body, skipping struct-pattern braces,
/// block expressions in operand position, nested `if`/`else` and `match` bodies, closure bodies
/// (including `|x| -> Ret { ... }` return types), and respecting open-ended ranges `0.. { ... }`.
pub(crate) fn find_head_body_brace(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    kind: HeadKind,
) -> Option<usize> {
    let is_for_tail = kind == HeadKind::ForTail;
    let allow_else_cont = kind != HeadKind::IfCond;
    let mut cur = start;
    let mut operand_expected = true;
    let mut pending_match_arms = 0u32;
    let mut pending_if_bodies = 0u32;
    let mut in_closure_params = false;

    while cur < end {
        if in_closure_params {
            if lex.is_punct(cur, b'|') {
                in_closure_params = false;
                cur = skip_closure_return_type(lex, cur + 1, end);
                operand_expected = true;
                continue;
            }
            cur = lex.step_over(cur);
            continue;
        }
        if lex.is_ident(cur, "let") {
            cur = find_binding_eq(lex, cur + 1, end)? + 1;
            operand_expected = true;
            continue;
        }
        if lex.is_punct(cur, b'|') {
            if operand_expected {
                if is_adjacent_double_pipe(lex, cur, end) {
                    cur = skip_closure_return_type(lex, cur + 2, end);
                    operand_expected = true;
                    continue;
                }
                in_closure_params = true;
                cur += 1;
                continue;
            } else if is_adjacent_double_pipe(lex, cur, end) {
                cur += 2;
                operand_expected = true;
                continue;
            }
        }
        if lex.is_punct(cur, b'{') {
            let close = lex.close(cur);
            let is_open_range_end = is_for_tail
                && cur >= start + 2
                && lex.is_punct(cur - 1, b'.')
                && lex.is_punct(cur - 2, b'.');
            let is_head_expr = if pending_if_bodies > 0 {
                pending_if_bodies -= 1;
                true
            } else if pending_match_arms > 0 {
                pending_match_arms -= 1;
                true
            } else if operand_expected && !is_open_range_end {
                true
            } else {
                token_continues_expr(lex, close + 1, end, allow_else_cont)
            };
            if !is_head_expr {
                return Some(cur);
            }
            cur = close + 1;
            operand_expected = false;
            continue;
        }
        if lex.is_ident(cur, "match") {
            pending_match_arms += 1;
        } else if lex.is_ident(cur, "if") {
            pending_if_bodies += 1;
        }
        let is_group = lex.is_punct(cur, b'(') || lex.is_punct(cur, b'[');
        let is_for_key_clause = is_for_tail
            && lex.is_ident(cur, "key")
            && cur > start
            && token_can_end_expr(lex, cur - 1);
        operand_expected = !is_group && (is_for_key_clause || token_expects_operand(lex, cur));
        cur = lex.step_over(cur);
    }
    None
}

/// Returns `true` when `pos` and `pos + 1` are two adjacent `|` tokens with no whitespace between
/// them (i.e. Rust's `||` token, never two separate `|` tokens such as `a | |b| c`).
#[inline]
pub(crate) fn is_adjacent_double_pipe(lex: &Lex<'_>, pos: usize, limit: usize) -> bool {
    pos + 1 < limit
        && lex.is_punct(pos, b'|')
        && lex.is_punct(pos + 1, b'|')
        && lex.span(pos).end == lex.span(pos + 1).start
}

/// If `pos` begins with `->`, skips a closure return type up to its mandatory `{` body token.
pub(crate) fn skip_closure_return_type(lex: &Lex<'_>, pos: usize, end: usize) -> usize {
    if !(pos + 1 < end && lex.is_punct(pos, b'-') && lex.is_punct(pos + 1, b'>')) {
        return pos;
    }
    let mut cur = pos + 2;
    let mut angle_depth = 0u32;
    while cur < end {
        if angle_depth == 0 && lex.is_punct(cur, b'{') {
            return cur;
        }
        if lex.is_punct(cur, b'<') {
            angle_depth += 1;
            cur += 1;
            continue;
        }
        if lex.is_punct(cur, b'>') && angle_depth > 0 {
            if !(cur > pos && lex.is_punct(cur - 1, b'-')) {
                angle_depth -= 1;
            }
            cur += 1;
            continue;
        }
        cur = lex.step_over(cur);
    }
    cur
}

pub(crate) fn token_expects_operand(lex: &Lex<'_>, idx: usize) -> bool {
    match lex.kind(idx) {
        Tok::Punct => !matches!(lex.punct_byte(idx), Some(b')' | b']' | b'}' | b'?')),
        Tok::Ident => matches!(
            lex.text(idx),
            "if" | "else"
                | "in"
                | "let"
                | "as"
                | "ref"
                | "mut"
                | "return"
                | "move"
                | "unsafe"
                | "async"
                | "loop"
                | "const"
                | "break"
                | "match"
        ),
        _ => false,
    }
}

/// Returns `true` when token `idx` can terminate a Rust expression (used to recognize `for ... key`
/// clause boundaries without mistaking `&key`, `*key`, `0..=key`, or `key.chars()` for the clause).
pub(crate) fn token_can_end_expr(lex: &Lex<'_>, idx: usize) -> bool {
    match lex.kind(idx) {
        Tok::Number | Tok::Str | Tok::RawStr | Tok::OtherLit => true,
        Tok::Punct => matches!(lex.punct_byte(idx), Some(b')' | b']' | b'}' | b'?')),
        Tok::Ident => !token_expects_operand(lex, idx),
    }
}

fn token_continues_expr(lex: &Lex<'_>, idx: usize, end: usize, allow_else: bool) -> bool {
    if idx >= end {
        return false;
    }
    if lex.is_ident(idx, "as") || (allow_else && lex.is_ident(idx, "else")) {
        return true;
    }
    matches!(
        lex.punct_byte(idx),
        Some(
            b'.' | b'?'
                | b'('
                | b'['
                | b'='
                | b'!'
                | b'<'
                | b'>'
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'^'
                | b'&'
                | b'|'
        )
    )
}

pub(crate) fn is_control_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "if" | "else"
            | "for"
            | "match"
            | "while"
            | "loop"
            | "let"
            | "move"
            | "async"
            | "unsafe"
            | "return"
            | "fn"
            | "struct"
            | "enum"
            | "impl"
            | "mod"
            | "use"
            | "in"
            | "const"
            | "break"
            | "continue"
    )
}
