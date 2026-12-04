//! Full-file `view! { ... }` scanner and Rust expression-boundary helpers shared by the parser.

use crate::ast::{assign_anchors, ParsedViewCall};
use crate::lexer::{ByteSpan, Lex, Tok};
use crate::parser::parse_block_tokens;
use crate::SyntaxError;

/// Scans an entire `.rs` source file for every `view! { ... }` invocation (including nested
/// invocations inside Rust expressions/closures), parses each body, and assigns deterministic
/// file-order ordinals and `AnchorKey`s.
pub fn scan_file_views(src: &str, rel_file: &str) -> Result<Vec<ParsedViewCall>, SyntaxError> {
    let lex = Lex::tokenize(src).map_err(SyntaxError::from)?;
    let mut calls = Vec::new();
    let mut next_ordinal = 0u32;
    scan_range(&lex, 0, lex.len(), rel_file, &mut next_ordinal, &mut calls)?;
    Ok(calls)
}

fn is_view_macro_at(lex: &Lex<'_>, pos: usize, end: usize) -> bool {
    pos + 2 < end
        && lex.is_ident(pos, "view")
        && lex.is_punct(pos + 1, b'!')
        && lex.is_punct(pos + 2, b'{')
        && lex.close(pos + 2) < end
}

fn scan_range(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    rel_file: &str,
    next_ordinal: &mut u32,
    out: &mut Vec<ParsedViewCall>,
) -> Result<(), SyntaxError> {
    let mut pos = start;
    while pos + 2 < end {
        if is_view_macro_at(lex, pos, end) {
            let open = pos + 2;
            let close = lex.close(open);
            let ordinal = *next_ordinal;
            *next_ordinal += 1;

            let macro_span = ByteSpan::new(lex.tokens[pos].start, lex.tokens[close].end);
            let body_span = ByteSpan::new(lex.tokens[open].end, lex.tokens[close].start);
            let mut root = parse_block_tokens(lex, open + 1, close, body_span)?;
            assign_anchors(&mut root, rel_file, ordinal);
            out.push(ParsedViewCall {
                ordinal,
                macro_span,
                body_span,
                root,
            });
            // Recursively discover nested `view! { ... }` inside expressions/args.
            scan_range(lex, open + 1, close, rel_file, next_ordinal, out)?;
            pos = close + 1;
            continue;
        }
        pos += 1;
    }
    Ok(())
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
                        b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'&'
                            | b'|' | b'.'
                    )
                ))
        {
            return Some(cur);
        }
        cur = lex.step_over(cur);
    }
    None
}

/// Finds the opening `{` of an `if`, `match`, or `for` body, skipping struct-pattern braces,
/// block expressions in operand position, closure bodies (`key |x| { x.id }`), and match
/// expressions inside the header.
pub(crate) fn find_head_body_brace(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    is_for_tail: bool,
) -> Option<usize> {
    let mut cur = start;
    let mut operand_expected = true;
    let mut pending_match_arms = 0u32;
    while cur < end {
        if lex.is_ident(cur, "let") {
            cur = find_binding_eq(lex, cur + 1, end)? + 1;
            operand_expected = true;
            continue;
        }
        if lex.is_punct(cur, b'{') {
            let close = lex.close(cur);
            let is_head_expr = if operand_expected {
                true
            } else if pending_match_arms > 0 {
                pending_match_arms -= 1;
                true
            } else {
                token_continues_expr(lex, close + 1, end)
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
        }
        let is_group = lex.is_punct(cur, b'(') || lex.is_punct(cur, b'[');
        operand_expected = !is_group && token_expects_operand(lex, cur, is_for_tail);
        cur = lex.step_over(cur);
    }
    None
}

fn token_expects_operand(lex: &Lex<'_>, idx: usize, is_for_tail: bool) -> bool {
    match lex.kind(idx) {
        Tok::Punct => !matches!(lex.punct_byte(idx), Some(b')' | b']' | b'}' | b'?')),
        Tok::Ident => {
            let t = lex.text(idx);
            (is_for_tail && t == "key")
                || matches!(
                    t,
                    "if" | "in"
                        | "return"
                        | "move"
                        | "unsafe"
                        | "async"
                        | "loop"
                        | "const"
                        | "break"
                        | "match"
                )
        }
        _ => false,
    }
}

fn token_continues_expr(lex: &Lex<'_>, idx: usize, end: usize) -> bool {
    if idx >= end {
        return false;
    }
    if lex.is_ident(idx, "as") {
        return true;
    }
    matches!(
        lex.punct_byte(idx),
        Some(
            b'.' | b'?'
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
