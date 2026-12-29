//! Lexical analysis and argument substitution helpers for link-time function inlining.

use crate::minify::{IdentKind, for_each_ident_kind};

fn skip_string(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'"' {
            return i + 1;
        } else {
            i += 1;
        }
    }
    i
}

pub(super) fn is_unsafe_expr(expr: &str, own_name: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b';' | b'{' | b'}' => return true,
            b'=' if bytes.get(i + 1) == Some(&b'>') => return true,
            b'=' if bytes.get(i + 1) != Some(&b'=')
                && (i == 0 || !matches!(bytes[i - 1], b'=' | b'!' | b'<' | b'>')) =>
            {
                return true;
            }
            _ => i += 1,
        }
    }
    let mut out = Vec::new();
    for_each_ident_kind(expr, |_, ident, kind| {
        if kind == IdentKind::Code
            && (ident == own_name
                || matches!(
                    ident,
                    "let" | "const" | "var" | "function" | "return" | "throw"
                        | "delete" | "yield" | "await" | "this" | "arguments" | "eval"
                ))
        {
            out.push(());
        }
    });
    !out.is_empty()
}

pub(super) fn is_simple_call_expr(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    if bytes.is_empty() || *bytes.last().unwrap_or(&0) != b')' {
        return false;
    }
    let mut i = 0usize;
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    if !is_start(bytes[0]) {
        return false;
    }
    while i < bytes.len() && is_part(bytes[i]) {
        i += 1;
    }
    // Allow optional `.prop` (e.g. `__rt.vec_dealloc(...)`).
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        if !bytes.get(i).copied().is_some_and(is_start) {
            return false;
        }
        while i < bytes.len() && is_part(bytes[i]) {
            i += 1;
        }
    }
    if bytes.get(i) != Some(&b'(') {
        return false;
    }
    find_matching_paren(expr, i) == Some(bytes.len() - 1)
}

/// Checks each param occurs at most once in `expr`, and whether all params appear in strict
/// unconditional left-to-right order `0, 1, ..., n-1`.
pub(super) fn analyze_param_uses(expr: &str, params: &[String]) -> (bool, bool) {
    let mut counts = vec![0usize; params.len()];
    let mut order: Vec<usize> = Vec::with_capacity(params.len());
    for_each_ident_kind(expr, |_, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        if let Some(pos) = params.iter().position(|p| p == ident) {
            counts[pos] += 1;
            order.push(pos);
        }
    });
    if counts.iter().any(|&c| c > 1) {
        return (false, false);
    }
    let has_branching = expr_has_short_circuit(expr);
    let in_order_strict = !has_branching
        && order.len() == params.len()
        && order.iter().enumerate().all(|(i, &p)| i == p);
    (true, in_order_strict)
}

fn expr_has_short_circuit(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'?' => return true,
            b'&' if bytes.get(i + 1) == Some(&b'&') => return true,
            b'|' if bytes.get(i + 1) == Some(&b'|') => return true,
            _ => i += 1,
        }
    }
    false
}

pub(super) fn is_decl_or_new(text: &str, at: usize) -> bool {
    let prefix = text[..at].trim_end();
    prefix.ends_with("function")
        || prefix.ends_with("new")
            && !prefix.as_bytes()[..prefix.len() - 3]
                .last()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
}

pub(super) fn is_void_stmt_pos(bytes: &[u8], start: usize, end: usize) -> bool {
    let prev = prev_non_ws(bytes, start);
    let next = next_non_ws(bytes, end);
    matches!(prev, Some(b'{' | b';' | b'}')) && matches!(next, Some(b';' | b'}'))
}

fn prev_non_ws(bytes: &[u8], mut pos: usize) -> Option<u8> {
    while pos > 0 {
        pos -= 1;
        if !matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            return Some(bytes[pos]);
        }
    }
    None
}

pub(in crate::link) fn next_non_ws(bytes: &[u8], mut pos: usize) -> Option<u8> {
    while pos < bytes.len() {
        if !matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            return Some(bytes[pos]);
        }
        pos += 1;
    }
    None
}

pub(super) fn find_matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

