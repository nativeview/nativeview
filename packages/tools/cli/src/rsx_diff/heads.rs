//! Control-flow heads inside `rsx!`: finds the body `{` of `if` / `for` / `match` so pattern,
//! condition and iterator literals stay Rust rather than being read as RSX text.

use super::lexer::{Lex, Tok};

/// Skips one token, or a whole `{}` / `()` / `[]` group.
pub(super) fn skip_token_or_group(lex: Lex<'_>, pos: usize) -> usize {
    if lex.is_punct(pos, b'{') || lex.is_punct(pos, b'(') || lex.is_punct(pos, b'[') {
        lex.close(pos) + 1
    } else {
        pos + 1
    }
}

/// Whether token `i` leaves the parser expecting an operand, so a following `{` opens a block
/// expression (part of the head) rather than the body.
fn expects_operand(lex: Lex<'_>, i: usize) -> bool {
    match lex.kind(i) {
        Tok::Punct => !matches!(lex.src.as_bytes()[lex.start(i)], b')' | b']' | b'}' | b'?'),
        Tok::Ident => matches!(
            lex.text(i),
            "if" | "in"
                | "return"
                | "move"
                | "unsafe"
                | "async"
                | "loop"
                | "const"
                | "break"
                | "match"
                | "else"
        ),
        _ => false,
    }
}

/// Whether the token at `k` continues an expression after a `{ .. }` group.
fn continues_expr(lex: Lex<'_>, k: usize, end: usize) -> bool {
    k < end
        && (lex.is_ident(k, "as")
            || (lex.kind(k) == Tok::Punct
                && matches!(
                    lex.src.as_bytes()[lex.start(k)],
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
                )))
}

/// Index of the depth-0 binding `=` of a `let` pattern (not `==`, `=>`, `<=`, `..=`, `+=`, ...).
fn find_let_eq(lex: Lex<'_>, mut cur: usize, end: usize) -> Option<usize> {
    while cur < end {
        if lex.is_punct(cur, b'=')
            && !lex.is_punct(cur + 1, b'=')
            && !lex.is_punct(cur + 1, b'>')
            && !(cur > 0
                && lex.kind(cur - 1) == Tok::Punct
                && b"=!<>+-*/%^&|.".contains(&lex.src.as_bytes()[lex.start(cur - 1)]))
        {
            return Some(cur);
        }
        cur = skip_token_or_group(lex, cur);
    }
    None
}

/// Finds the body `{` of an `if`/`match` head (or, with `is_for`, a `for PAT in EXPR` head)
/// starting at `start`. Part of the head, never the body:
/// - struct-pattern braces (`if let S { .. } = s`, `for S { .. } in xs`, let-chains);
/// - block expressions in operand position (`if { a } {`);
/// - `match` arms and nested `if` / `else` bodies inside the head (`if if a { b } else { c } {`);
/// - braces followed by an operator.
pub(super) fn find_body_brace(
    lex: Lex<'_>,
    start: usize,
    end: usize,
    is_for: bool,
) -> Option<usize> {
    let mut cur = start;
    if is_for {
        while !lex.is_ident(cur, "in") {
            if cur >= end {
                return None;
            }
            cur = skip_token_or_group(lex, cur);
        }
        cur += 1;
    }
    let mut operand_expected = true;
    // Bodies the head itself still owes: `match` arms and nested `if` bodies.
    let mut pending_bodies = 0u32;
    while cur < end {
        if lex.is_ident(cur, "let") {
            cur = find_let_eq(lex, cur + 1, end)? + 1;
            operand_expected = true;
            continue;
        }
        if lex.is_punct(cur, b'{') {
            let close = lex.close(cur);
            let is_head = if operand_expected {
                true
            } else if pending_bodies > 0 {
                pending_bodies -= 1;
                true
            } else {
                continues_expr(lex, close + 1, end)
            };
            if !is_head {
                return Some(cur);
            }
            cur = close + 1;
            operand_expected = false;
            // `else { .. }` of a nested `if` expression; `else if` re-enters via the `if` arm.
            if lex.is_ident(cur, "else") && lex.is_punct(cur + 1, b'{') {
                cur = lex.close(cur + 1) + 1;
            }
            continue;
        }
        if lex.is_ident(cur, "match") || lex.is_ident(cur, "if") {
            pending_bodies += 1;
        }
        let is_group = lex.is_punct(cur, b'(') || lex.is_punct(cur, b'[');
        operand_expected = !is_group && expects_operand(lex, cur);
        cur = skip_token_or_group(lex, cur);
    }
    None
}
