//! Token-aware `view!` walker scanning element `( ... )` arguments for banned inline CSS
//! `style:` / `"style":` / `r#style:` string attributes while permitting typed `TypedStyle`
//! values (`style: TypedStyle::new()...`, `style: move || TypedStyle::new()...`, `style: row_s`).

use proc_macro2::{Delimiter, Spacing, TokenTree};
use syn::LitStr;

use crate::{line_at, Violation};

use super::rsx_walk::{
    find_body_brace, is_brace_group, is_ident, is_punct, is_rsx_macro_delimiter, is_rust_keyword,
    scan_if_chain, scan_macro_for_nested_rsx, scan_rsx_children,
};

pub(super) fn scan_view_children(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    out: &mut Vec<Violation>,
) {
    let mut pos = 0;
    while pos < tokens.len() {
        pos = scan_one_view_child(rel, raw, tokens, pos, out);
    }
}

fn scan_one_view_child(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    pos: usize,
    out: &mut Vec<Violation>,
) -> usize {
    let len = tokens.len();
    if is_punct(&tokens[pos], ',') || is_punct(&tokens[pos], ';') {
        return pos + 1;
    }
    if is_punct(&tokens[pos], '#')
        && tokens
            .get(pos + 1)
            .is_some_and(|t| matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket))
    {
        return pos + 2;
    }
    if pos + 2 < len
        && is_punct(&tokens[pos + 1], '!')
        && let TokenTree::Group(ref g) = tokens[pos + 2]
        && is_rsx_macro_delimiter(g.delimiter())
    {
        if is_ident(&tokens[pos], "view") {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_children(rel, raw, &inner, out);
            return pos + 3;
        }
        if is_ident(&tokens[pos], "rsx") {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_rsx_children(rel, raw, &inner, out);
            return pos + 3;
        }
    }
    if is_ident(&tokens[pos], "if") {
        return scan_if_chain(rel, raw, tokens, pos + 1, scan_view_children, out);
    }
    if is_ident(&tokens[pos], "for") {
        let Some(body_idx) = find_body_brace(tokens, pos + 1, true) else {
            scan_macro_for_nested_rsx(rel, raw, &tokens[pos + 1..], out);
            return len;
        };
        scan_macro_for_nested_rsx(rel, raw, &tokens[pos + 1..body_idx], out);
        if let TokenTree::Group(ref g) = tokens[body_idx] {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_children(rel, raw, &inner, out);
        }
        return body_idx + 1;
    }
    if is_ident(&tokens[pos], "match") {
        let Some(arms_idx) = find_body_brace(tokens, pos + 1, false) else {
            scan_macro_for_nested_rsx(rel, raw, &tokens[pos + 1..], out);
            return len;
        };
        scan_macro_for_nested_rsx(rel, raw, &tokens[pos + 1..arms_idx], out);
        if let TokenTree::Group(ref g) = tokens[arms_idx] {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_match_arms(rel, raw, &inner, out);
        }
        return arms_idx + 1;
    }
    if let TokenTree::Group(ref g) = tokens[pos] {
        let inner: Vec<TokenTree> = g.stream().into_iter().collect();
        scan_macro_for_nested_rsx(rel, raw, &inner, out);
        return pos + 1;
    }

    // Element or component invocation: `[::] Path [::<Generics>] [( args )] [{ children }]`.
    let mut cur = pos;
    if cur + 1 < len && is_punct(&tokens[cur], ':') && is_punct(&tokens[cur + 1], ':') {
        cur += 2;
    }
    if cur < len
        && let TokenTree::Ident(ref id) = tokens[cur]
        && !is_rust_keyword(&id.to_string())
    {
        cur += 1;
        while cur + 2 < len && is_punct(&tokens[cur], ':') && is_punct(&tokens[cur + 1], ':') {
            if matches!(&tokens[cur + 2], TokenTree::Ident(_)) {
                cur += 3;
            } else if is_punct(&tokens[cur + 2], '<') {
                cur = skip_angle_generics(tokens, cur + 2);
            } else {
                break;
            }
        }
        if cur < len
            && let TokenTree::Group(ref g) = tokens[cur]
            && g.delimiter() == Delimiter::Parenthesis
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_element_args(rel, raw, &inner, out);
            cur += 1;
        }
        if cur < len
            && let TokenTree::Group(ref g) = tokens[cur]
            && g.delimiter() == Delimiter::Brace
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_children(rel, raw, &inner, out);
            cur += 1;
        }
        return cur;
    }
    pos + 1
}