pub(super) fn split_args(args_str: &str) -> Vec<&str> {
    if args_str.trim().is_empty() {
        return Vec::new();
    }
    let bytes = args_str.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let (mut paren, mut brack, mut brace, mut i) = (0usize, 0usize, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'(' => {
                paren += 1;
                i += 1;
            }
            b')' => {
                paren = paren.saturating_sub(1);
                i += 1;
            }
            b'[' => {
                brack += 1;
                i += 1;
            }
            b']' => {
                brack = brack.saturating_sub(1);
                i += 1;
            }
            b'{' => {
                brace += 1;
                i += 1;
            }
            b'}' => {
                brace = brace.saturating_sub(1);
                i += 1;
            }
            b',' if paren == 0 && brack == 0 && brace == 0 => {
                out.push(args_str[start..i].trim());
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(args_str[start..].trim());
    out
}

pub(super) fn is_atomic_pure(expr: &str) -> bool {
    let s = expr.trim();
    if s.is_empty() {
        return false;
    }
    if matches!(s, "void 0" | "null" | "true" | "false" | "!0" | "!1") {
        return true;
    }
    let b = s.as_bytes();
    if b[0] == b'"' && b.len() >= 2 && b[b.len() - 1] == b'"' {
        // Check it is a single string literal.
        let mut i = 1;
        while i + 1 < b.len() {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                return false;
            } else {
                i += 1;
            }
        }
        return i == b.len() - 1;
    }
    if (b[0].is_ascii_digit() || (b[0] == b'-' && b.len() > 1 && b[1].is_ascii_digit()))
        && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.' || *c == b'n')
    {
        return true;
    }
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    is_start(b[0]) && b[1..].iter().all(|&c| is_part(c))
}

pub(super) fn substitute_params(expr: &str, params: &[String], args: &[&str]) -> String {
    if params.is_empty() {
        return expr.to_owned();
    }
    let bytes = expr.as_bytes();
    let mut out = String::with_capacity(expr.len() + 16);
    let mut cursor = 0usize;
    for_each_ident_kind(expr, |at, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        if let Some(pos) = params.iter().position(|p| p == ident) {
            let arg = args[pos];
            out.push_str(&expr[cursor..at]);
            let prev = prev_non_ws(bytes, at);
            let next = next_non_ws(bytes, at + ident.len());
            let in_delim = matches!(prev, None | Some(b'(' | b',' | b'[' | b':'))
                && matches!(next, None | Some(b')' | b',' | b']' | b'}'));
            let adj_hazard = (prev == Some(b'-') && arg.starts_with('-'))
                || (prev == Some(b'+') && arg.starts_with('+'))
                || (next == Some(b'.') && arg.as_bytes().first().is_some_and(u8::is_ascii_digit));
            if !adj_hazard && (is_atomic_pure(arg) || (in_delim && !has_top_level_comma(arg))) {
                out.push_str(arg);
            } else {
                out.push('(');
                out.push_str(arg);
                out.push(')');
            }
            cursor = at + ident.len();
        }
    });
    out.push_str(&expr[cursor..]);
    out
}

fn has_top_level_comma(s: &str) -> bool {
    split_args(s).len() > 1
}

pub(super) fn needs_outer_parens(inlined: &str, bytes: &[u8], start: usize, end: usize) -> bool {
    let prev = prev_non_ws(bytes, start);
    let next = next_non_ws(bytes, end);
    if (prev == Some(b'-') && inlined.starts_with('-'))
        || (prev == Some(b'+') && inlined.starts_with('+'))
        || (next == Some(b'.') && inlined.as_bytes().first().is_some_and(u8::is_ascii_digit))
    {
        return true;
    }
    if is_atomic_pure(inlined) || is_simple_call_expr(inlined) {
        return false;
    }
    // Safe without outer parens in `x = <inlined>;`, `return <inlined>;`, `f(<inlined>)`, `a[<inlined>]`.
    let safe_prev = matches!(prev, Some(b'=' | b'(' | b',' | b'[' | b':' | b';' | b'{'));
    let safe_next = matches!(next, Some(b';' | b')' | b',' | b']' | b'}'));
    let starts_object = inlined.starts_with('{');
    if starts_object && matches!(prev, Some(b';' | b'{' | b'}')) {
        return true;
    }
    !(safe_prev && safe_next && !has_top_level_comma(inlined))
}
