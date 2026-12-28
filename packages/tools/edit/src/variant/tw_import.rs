//! Coordinated `recipe` import insertion and unused-`tw` import cleanup, respecting inline
//! `mod foo { ... }` scopes and child modules that inherit `tw` via `use super::*` / `super::tw`.

use std::path::Path;

use nativeview_view_syntax::{ByteSpan, Lex, LexTables};

use super::{detect_newline, line_indent};
use crate::change::Change;
use crate::project::Project;

/// Coordinates ensuring `recipe` is in scope for the component at `comp_item_start` AND removing
/// a now-unused `tw` import (when `remove_tw` is true and no child module inherits it) without
/// ever producing overlapping [`Change`]s.
pub(crate) fn plan_recipe_and_tw_imports(
    project: &Project,
    def_path: &Path,
    lex: &Lex<'_>,
    comp_item_start: usize,
    remove_tw: bool,
) -> Vec<Change> {
    let src = lex.src;
    let uses_nativeview_crate = src.contains("nativeview::");
    let inline_mod = enclosing_inline_mod(lex, comp_item_start);
    let (scope_start, scope_end) =
        inline_mod.map_or((0, lex.len()), |(open, close)| (open + 1, close));
    let scope_indent = if let Some((open, _)) = inline_mod {
        format!("{}    ", line_indent(src, lex.tokens[open].start))
    } else {
        String::new()
    };

    let keep_tw_for_children = remove_tw
        && child_mod_uses_super_tw(
            project,
            def_path,
            lex,
            scope_start,
            scope_end,
            inline_mod.is_none(),
        );
    let remove_tw = remove_tw && !keep_tw_for_children;

    let mut has_recipe = false;
    let mut last_use_end: Option<usize> = None;

    struct UseStmt {
        start_tok: usize,
        semi_tok: usize,
        after_style_prefix: Option<usize>,
    }
    let mut use_stmts: Vec<UseStmt> = Vec::new();

    let mut i = scope_start;
    while i < scope_end {
        let mut item_start = i;
        if lex.is_ident(i, "pub") {
            let mut k = i + 1;
            if k < scope_end && lex.is_punct(k, b'(') {
                k = lex.close(k) + 1;
            }
            if k < scope_end && lex.is_ident(k, "use") {
                i = k;
            } else {
                item_start = i;
            }
        }
        if lex.is_ident(i, "use") {
            let use_kw = i;
            let mut semi = i + 1;
            while semi < scope_end && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi >= scope_end {
                break;
            }
            last_use_end = Some(lex.tokens[semi].end);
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
            let Some(after) = u.after_style_prefix else {
                continue;
            };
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
                    } else if let Some(rem) = remove_item_from_use_group(
                        lex,
                        u.start_tok,
                        u.semi_tok,
                        after,
                        close,
                        tw_tok,
                    ) {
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
            let Some(after) = u.after_style_prefix else {
                continue;
            };
            if after < u.semi_tok && lex.is_punct(after, b'{') && after + 1 < lex.close(after) {
                let pos = lex.tokens[after + 1].start;
                if !changes
                    .iter()
                    .any(|c| c.range.start <= pos && pos <= c.range.end)
                {
                    changes.push(Change::new(pos..pos, "recipe, "));
                    inserted = true;
                    break;
                }
            }
        }
        if !inserted {
            for u in &use_stmts {
                let Some(after) = u.after_style_prefix else {
                    continue;
                };
                if after + 1 == u.semi_tok
                    && let Some(id) = lex.ident(after)
                {
                    let s = lex.tokens[after].start;
                    let e = lex.tokens[after].end;
                    if !changes
                        .iter()
                        .any(|c| !(c.range.end < s || e < c.range.start))
                    {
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
                format!("{scope_indent}use nativeview::prelude::recipe;{nl}")
            } else {
                format!("{scope_indent}use nativeview_style::recipe;{nl}")
            };
            if let Some(end) = last_use_end {
                let insert_at = src[end..].find('\n').map_or(src.len(), |n| end + n + 1);
                changes.push(Change::new(insert_at..insert_at, import_line));
            } else if let Some((mod_open, _)) = inline_mod {
                let after_brace = lex.tokens[mod_open].end;
                if src[after_brace..].starts_with('\n') || src[after_brace..].starts_with("\r\n") {
                    let insert_at = after_brace + nl.len();
                    changes.push(Change::new(insert_at..insert_at, import_line));
                } else {
                    changes.push(Change::new(
                        after_brace..after_brace,
                        format!("{nl}{import_line}"),
                    ));
                }
            } else {
                let mut at = 0usize;
                for line in src.split_inclusive('\n') {
                    let trimmed = line.trim_start();
                    if trimmed.starts_with("//!")
                        || trimmed.starts_with("#![")
                        || trimmed.is_empty()
                    {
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

/// Finds the innermost inline `mod <name> { ... }` block strictly containing byte `offset`.
fn enclosing_inline_mod(lex: &Lex<'_>, offset: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0usize;
    while i + 2 < lex.len() {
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

/// Returns `true` if any direct child module (inline `mod foo { ... }` or out-of-line `mod foo;`
/// tracked in `project`) imports `super::*` or `super::tw` (so removing `tw` from the parent scope
/// would break the child module).
fn child_mod_uses_super_tw(
    project: &Project,
    def_path: &Path,
    lex: &Lex<'_>,
    scope_start: usize,
    scope_end: usize,
    is_file_root: bool,
) -> bool {
    let mut i = scope_start;
    while i < scope_end {
        if lex.is_ident(i, "mod") && i + 2 < scope_end {
            if let Some(mod_name) = lex.ident(i + 1) {
                if lex.is_punct(i + 2, b'{') {
                    let open = i + 2;
                    let close = lex.close(open);
                    if scope_imports_super_tw(lex, open + 1, close) {
                        return true;
                    }
                    i = close + 1;
                    continue;
                }
                if is_file_root && lex.is_punct(i + 2, b';') {
                    if external_child_mod_uses_super_tw(project, def_path, mod_name) {
                        return true;
                    }
                    i += 3;
                    continue;
                }
            }
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    false
}

fn scope_imports_super_tw(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    let mut i = start;
    while i < end {
        if lex.is_ident(i, "use") {
            let mut semi = i + 1;
            while semi < end && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            let slice = &lex.src[lex.tokens[i].start..lex.tokens[semi.min(end - 1)].end];
            if slice.contains("super::")
                && (slice.contains('*') || slice_mentions_ident(lex, i + 1, semi, "tw"))
            {
                return true;
            }
            i = semi + 1;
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

fn slice_mentions_ident(lex: &Lex<'_>, start: usize, end: usize, name: &str) -> bool {
    (start..end).any(|t| lex.is_ident(t, name))
}

fn external_child_mod_uses_super_tw(project: &Project, def_path: &Path, mod_name: &str) -> bool {
    let Some(parent_dir) = def_path.parent() else {
        return false;
    };
    let stem = def_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let is_mod_root = matches!(stem, "lib" | "main" | "mod");
    let mut candidates = Vec::new();
    if is_mod_root {
        candidates.push(parent_dir.join(format!("{mod_name}.rs")));
        candidates.push(parent_dir.join(mod_name).join("mod.rs"));
    } else {
        candidates.push(parent_dir.join(stem).join(format!("{mod_name}.rs")));
        candidates.push(parent_dir.join(stem).join(mod_name).join("mod.rs"));
    }
    for cand in candidates {
        if let Some(doc) = project.document(&cand)
            && let Ok(tables) = LexTables::tokenize(doc.text())
        {
            let child_lex = tables.lex(doc.text());
            if scope_imports_super_tw(&child_lex, 0, child_lex.len()) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if `lex` contains any `tw!` macro invocation outside `replaced_spans`.
pub(crate) fn file_has_remaining_tw_macro(lex: &Lex<'_>, replaced_spans: &[ByteSpan]) -> bool {
    let mut i = 0usize;
    while i + 1 < lex.len() {
        if lex.is_ident(i, "tw") && lex.is_punct(i + 1, b'!') {
            let off = lex.tokens[i].start;
            let inside_replaced = replaced_spans
                .iter()
                .any(|sp| off >= sp.start && off < sp.end);
            if !inside_replaced {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn find_direct_ident_in_group(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    name: &str,
) -> Option<usize> {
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
        Some(Change::new(
            lex.tokens[item_tok - 1].start..lex.tokens[item_tok].end,
            "",
        ))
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
