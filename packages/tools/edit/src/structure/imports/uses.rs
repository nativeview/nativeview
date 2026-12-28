//! Scope-aware Rust `use`-statement parsing, BOM/inner-attribute preamble skipping, and
//! private-only `use` extension/insertion for `Insert`, `Wrap`, and `ExtractComponent`.

use std::collections::BTreeSet;

use nativeview_view_syntax::{Lex, is_macro_rules_at};

use crate::change::Change;

use super::super::format::{detect_newline, line_indent};
use super::KNOWN_UI_COMPONENTS;

/// Plans adding one or more missing symbols from `module_prefix` (e.g. `nativeview::prelude` for
/// `View` / `component`) into the module scope enclosing `target_offset`.
pub(crate) fn plan_missing_prelude_imports(
    lex: &Lex<'_>,
    module_prefix: &str,
    names: &[&str],
    target_offset: usize,
) -> Option<Change> {
    let inline_mod = enclosing_inline_mod(lex, target_offset);
    let (scope_start, scope_end) = inline_mod.map_or((0, lex.len()), |(o, c)| (o + 1, c));
    let missing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !scope_already_imports(lex, scope_start, scope_end, n))
        .collect();
    if missing.is_empty() {
        return None;
    }
    plan_use_insertion(lex, inline_mod, module_prefix, &missing)
}

pub(super) fn plan_use_insertion(
    lex: &Lex<'_>,
    inline_mod: Option<(usize, usize)>,
    module_prefix: &str,
    names: &[&str],
) -> Option<Change> {
    if names.is_empty() {
        return None;
    }
    let src = lex.src;
    let (scope_start, scope_end) = inline_mod.map_or((0, lex.len()), |(o, c)| (o + 1, c));
    if let Some(ch) = extend_existing_use(lex, scope_start, scope_end, module_prefix, names) {
        return Some(ch);
    }

    let scope_indent = inline_mod.map_or_else(String::new, |(o, _)| {
        format!("{}    ", line_indent(src, lex.tokens[o].start))
    });
    let nl = detect_newline(src);
    let import_line = if names.len() == 1 {
        format!("{scope_indent}use {module_prefix}::{};{nl}", names[0])
    } else {
        format!(
            "{scope_indent}use {module_prefix}::{{{}}};{nl}",
            names.join(", ")
        )
    };

    if let Some(last_semi_end) = last_use_end(lex, scope_start, scope_end) {
        let insert_at = src[last_semi_end..]
            .find('\n')
            .map_or(src.len(), |n| last_semi_end + n + 1);
        return Some(Change::new(insert_at..insert_at, import_line));
    }
    if let Some((mod_open, _)) = inline_mod {
        let after_brace = lex.tokens[mod_open].end;
        let at = skip_inner_preamble(lex, scope_start, scope_end, after_brace);
        if at == after_brace
            && !(src[after_brace..].starts_with('\n') || src[after_brace..].starts_with("\r\n"))
        {
            return Some(Change::new(at..at, format!("{nl}{import_line}")));
        }
        return Some(Change::new(at..at, import_line));
    }
    let at = skip_inner_preamble(lex, 0, lex.len(), 0);
    let extra_nl = if at < src.len() && !src[at..].starts_with(['\n', '\r']) {
        nl
    } else {
        ""
    };
    Some(Change::new(at..at, format!("{import_line}{extra_nl}")))
}

/// Advances past UTF-8 BOM, blank lines, `//!` line inner doc comments, `/*! ... */` block inner
/// doc comments, and `#![...]` inner attributes (including multiline attributes) using `lex`.
fn skip_inner_preamble(lex: &Lex<'_>, scope_start: usize, scope_end: usize, start: usize) -> usize {
    let src = lex.src;
    let bytes = src.as_bytes();
    let mut cur = start;
    if cur == 0 && src.starts_with('\u{FEFF}') {
        cur = 3;
    }
    if cur == start && cur > 0 {
        cur = consume_horiz_and_one_nl(src, cur);
    }

    loop {
        let saved = cur;
        while cur < src.len() && matches!(bytes[cur], b' ' | b'\t' | b'\r' | b'\n') {
            cur += 1;
        }
        if src[cur..].starts_with("//!") {
            cur = src[cur..].find('\n').map_or(src.len(), |n| cur + n + 1);
            continue;
        }
        if src[cur..].starts_with("/*!") {
            let mut i = cur + 3;
            let mut depth = 1usize;
            while i + 1 < src.len() && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            cur = consume_horiz_and_one_nl(src, if depth == 0 { i } else { src.len() });
            continue;
        }
        let tok = lex.tokens.partition_point(|t| t.start < cur);
        if tok >= scope_start
            && tok + 2 < scope_end
            && lex.is_punct(tok, b'#')
            && lex.is_punct(tok + 1, b'!')
            && lex.is_punct(tok + 2, b'[')
        {
            let close = lex.close(tok + 2);
            cur = consume_horiz_and_one_nl(src, lex.tokens[close].end);
            continue;
        }
        return saved;
    }
}

