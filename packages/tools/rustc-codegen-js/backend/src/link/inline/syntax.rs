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
    let (mut paren, mut brack, mut brace) = (0usize, 0usize, 0usize);
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            b'\'' | b'`' | b';' => return true,
            b'(' => {
                paren += 1;
                i += 1;
            }
            b')' => {
                if paren == 0 {
                    return true;
                }
                paren -= 1;
                i += 1;
            }
            b'[' => {
                brack += 1;
                i += 1;
            }
            b']' => {
                if brack == 0 {
                    return true;
                }
                brack -= 1;
                i += 1;
            }
            b'{' => {
                brace += 1;
                i += 1;
            }
            b'}' => {
                if brace == 0 {
                    return true;
                }
                brace -= 1;
                i += 1;
            }
            b'=' if bytes.get(i + 1) == Some(&b'>') => return true,
            b'=' if bytes.get(i + 1) != Some(&b'=')
                && (i == 0 || !matches!(bytes[i - 1], b'=' | b'!' | b'<' | b'>')) =>
            {
                return true;
            }
            _ => i += 1,
        }
    }
    if paren != 0 || brack != 0 || brace != 0 {
        return true;
    }
    let mut unsafe_ident = false;
    for_each_ident_kind(expr, |_, ident, kind| {
        if kind == IdentKind::Code
            && (ident == own_name
                || matches!(
                    ident,
                    "let" | "const" | "var" | "function" | "class" | "return" | "throw"
                        | "delete" | "yield" | "await" | "this" | "arguments" | "eval"
                        | "if" | "else" | "for" | "while" | "do" | "switch" | "try"
                        | "catch" | "finally" | "break" | "continue"
                ))
        {
            unsafe_ident = true;
        }
    });
    unsafe_ident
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
    // Allow chained `.prop` accesses (e.g. `__rt.vec_dealloc(...)`, `__rt.DV.setUint32(...)`).
    while bytes.get(i) == Some(&b'.') {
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
/// unconditional left-to-right order `0, 1, ..., n-1` with a strictly pure, read-free,
/// non-throwing prefix before the last parameter (so substituting effectful arguments preserves
/// exact JS evaluation order).
pub(super) fn analyze_param_uses(expr: &str, params: &[String]) -> (bool, bool) {
    let mut counts = vec![0usize; params.len()];
    let mut order: Vec<(usize, usize)> = Vec::with_capacity(params.len());
    for_each_ident_kind(expr, |at, ident, kind| {
        if kind != IdentKind::Code {
            return;
        }
        if let Some(pos) = params.iter().position(|p| p == ident) {
            counts[pos] += 1;
            order.push((pos, at));
        }
    });
    if counts.iter().any(|&c| c > 1) {
        return (false, false);
    }
    let has_branching = expr_has_short_circuit(expr);
    let max_param_at = order.iter().map(|&(_, at)| at).max().unwrap_or(0);
    let prefix_pure = prefix_is_pure_before(expr, max_param_at, params);
    let in_order_strict = !has_branching
        && prefix_pure
        && order.len() == params.len()
        && order.iter().enumerate().all(|(i, &(p, _))| i == p);
    (true, in_order_strict)
}

/// Whether `expr[..limit]` (everything evaluated before the last parameter) is guaranteed to
/// perform no calls, no mutable memory/property/index reads, and no throwing operations.
fn prefix_is_pure_before(expr: &str, limit: usize, params: &[String]) -> bool {
    let bytes = expr.as_bytes();
    let end = limit.min(bytes.len());
    if end == 0 {
        return true;
    }
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut i = 0usize;
    while i < end {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            // Any completed call/grouped expr or throwing `/` / `%` before a later parameter.
            b')' | b'/' | b'%' => return false,
            // `[` is only allowed in array-literal position, never as an index dereference.
            b'[' => {
                let prev = prev_non_ws(bytes, i);
                if !matches!(
                    prev,
                    None | Some(b'(' | b',' | b':' | b'[' | b'{' | b'+' | b'-' | b'!' | b'~')
                ) {
                    return false;
                }
                i += 1;
            }
            // `.` is allowed only as a float decimal point or an allowlisted immutable static/rt
            // helper directly invoked as `<root>.<prop>(...)`.
            b'.' => {
                if i > 0
                    && bytes[i - 1].is_ascii_digit()
                    && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
                {
                    i += 1;
                    continue;
                }
                let mut root_start = i;
                while root_start > 0 && is_part(bytes[root_start - 1]) {
                    root_start -= 1;
                }
                let root = &expr[root_start..i];
                let prop_start = i + 1;
                let mut prop_end = prop_start;
                while prop_end < bytes.len() && is_part(bytes[prop_end]) {
                    prop_end += 1;
                }
                let prop = &expr[prop_start..prop_end];
                let after_prop = next_non_ws(bytes, prop_end);
                let allowed_root = matches!(
                    root,
                    "Math" | "BigInt" | "Number" | "Object" | "Array" | "ArrayBuffer"
                ) || (root == "__rt" && !matches!(prop, "DV" | "U8" | "sp"));
                if !allowed_root || prop.is_empty() || after_prop != Some(b'(') {
                    return false;
                }
                i = prop_end;
            }
            _ => i += 1,
        }
    }

    let simple_call = is_simple_call_expr(expr);
    let mut ok = true;
    for_each_ident_kind(&expr[..end], |at, ident, kind| {
        if !ok || kind != IdentKind::Code {
            return;
        }
        if params.iter().any(|p| p == ident)
            || matches!(
                ident,
                "true"
                    | "false"
                    | "null"
                    | "undefined"
                    | "void"
                    | "NaN"
                    | "Infinity"
                    | "Math"
                    | "BigInt"
                    | "Number"
                    | "Object"
                    | "Array"
                    | "ArrayBuffer"
                    | "Uint8Array"
            )
        {
            return;
        }
        if ident == "__rt" && bytes.get(at + 4) == Some(&b'.') {
            return;
        }
        // Allow the leading direct callee of a top-level call wrapper `callee(p0, p1, ...)`.
        if at == 0 && simple_call && next_non_ws(bytes, at + ident.len()) == Some(b'(') {
            return;
        }
        ok = false;
    });
    ok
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

fn prev_non_ws_pos(bytes: &[u8], mut pos: usize) -> Option<(usize, u8)> {
    while pos > 0 {
        pos -= 1;
        if !matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            return Some((pos, bytes[pos]));
        }
    }
    None
}