fn scan_view_match_arms(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    out: &mut Vec<Violation>,
) {
    let mut pos = 0;
    while pos < tokens.len() {
        let pat_start = pos;
        while pos + 1 < tokens.len()
            && !(is_punct(&tokens[pos], '=') && is_punct(&tokens[pos + 1], '>'))
        {
            pos += 1;
        }
        if pos + 1 >= tokens.len() {
            scan_macro_for_nested_rsx(rel, raw, &tokens[pat_start..], out);
            break;
        }
        scan_macro_for_nested_rsx(rel, raw, &tokens[pat_start..pos], out);
        pos += 2; // skip `=>`
        if pos >= tokens.len() {
            break;
        }
        if let TokenTree::Group(ref g) = tokens[pos]
            && g.delimiter() == Delimiter::Brace
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            scan_view_children(rel, raw, &inner, out);
            pos += 1;
            if pos < tokens.len() && is_punct(&tokens[pos], ',') {
                pos += 1;
            }
        } else {
            let body_start = pos;
            while pos < tokens.len() && !is_punct(&tokens[pos], ',') {
                pos += 1;
            }
            scan_view_children(rel, raw, &tokens[body_start..pos], out);
            if pos < tokens.len() && is_punct(&tokens[pos], ',') {
                pos += 1;
            }
        }
    }
}

fn skip_angle_generics(tokens: &[TokenTree], start: usize) -> usize {
    let mut depth = 0usize;
    let mut cur = start;
    while cur < tokens.len() {
        if is_punct(&tokens[cur], '<') {
            depth += 1;
        } else if is_punct(&tokens[cur], '>') {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return cur + 1;
            }
        }
        cur += 1;
    }
    tokens.len()
}

fn scan_view_element_args(
    rel: &str,
    raw: &str,
    tokens: &[TokenTree],
    out: &mut Vec<Violation>,
) {
    let mut pos = 0;
    while pos < tokens.len() {
        let mut end = pos;
        while end < tokens.len() && !is_punct(&tokens[end], ',') {
            end += 1;
        }
        let mut arg = &tokens[pos..end];
        while arg.len() >= 2
            && is_punct(&arg[0], '#')
            && matches!(&arg[1], TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket)
        {
            arg = &arg[2..];
        }
        if arg.len() >= 3
            && let TokenTree::Punct(ref colon) = arg[1]
            && colon.as_char() == ':'
            && !(colon.spacing() == Spacing::Joint && is_punct(&arg[2], ':'))
        {
            let val = &arg[2..];
            match &arg[0] {
                TokenTree::Literal(lit) => {
                    if let Ok(parsed) = syn::parse_str::<LitStr>(&lit.to_string())
                        && parsed.value() == "style"
                    {
                        let line = lit.span().start().line;
                        out.push(Violation::new(
                            rel,
                            line,
                            line_at(raw, line),
                            "view! `\"style\":` attribute is banned (zero runtime CSS parser); use `style: TypedStyle::new()...`",
                        ));
                    }
                }
                TokenTree::Ident(id) => {
                    let raw_name = id.to_string();
                    let unraw = raw_name.strip_prefix("r#").unwrap_or(&raw_name);
                    if unraw == "style" && is_banned_css_style_value(val) {
                        let line = id.span().start().line;
                        out.push(Violation::new(
                            rel,
                            line,
                            line_at(raw, line),
                            "view! inline CSS `style:` string attribute is banned (zero runtime CSS parser); use `style: TypedStyle::new()...`",
                        ));
                    }
                }
                _ => {}
            }
            scan_macro_for_nested_rsx(rel, raw, val, out);
        } else {
            scan_macro_for_nested_rsx(rel, raw, arg, out);
        }
        pos = end + usize::from(end < tokens.len() && is_punct(&tokens[end], ','));
    }
}