fn consume_horiz_and_one_nl(src: &str, mut cur: usize) -> usize {
    let bytes = src.as_bytes();
    while cur < src.len() && matches!(bytes[cur], b' ' | b'\t') {
        cur += 1;
    }
    if cur < src.len() && bytes[cur] == b'\r' {
        cur += 1;
    }
    if cur < src.len() && bytes[cur] == b'\n' {
        cur += 1;
    }
    cur
}

pub(crate) fn enclosing_inline_mod(lex: &Lex<'_>, offset: usize) -> Option<(usize, usize)> {
    let mut best = None;
    let mut i = 0usize;
    while i + 2 < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "mod") && lex.ident(i + 1).is_some() && lex.is_punct(i + 2, b'{') {
            let open = i + 2;
            let close = lex.close(open);
            if offset > lex.tokens[open].start && offset < lex.tokens[close].end {
                best = Some((open, close));
            }
        }
        i += 1;
    }
    best
}

/// Checks item declarations strictly inside the current module scope (`start..end`), stepping over
/// nested `{ ... }` bodies (`mod inner { ... }`, `fn { ... }`, `impl { ... }`).
///
/// Always checks `enum`, `struct`, `trait`, and `type`; also checks `union` and `fn` when
/// `include_fn_and_union` is `true`.
pub(crate) fn scope_declares_item(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    name: &str,
    include_fn_and_union: bool,
) -> bool {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        let matches_kw = if include_fn_and_union {
            matches!(
                lex.ident(i),
                Some("struct" | "enum" | "union" | "type" | "trait" | "fn")
            )
        } else {
            matches!(lex.ident(i), Some("enum" | "struct" | "trait" | "type"))
        };
        if i + 1 < end && matches_kw && lex.is_ident(i + 1, name) {
            return true;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    false
}

/// Returns `true` if the current module scope (`start..end`) already brings `name` into scope via
/// an unconditional `use` item (handling aliases, nested paths, and prelude globs accurately).
pub(crate) fn scope_already_imports(lex: &Lex<'_>, start: usize, end: usize, name: &str) -> bool {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if is_use_item_at(lex, i, end) {
            let semi = find_semi(lex, i + 1, end);
            if semi < end && !has_preceding_attr(lex, start, i) {
                let (bindings, globs) = parse_use_bindings_and_globs(lex, i + 1, semi);
                if bindings.contains(name) {
                    return true;
                }
                let is_ui = KNOWN_UI_COMPONENTS.binary_search(&name).is_ok();
                let is_prelude = is_ui || matches!(name, "View" | "component");
                if is_prelude
                    && globs.iter().any(|g| {
                        g.ends_with(&["nativeview".to_owned(), "prelude".to_owned()])
                            || (is_ui
                                && (g.ends_with(&["nativeview_ui".to_owned()])
                                    || g.ends_with(&[
                                        "nativeview_ui".to_owned(),
                                        "prelude".to_owned(),
                                    ])))
                    })
                {
                    return true;
                }
            }
            i = semi.min(end) + 1;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    false
}

pub(super) fn imported_prefix_for(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    name: &str,
) -> Option<Vec<String>> {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if is_use_item_at(lex, i, end) {
            let semi = find_semi(lex, i + 1, end);
            if semi < end {
                let mut entries = Vec::new();
                let mut prefix = Vec::new();
                collect_use_entries(lex, i + 1, semi, &mut prefix, &mut entries);
                for (segs, local) in entries {
                    if local == name {
                        return Some(segs);
                    }
                }
            }
            i = semi.min(end) + 1;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    None
}

fn parse_use_bindings_and_globs(
    lex: &Lex<'_>,
    start: usize,
    semi: usize,
) -> (BTreeSet<String>, Vec<Vec<String>>) {
    let mut entries = Vec::new();
    let mut prefix = Vec::new();
    collect_use_entries(lex, start, semi, &mut prefix, &mut entries);
    let mut bindings = BTreeSet::new();
    let mut globs = Vec::new();
    for (segs, local) in entries {
        if local == "*" {
            globs.push(segs);
        } else if local != "_" {
            bindings.insert(local);
        }
    }
    (bindings, globs)
}

fn collect_use_entries(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, String)>,
) {
    let mut cur = start;
    while cur < end {
        let mut item_end = cur;
        while item_end < end && !lex.is_punct(item_end, b',') {
            item_end = lex.step_over(item_end);
        }
        if item_end == cur {
            cur += 1;
            continue;
        }
        let saved = prefix.len();
        let mut k = cur;
        if k + 1 < item_end && lex.is_punct(k, b':') && lex.is_punct(k + 1, b':') {
            k += 2;
        }
        while k < item_end {
            if lex.is_punct(k, b'*') {
                out.push((prefix.clone(), "*".to_owned()));
                break;
            }
            if lex.is_punct(k, b'{') {
                let close = lex.close(k);
                collect_use_entries(lex, k + 1, close.min(item_end), prefix, out);
                break;
            }
            if let Some(id) = lex.ident(k) {
                if k + 2 < item_end && lex.is_punct(k + 1, b':') && lex.is_punct(k + 2, b':') {
                    prefix.push(id.to_owned());
                    k += 3;
                    continue;
                }
                let local = if k + 2 < item_end
                    && lex.is_ident(k + 1, "as")
                    && let Some(alias) = lex.ident(k + 2)
                {
                    alias.to_owned()
                } else if id == "self" {
                    prefix.last().cloned().unwrap_or_default()
                } else {
                    id.to_owned()
                };
                if !local.is_empty() {
                    out.push((prefix.clone(), local));
                }
                break;
            }
            break;
        }
        prefix.truncate(saved);
        cur = if item_end < end { item_end + 1 } else { end };
    }
}

fn extend_existing_use(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    module_prefix: &str,
    names: &[&str],
) -> Option<Change> {
    let prefix_segs: Vec<&str> = module_prefix.split("::").collect();
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if is_mutable_private_use(lex, start, i, end) {
            let semi = find_semi(lex, i + 1, end);
            if semi < end
                && let Some(after) = match_prefix_tokens(lex, i + 1, semi, &prefix_segs)
            {
                let joined = names.join(", ");
                if after < semi && lex.is_punct(after, b'{') {
                    let close = lex.close(after);
                    if close > after + 1 && close + 1 == semi {
                        let last_tok = if lex.is_punct(close - 1, b',') {
                            close - 2
                        } else {
                            close - 1
                        };
                        let pos = lex.tokens[last_tok].end;
                        return Some(Change::new(pos..pos, format!(", {joined}")));
                    }
                } else if after + 1 == semi && lex.ident(after).is_some() {
                    let sp = lex.span(after);
                    let existing = sp.slice(lex.src);
                    return Some(Change::new(
                        sp.start..sp.end,
                        format!("{{{existing}, {joined}}}"),
                    ));
                }
            }
            i = semi.min(end) + 1;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    None
}

fn is_use_item_at(lex: &Lex<'_>, tok: usize, end: usize) -> bool {
    lex.is_ident(tok, "use") && !(tok + 1 < end && lex.is_punct(tok + 1, b'<'))
}

fn is_mutable_private_use(lex: &Lex<'_>, scope_start: usize, tok: usize, end: usize) -> bool {
    is_use_item_at(lex, tok, end)
        && !is_pub_preceding(lex, scope_start, tok)
        && !has_preceding_attr(lex, scope_start, tok)
}

fn is_pub_preceding(lex: &Lex<'_>, scope_start: usize, use_tok: usize) -> bool {
    if use_tok <= scope_start {
        return false;
    }
    if lex.is_ident(use_tok - 1, "pub") {
        return true;
    }
    if lex.is_punct(use_tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = use_tok - 1;
        while cur > scope_start {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 {
                        return cur > scope_start && lex.is_ident(cur - 1, "pub");
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn has_preceding_attr(lex: &Lex<'_>, scope_start: usize, mut tok: usize) -> bool {
    if tok > scope_start && lex.is_ident(tok - 1, "pub") {
        tok -= 1;
    } else if tok > scope_start && lex.is_punct(tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = tok - 1;
        while cur > scope_start {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 && cur > scope_start && lex.is_ident(cur - 1, "pub") {
                        tok = cur - 1;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if tok <= scope_start || !lex.is_punct(tok - 1, b']') {
        return false;
    }
    let mut depth = 1usize;
    let mut cur = tok - 1;
    while cur > scope_start {
        cur -= 1;
        match lex.punct_byte(cur) {
            Some(b']') => depth += 1,
            Some(b'[') => {
                depth -= 1;
                if depth == 0 {
                    return cur > scope_start && lex.is_punct(cur - 1, b'#');
                }
            }
            _ => {}
        }
    }
    false
}

fn find_semi(lex: &Lex<'_>, mut cur: usize, end: usize) -> usize {
    while cur < end && !lex.is_punct(cur, b';') {
        cur = lex.step_over(cur);
    }
    cur
}

fn match_prefix_tokens(lex: &Lex<'_>, mut cur: usize, end: usize, segs: &[&str]) -> Option<usize> {
    if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
        cur += 2;
    }
    for seg in segs {
        if cur + 2 >= end
            || !lex.is_ident(cur, seg)
            || !lex.is_punct(cur + 1, b':')
            || !lex.is_punct(cur + 2, b':')
        {
            return None;
        }
        cur += 3;
    }
    Some(cur)
}

fn last_use_end(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    let mut last = None;
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if is_use_item_at(lex, i, end) {
            let semi = find_semi(lex, i + 1, end);
            if semi < end {
                last = Some(lex.tokens[semi].end);
                i = semi + 1;
                continue;
            }
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    last
}