pub(in crate::link) fn prev_non_ws(bytes: &[u8], pos: usize) -> Option<u8> {
    prev_non_ws_pos(bytes, pos).map(|(_, b)| b)
}

/// Whether the non-whitespace token immediately before `pos` is an assignment `=` (`=`, `+=`,
/// etc.), excluding comparisons (`==`, `===`, `!=`, `!==`, `<=`, `>=`).
fn is_assign_eq(bytes: &[u8], pos: usize) -> bool {
    let Some((eq_pos, b'=')) = prev_non_ws_pos(bytes, pos) else {
        return false;
    };
    eq_pos == 0 || !matches!(bytes[eq_pos - 1], b'=' | b'!' | b'<' | b'>')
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

pub(in crate::link) fn find_matching_delim(
    text: &str,
    open: usize,
    open_ch: u8,
    close_ch: u8,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string(bytes, i),
            c if c == open_ch => {
                depth += 1;
                i += 1;
            }
            c if c == close_ch => {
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

pub(super) fn find_matching_paren(text: &str, open: usize) -> Option<usize> {
    find_matching_delim(text, open, b'(', b')')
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

/// Whether `expr` starts with a unary operator (`PREC_UNARY`), which binds looser than member,
/// index, call, and exponentiation operators (`.`, `[`, `(`, `**`).
fn is_unary_form(s: &str) -> bool {
    s.starts_with('-')
        || s.starts_with('!')
        || s.starts_with('+')
        || s.starts_with('~')
        || s.starts_with("void ")
        || s.starts_with("typeof ")
}

fn has_adj_or_postfix_hazard(expr: &str, prev: Option<u8>, next: Option<u8>) -> bool {
    let s = expr.trim();
    if (prev == Some(b'-') && s.starts_with('-')) || (prev == Some(b'+') && s.starts_with('+')) {
        return true;
    }
    if is_unary_form(s) && matches!(next, Some(b'.' | b'[' | b'(' | b'*')) {
        return true;
    }
    if s.as_bytes().first().is_some_and(u8::is_ascii_digit) && next == Some(b'.') {
        return true;
    }
    false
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
            let adj_hazard = has_adj_or_postfix_hazard(arg, prev, next);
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

/// Whether `expr` is a plain identifier or `.prop` member chain (`a.len`, `a.b.c`) with
/// call-level precedence (`PREC_CALL`).
fn is_member_chain(expr: &str) -> bool {
    let b = expr.as_bytes();
    if b.is_empty() {
        return false;
    }
    let is_start = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c == b'$';
    let is_part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut i = 0usize;
    if !is_start(b[0]) {
        return false;
    }
    while i < b.len() && is_part(b[i]) {
        i += 1;
    }
    if i == b.len() {
        return true;
    }
    while i < b.len() {
        if b[i] != b'.' {
            return false;
        }
        i += 1;
        if !b.get(i).copied().is_some_and(is_start) {
            return false;
        }
        while i < b.len() && is_part(b[i]) {
            i += 1;
        }
    }
    true
}

fn preceded_by_return(bytes: &[u8], start: usize) -> bool {
    let mut end = start;
    while end > 0 && matches!(bytes[end - 1], b' ' | b'\t' | b'\n' | b'\r') {
        end -= 1;
    }
    if end < 6 || &bytes[end - 6..end] != b"return" {
        return false;
    }
    end == 6 || {
        let before = bytes[end - 7];
        !(before.is_ascii_alphanumeric() || before == b'_' || before == b'$')
    }
}

pub(super) fn needs_outer_parens(inlined: &str, bytes: &[u8], start: usize, end: usize) -> bool {
    let prev = prev_non_ws(bytes, start);
    let next = next_non_ws(bytes, end);
    if has_adj_or_postfix_hazard(inlined, prev, next) {
        return true;
    }
    if inlined.starts_with('{') {
        let safe_obj_prev = is_assign_eq(bytes, start)
            || matches!(prev, Some(b'(' | b',' | b'[' | b'?'))
            || preceded_by_return(bytes, start);
        if !safe_obj_prev {
            return true;
        }
        if find_matching_delim(inlined, 0, b'{', b'}') == Some(inlined.len() - 1) {
            return false;
        }
    }
    if is_atomic_pure(inlined) || is_simple_call_expr(inlined) || is_member_chain(inlined) {
        return false;
    }
    // Safe without outer parens in `x = <inlined>;`, `return <inlined>;`, `f(<inlined>)`, `a[<inlined>]`.
    let safe_prev = is_assign_eq(bytes, start)
        || matches!(prev, Some(b'(' | b',' | b'[' | b':' | b';' | b'{'))
        || preceded_by_return(bytes, start);
    let safe_next = matches!(next, Some(b';' | b')' | b',' | b']' | b'}'));
    !(safe_prev && safe_next && !has_top_level_comma(inlined))
}