/// Returns `true` when a `view!` `style: <expr>` value is an inline CSS string expression
/// (`"..."`, `&"..."`, `format!(...)`, `concat!(...)`, `String::from(...)`, `Cow::Borrowed(...)`,
/// `Some("...")`, `move || "..."`, `move || { ...; format!(...) }`, etc.).
///
/// Permits all typed `TypedStyle` expressions (`TypedStyle::new()...`, `move || { let p = ...;
/// TypedStyle::new()... }`, `row_style.clone()`, `style_sig`, `ImpactStyle::Medium`, `None`).
fn is_banned_css_style_value(tokens: &[TokenTree]) -> bool {
    let mut cur = tokens;
    for _ in 0..8 {
        if cur.is_empty() {
            return false;
        }
        // Strip leading `&` / `&mut`.
        if is_punct(&cur[0], '&') {
            cur = &cur[1..];
            if cur.first().is_some_and(|t| is_ident(t, "mut")) {
                cur = &cur[1..];
            }
            continue;
        }
        // Strip leading closure header (`[move] |...| [-> Ret]`).
        let closure_start = usize::from(
            cur.len() >= 2 && is_ident(&cur[0], "move") && is_punct(&cur[1], '|'),
        );
        if cur.get(closure_start).is_some_and(|t| is_punct(t, '|')) {
            let mut idx = closure_start + 1;
            while idx < cur.len() && !is_punct(&cur[idx], '|') {
                idx += 1;
            }
            if idx < cur.len() {
                idx += 1;
                if idx + 1 < cur.len() && is_punct(&cur[idx], '-') && is_punct(&cur[idx + 1], '>') {
                    idx += 2;
                    while idx < cur.len() && !is_brace_group(&cur[idx]) {
                        idx += 1;
                    }
                }
                cur = &cur[idx..];
                continue;
            }
        }
        // Unwrap single parenthesized or braced expression (evaluating trailing expr of block).
        if cur.len() == 1
            && let TokenTree::Group(ref g) = cur[0]
        {
            match g.delimiter() {
                Delimiter::Parenthesis => {
                    let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                    return is_banned_css_style_value(&inner);
                }
                Delimiter::Brace => {
                    let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                    let tail_start = inner
                        .iter()
                        .rposition(|t| is_punct(t, ';'))
                        .map_or(0, |i| i + 1);
                    return is_banned_css_style_value(&inner[tail_start..]);
                }
                _ => {}
            }
        }
        // Unwrap `Some(...)` / `Option::Some(...)`.
        if let Some(TokenTree::Group(g)) = cur.last()
            && g.delimiter() == Delimiter::Parenthesis
            && path_ends_with(&cur[..cur.len() - 1], &["Some"])
        {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            return is_banned_css_style_value(&inner);
        }
        break;
    }

    if cur.is_empty() {
        return false;
    }
    // 1. Direct string literal (`"..."`, `"..." .to_string()`, `"..." .into()`, `r#"..."#`).
    if let TokenTree::Literal(ref lit) = cur[0]
        && syn::parse_str::<LitStr>(&lit.to_string()).is_ok()
    {
        return true;
    }
    // 2. `[::][path::]format!(...)` or `concat!(...)`.
    if let Some(bang) = cur.iter().position(|t| is_punct(t, '!'))
        && bang > 0
        && cur.get(bang + 1).is_some_and(|t| matches!(t, TokenTree::Group(_)))
        && (path_ends_with(&cur[..bang], &["format"]) || path_ends_with(&cur[..bang], &["concat"]))
    {
        return true;
    }
    // 3. String constructors: `String::from(...)`, `Cow::Borrowed(...)`, `Cow::Owned(...)`,
    //    `TextProp::Static(...)`, `FlatStr::from(...)`.
    if let Some(paren_idx) = cur
        .iter()
        .position(|t| matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis))
    {
        let head = &cur[..paren_idx];
        if path_ends_with(head, &["String", "from"])
            || path_ends_with(head, &["Cow", "Borrowed"])
            || path_ends_with(head, &["Cow", "Owned"])
            || path_ends_with(head, &["TextProp", "Static"])
            || path_ends_with(head, &["FlatStr", "from"])
        {
            return true;
        }
    }
    false
}

/// Returns `true` when `tokens` is a valid Rust path `[::] Ident (:: Ident)*` ending in `suffix`.
fn path_ends_with(tokens: &[TokenTree], suffix: &[&str]) -> bool {
    let mut segs: Vec<String> = Vec::new();
    let mut i = if tokens.len() >= 2 && is_punct(&tokens[0], ':') && is_punct(&tokens[1], ':') {
        2
    } else {
        0
    };
    while i < tokens.len() {
        let TokenTree::Ident(ref id) = tokens[i] else {
            return false;
        };
        segs.push(id.to_string());
        i += 1;
        if i == tokens.len() {
            break;
        }
        if i + 1 < tokens.len() && is_punct(&tokens[i], ':') && is_punct(&tokens[i + 1], ':') {
            i += 2;
        } else {
            return false;
        }
    }
    segs.len() >= suffix.len()
        && segs[segs.len() - suffix.len()..]
            .iter()
            .zip(suffix.iter())
            .all(|(a, b)| a == b)
}
