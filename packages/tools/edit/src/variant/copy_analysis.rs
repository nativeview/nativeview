//! `Copy`-type recognition and format-string `{ident}` capture scanning for closure analysis.

use std::collections::BTreeSet;

use nativeview_view_syntax::Lex;

use super::{ComponentFn, collect_pat_ident_names};

/// Collects parameter and local binding names in `comp` whose declared type (or `&expr` shared
/// borrow) is guaranteed `Copy`, so moving them into a closure never invalidates later uses.
pub(crate) fn known_copy_bindings(lex: &Lex<'_>, comp: &ComponentFn) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut cur = comp.params_open + 1;
    let end = comp.params_close;
    while cur < end {
        while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
            cur = lex.close(cur + 1) + 1;
        }
        if cur < end && lex.is_ident(cur, "mut") {
            cur += 1;
        }
        let pat_start = cur;
        let mut colon = None;
        while cur < end && !lex.is_punct(cur, b',') {
            if colon.is_none() && lex.is_punct(cur, b':') && !lex.is_punct(cur + 1, b':') {
                colon = Some(cur);
            }
            cur = lex.step_over(cur);
        }
        if let Some(c) = colon
            && c + 1 < cur
        {
            let ty_text = lex.src[lex.tokens[c + 1].start..lex.tokens[cur - 1].end].trim();
            if is_known_copy_type(ty_text) {
                collect_pat_ident_names(lex, pat_start, c, &mut out);
            }
        }
        if cur < end && lex.is_punct(cur, b',') {
            cur += 1;
        }
    }

    let mut i = comp.body_open + 1;
    while i < comp.body_close {
        if lex.is_ident(i, "let") {
            let pat_start = i + 1;
            let mut pat_end = pat_start;
            while pat_end < comp.body_close
                && !lex.is_punct(pat_end, b'=')
                && !lex.is_punct(pat_end, b';')
                && !(lex.is_punct(pat_end, b':') && !lex.is_punct(pat_end + 1, b':'))
            {
                pat_end = lex.step_over(pat_end);
            }
            if pat_end < comp.body_close && lex.is_punct(pat_end, b':') {
                let ty_start = pat_end + 1;
                let mut ty_end = ty_start;
                while ty_end < comp.body_close
                    && !lex.is_punct(ty_end, b'=')
                    && !lex.is_punct(ty_end, b';')
                {
                    ty_end = lex.step_over(ty_end);
                }
                if ty_start < ty_end {
                    let ty_text =
                        lex.src[lex.tokens[ty_start].start..lex.tokens[ty_end - 1].end].trim();
                    if is_known_copy_type(ty_text) {
                        collect_pat_ident_names(lex, pat_start, pat_end, &mut out);
                    }
                }
                i = ty_end;
                continue;
            }
            if pat_end < comp.body_close
                && lex.is_punct(pat_end, b'=')
                && pat_end + 1 < comp.body_close
                && lex.is_punct(pat_end + 1, b'&')
                && !(pat_end + 2 < comp.body_close && lex.is_ident(pat_end + 2, "mut"))
            {
                collect_pat_ident_names(lex, pat_start, pat_end, &mut out);
            }
            i = pat_end;
            continue;
        }
        i += 1;
    }
    out
}

pub(crate) fn is_known_copy_type(ty: &str) -> bool {
    let t = ty.trim();
    if t.is_empty() {
        return false;
    }
    if let Some(rest) = t.strip_prefix('&') {
        let rest = rest.trim_start();
        let rest = if let Some(after_quote) = rest.strip_prefix('\'') {
            after_quote
                .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                .trim_start()
        } else {
            rest
        };
        return !rest.starts_with("mut ") && !rest.starts_with("mut\t") && rest != "mut";
    }
    if t.starts_with("*const")
        || t.starts_with("*mut")
        || t.starts_with("fn(")
        || t.starts_with("fn ")
    {
        return true;
    }
    if t == "()" {
        return true;
    }
    if let Some(inner) = t.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return !inner.is_empty()
            && split_top_level_commas(inner)
                .iter()
                .all(|p| is_known_copy_type(p));
    }
    if let Some(inner) = t
        .strip_prefix("Option<")
        .or_else(|| t.strip_prefix("core::option::Option<"))
        .or_else(|| t.strip_prefix("std::option::Option<"))
        .and_then(|s| s.strip_suffix('>'))
    {
        return is_known_copy_type(inner);
    }
    let head = t.split('<').next().unwrap_or(t).trim();
    let leaf = head.rsplit("::").next().unwrap_or(head).trim();
    matches!(
        leaf,
        "bool"
            | "char"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
            | "Signal"
            | "ReadSignal"
            | "WriteSignal"
            | "Memo"
            | "LocalSignal"
            | "RwSignal"
            | "NodeId"
            | "SurfaceId"
            | "Key64"
            | "ColorRgba"
    )
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' | b'>' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let part = s[start..idx].trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Extracts `{ident}` / `{ident:...}` format-argument captures from a string literal token.
pub(crate) fn format_string_idents(lex: &Lex<'_>, t: usize) -> Option<Vec<String>> {
    let raw = lex.text(t);
    let inner = unwrap_string_literal(raw)?;
    if !inner.contains('{') {
        return None;
    }
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                i += 2;
                continue;
            }
            i += 1;
            let start = i;
            if i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if i < bytes.len() && matches!(bytes[i], b'}' | b':') {
                    out.push(inner[start..i].to_owned());
                }
            }
        } else if bytes[i] == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
            i += 2;
        } else {
            i += 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn unwrap_string_literal(raw: &str) -> Option<&str> {
    if let Some(rest) = raw.strip_prefix('"') {
        return rest.strip_suffix('"');
    }
    if let Some(rest) = raw.strip_prefix('r') {
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        let after = &rest[hashes..];
        let body = after.strip_prefix('"')?;
        let end_delim_len = 1 + hashes;
        if body.len() >= end_delim_len
            && body.as_bytes()[body.len() - end_delim_len] == b'"'
            && body.as_bytes()[body.len() - hashes..]
                .iter()
                .all(|&b| b == b'#')
        {
            return Some(&body[..body.len() - end_delim_len]);
        }
    }
    None
}
