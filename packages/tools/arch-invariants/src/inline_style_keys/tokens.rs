//! Shared token helpers for the `view!` inline-style walker: macro recursion, `if`/`else` chain
//! bodies, and control-flow body-brace detection over `proc_macro2` token trees.

use proc_macro2::{Delimiter, TokenTree};

use crate::Violation;

use super::view_walk::scan_view_children;

/// Recurses through outer macros (`vec!`, `macro_rules!`) into every nested `view!` invocation.
pub(super) fn scan_macro_for_nested_views(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    out: &mut Vec<Violation>,
) {
    let mut i = 0;
    while i < tokens.len() {
        if i + 2 < tokens.len()
            && is_ident(&tokens[i], "view")
            && is_punct(&tokens[i + 1], '!')
            && let TokenTree::Group(ref g) = tokens[i + 2]
            && is_macro_delimiter(g.delimiter())
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_children(rel, raw, &inner, out);
            i += 3;
            continue;
        }
        if let TokenTree::Group(ref g) = tokens[i] {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_macro_for_nested_views(rel, raw, &inner, out);
        }
        i += 1;
    }
}

pub(super) fn scan_if_chain(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    mut pos: usize,
    scan_body: fn(&str, &str, &[TokenTree], &mut Vec<Violation>),
    out: &mut Vec<Violation>,
) -> usize {
    loop {
        let Some(body_idx) = find_body_brace(tokens, pos, false) else {
            scan_macro_for_nested_views(rel, raw, &tokens[pos..], out);
            return tokens.len();
        };
        scan_macro_for_nested_views(rel, raw, &tokens[pos..body_idx], out);
        if let TokenTree::Group(ref g) = tokens[body_idx] {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_body(rel, raw, &inner, out);
        }
        pos = body_idx + 1;
        if pos >= tokens.len() || !is_ident(&tokens[pos], "else") {
            return pos;
        }
        pos += 1;
        if pos < tokens.len() && is_ident(&tokens[pos], "if") {
            pos += 1;
        } else if pos < tokens.len()
            && let TokenTree::Group(ref g) = tokens[pos]
            && g.delimiter() == Delimiter::Brace
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_body(rel, raw, &inner, out);
            return pos + 1;
        } else {
            return pos;
        }
    }
}

pub(super) fn is_ident(tok: &TokenTree, name: &str) -> bool {
    matches!(tok, TokenTree::Ident(id) if id == name)
}

pub(super) fn is_punct(tok: &TokenTree, ch: char) -> bool {
    matches!(tok, TokenTree::Punct(p) if p.as_char() == ch)
}

pub(super) fn is_brace_group(tok: &TokenTree) -> bool {
    matches!(tok, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace)
}

pub(super) fn is_macro_delimiter(delim: Delimiter) -> bool {
    matches!(
        delim,
        Delimiter::Brace | Delimiter::Parenthesis | Delimiter::Bracket
    )
}

pub(super) fn is_rust_keyword(ident: &str) -> bool {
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
    )
}

fn expects_operand(tok: &TokenTree) -> bool {
    match tok {
        TokenTree::Punct(p) => p.as_char() != '?',
        TokenTree::Ident(id) => matches!(
            id.to_string().as_str(),
            "if" | "in"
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

fn continues_expr(tokens: &[TokenTree], k: usize) -> bool {
    let Some(tok) = tokens.get(k) else {
        return false;
    };
    match tok {
        TokenTree::Ident(id) => id == "as",
        TokenTree::Punct(p) => matches!(
            p.as_char(),
            '.' | '?' | '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '^' | '&' | '|'
        ),
        _ => false,
    }
}

fn find_let_eq(tokens: &[TokenTree], mut cur: usize) -> Option<usize> {
    while cur < tokens.len() {
        if is_punct(&tokens[cur], '=')
            && !tokens
                .get(cur + 1)
                .is_some_and(|t| is_punct(t, '=') || is_punct(t, '>'))
            && !(cur > 0
                && matches!(
                    &tokens[cur - 1],
                    TokenTree::Punct(p) if matches!(
                        p.as_char(),
                        '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '^' | '&' | '|' | '.'
                    )
                ))
        {
            return Some(cur);
        }
        cur += 1;
    }
    None
}

pub(super) fn find_body_brace(tokens: &[TokenTree], start: usize, is_for: bool) -> Option<usize> {
    let mut cur = start;
    if is_for {
        while !tokens.get(cur).is_some_and(|t| is_ident(t, "in")) {
            if cur >= tokens.len() {
                return None;
            }
            cur += 1;
        }
        cur += 1;
    }
    let mut operand_expected = true;
    let mut pending_match_arms = 0u32;
    while cur < tokens.len() {
        if is_ident(&tokens[cur], "let") {
            cur = find_let_eq(tokens, cur + 1)? + 1;
            operand_expected = true;
            continue;
        }
        if is_brace_group(&tokens[cur]) {
            let is_head = if operand_expected {
                true
            } else if pending_match_arms > 0 {
                pending_match_arms -= 1;
                true
            } else {
                continues_expr(tokens, cur + 1)
            };
            if !is_head {
                return Some(cur);
            }
            cur += 1;
            operand_expected = false;
            continue;
        }
        if is_ident(&tokens[cur], "match") {
            pending_match_arms += 1;
        }
        let is_group = matches!(
            &tokens[cur],
            TokenTree::Group(g) if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket)
        );
        operand_expected = !is_group && expects_operand(&tokens[cur]);
        cur += 1;
    }
    None
}
