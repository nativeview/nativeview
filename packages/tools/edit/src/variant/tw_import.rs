//! Coordinated `recipe` import insertion and unused-`tw` import cleanup.

use nativeview_view_syntax::{ByteSpan, Lex};

use super::detect_newline;
use crate::change::Change;

/// Coordinates ensuring `recipe` is in scope AND removing a now-unused `tw` import (when
/// `remove_tw` is true) without ever producing overlapping [`Change`]s.
pub(crate) fn plan_recipe_and_tw_imports(lex: &Lex<'_>, remove_tw: bool) -> Vec<Change> {
    let src = lex.src;
    let mut has_recipe = false;
    let mut uses_nativeview_crate = false;
    let mut last_use_end: Option<usize> = None;

    struct UseStmt {
        start_tok: usize,
        semi_tok: usize,
        after_style_prefix: Option<usize>,
    }
    let mut use_stmts: Vec<UseStmt> = Vec::new();

    let mut i = 0usize;
    while i < lex.len() {
        let mut item_start = i;
        if lex.is_ident(i, "pub") {
            let mut k = i + 1;
            if k < lex.len() && lex.is_punct(k, b'(') {
                k = lex.close(k) + 1;
            }
            if k < lex.len() && lex.is_ident(k, "use") {
                i = k;
            } else {
                item_start = i;
            }
        }
        if lex.is_ident(i, "use") {
            let use_kw = i;
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi >= lex.len() {
                break;
            }
            let use_slice = &src[lex.tokens[use_kw].start..lex.tokens[semi].end];
            last_use_end = Some(lex.tokens[semi].end);
            if use_slice.contains("nativeview::") {
                uses_nativeview_crate = true;
            }
            if imports_recipe(lex, use_kw + 1, semi) {
                has_recipe = true;
            }
            use_stmts.push(UseStmt {
                start_tok: item_start,
                semi_tok: semi,
                after_style_prefix: is_style_import_prefix(lex, use_kw + 1),
            });
            i = semi + 1;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }

    let mut changes = Vec::new();
    let mut recipe_added = has_recipe;

    if remove_tw {
        for u in &use_stmts {
            let Some(after) = u.after_style_prefix else { continue };
            if lex.is_ident(u.start_tok, "use")
                && after + 1 == u.semi_tok
                && lex.is_ident(after, "tw")
            {
                if !recipe_added {
                    changes.push(Change::new(
                        lex.tokens[after].start..lex.tokens[after].end,
                        "recipe",
                    ));
                    recipe_added = true;
                } else {
                    changes.push(delete_whole_use_line(lex, u.start_tok, u.semi_tok));
                }
                break;
            }
            if lex.is_ident(u.start_tok, "use") && after < u.semi_tok && lex.is_punct(after, b'{') {
                let close = lex.close(after);
                if let Some(tw_tok) = find_direct_ident_in_group(lex, after + 1, close, "tw") {
                    if !recipe_added {
                        changes.push(Change::new(
                            lex.tokens[tw_tok].start..lex.tokens[tw_tok].end,
                            "recipe",
                        ));
                        recipe_added = true;
                    } else if let Some(rem) =
                        remove_item_from_use_group(lex, u.start_tok, u.semi_tok, after, close, tw_tok)
                    {
                        changes.push(rem);
                    }
                    break;
                }
            }
        }
    }

    if !recipe_added {
        let mut inserted = false;
        for u in &use_stmts {
            let Some(after) = u.after_style_prefix else { continue };
            if after < u.semi_tok && lex.is_punct(after, b'{') && after + 1 < lex.close(after) {
                let pos = lex.tokens[after + 1].start;
                if !changes.iter().any(|c| c.range.start <= pos && pos <= c.range.end) {
                    changes.push(Change::new(pos..pos, "recipe, "));
                    inserted = true;
                    break;
                }
            }
        }
        if !inserted {
            for u in &use_stmts {
                let Some(after) = u.after_style_prefix else { continue };
                if after + 1 == u.semi_tok
                    && let Some(id) = lex.ident(after)
                {
                    let s = lex.tokens[after].start;
                    let e = lex.tokens[after].end;
                    if !changes.iter().any(|c| !(c.range.end < s || e < c.range.start)) {
                        changes.push(Change::new(s..e, format!("{{recipe, {id}}}")));
                        inserted = true;
                        break;
                    }
                }
            }
        }
        if !inserted {
            let nl = detect_newline(src);
            let import_line = if uses_nativeview_crate {
                format!("use nativeview::prelude::recipe;{nl}")
            } else {
                format!("use nativeview_style::recipe;{nl}")
            };
            if let Some(end) = last_use_end {
                let insert_at = src[end..].find('\n').map_or(src.len(), |n| end + n + 1);
                changes.push(Change::new(insert_at..insert_at, import_line));
            } else {
                let mut at = 0usize;
                for line in src.split_inclusive('\n') {
                    let trimmed = line.trim_start();
                    if trimmed.starts_with("//!") || trimmed.starts_with("#![") || trimmed.is_empty() {
                        at += line.len();
                    } else {
                        break;
                    }
                }
                changes.push(Change::new(at..at, format!("{import_line}{nl}")));
            }
        }
    }

    changes
}

/// Returns `true` if `lex` contains any `tw!` macro invocation outside `replaced_spans`.
pub(crate) fn file_has_remaining_tw_macro(lex: &Lex<'_>, replaced_spans: &[ByteSpan]) -> bool {
    let mut i = 0usize;
    while i + 1 < lex.len() {
        if lex.is_ident(i, "tw") && lex.is_punct(i + 1, b'!') {
            let off = lex.tokens[i].start;
            let inside_replaced = replaced_spans.iter().any(|sp| off >= sp.start && off < sp.end);
            if !inside_replaced {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn find_direct_ident_in_group(lex: &Lex<'_>, start: usize, end: usize, name: &str) -> Option<usize> {
    let mut i = start;
    while i < end {
        if matches!(lex.punct_byte(i), Some(b'{' | b'(' | b'[')) {
            i = lex.close(i) + 1;
            continue;
        }
        if lex.is_ident(i, name) {
            let prev_colon = i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
            let next_colon = i + 2 < end && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b':');
            let next_as = i + 1 < end && lex.is_ident(i + 1, "as");
            if !prev_colon && !next_colon && !next_as {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn remove_item_from_use_group(
    lex: &Lex<'_>,
    use_start: usize,
    semi_tok: usize,
    open_brace: usize,
    close_brace: usize,
    item_tok: usize,
) -> Option<Change> {
    let mut items = 0usize;
    let mut k = open_brace + 1;
    while k < close_brace {
        if !lex.is_punct(k, b',') {
            items += 1;
            while k < close_brace && !lex.is_punct(k, b',') {
                k = lex.step_over(k);
            }
        } else {
            k += 1;
        }
    }
    if items <= 1 {
        return Some(delete_whole_use_line(lex, use_start, semi_tok));
    }
    let src = lex.src;
    if item_tok + 1 < close_brace && lex.is_punct(item_tok + 1, b',') {
        let mut end_off = lex.tokens[item_tok + 1].end;
        while end_off < lex.tokens[close_brace].start
            && matches!(src.as_bytes()[end_off], b' ' | b'\t')
        {
            end_off += 1;
        }
        Some(Change::new(lex.tokens[item_tok].start..end_off, ""))
    } else if item_tok > open_brace + 1 && lex.is_punct(item_tok - 1, b',') {
        Some(Change::new(lex.tokens[item_tok - 1].start..lex.tokens[item_tok].end, ""))
    } else {
        None
    }
}

fn delete_whole_use_line(lex: &Lex<'_>, start_tok: usize, semi_tok: usize) -> Change {
    let src = lex.src;
    let s = lex.tokens[start_tok].start;
    let e = lex.tokens[semi_tok].end;
    let line_s = src[..s].rfind('\n').map_or(0, |n| n + 1);
    let line_e = src[e..].find('\n').map_or(src.len(), |n| e + n + 1);
    let only_ws_before = src[line_s..s].bytes().all(|b| b == b' ' || b == b'\t');
    let only_ws_after = src[e..line_e]
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
    if only_ws_before && only_ws_after {
        Change::new(line_s..line_e, "")
    } else {
        Change::new(s..e, "")
    }
}

fn imports_recipe(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    let mut i = start;
    while i < end {
        if lex.is_ident(i, "recipe") {
            return true;
        }
        if lex.is_punct(i, b'*') {
            let prefix = &lex.src[lex.tokens[start].start..lex.tokens[i].start];
            if prefix.contains("nativeview_style")
                || prefix.contains("nativeview::prelude")
                || prefix.contains("nativeview::style")
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn is_style_import_prefix(lex: &Lex<'_>, start: usize) -> Option<usize> {
    let mut cur = start;
    if lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
        cur += 2;
    }
    if lex.is_ident(cur, "nativeview_style")
        && lex.is_punct(cur + 1, b':')
        && lex.is_punct(cur + 2, b':')
    {
        return Some(cur + 3);
    }
    if lex.is_ident(cur, "nativeview")
        && lex.is_punct(cur + 1, b':')
        && lex.is_punct(cur + 2, b':')
        && matches!(lex.ident(cur + 3), Some("prelude" | "style"))
        && lex.is_punct(cur + 4, b':')
        && lex.is_punct(cur + 5, b':')
    {
        return Some(cur + 6);
    }
    None
}
