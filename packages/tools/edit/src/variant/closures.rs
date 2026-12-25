//! Closure detection (for inserting `move` on non-iterator closures) and `recipe` macro import
//! insertion for first-variant derivation.

use nativeview_view_syntax::Lex;

use super::detect_newline;
use crate::change::Change;

/// Iterator adaptor method names whose direct closure argument does NOT need `move` inserted
/// (borrowing `&look` inside synchronous iterator pipelines avoids moving non-`Copy` siblings).
const ITERATOR_ADAPTORS: &[&str] = &[
    "map",
    "filter",
    "filter_map",
    "flat_map",
    "for_each",
    "any",
    "all",
    "find",
    "find_map",
    "fold",
    "try_fold",
    "try_for_each",
    "inspect",
    "take_while",
    "skip_while",
    "partition",
    "position",
    "rposition",
    "reduce",
    "scan",
    "min_by",
    "max_by",
    "min_by_key",
    "max_by_key",
    "sort_by",
    "sort_by_key",
    "retain",
    "retain_mut",
];

/// One closure found inside a component body.
pub(crate) struct BodyClosure {
    /// Byte offset of the opening `|` (where `move ` would be inserted).
    pub(crate) pipe_start: usize,
    /// Byte offset where the closure body begins.
    pub(crate) body_start: usize,
    /// Byte offset where the closure body ends.
    pub(crate) body_end: usize,
    pub(crate) is_move: bool,
    pub(crate) is_iterator_adaptor: bool,
}

/// Ensures `recipe` is imported in `lex`, matching the file's existing `nativeview_style` /
/// `nativeview::prelude` / `nativeview::style` imports. Returns `None` if already in scope.
pub(crate) fn ensure_recipe_import_change(lex: &Lex<'_>) -> Option<Change> {
    let src = lex.src;
    let mut style_group_insert: Option<usize> = None;
    let mut style_single_use: Option<(usize, usize, String)> = None;
    let mut uses_nativeview_crate = false;
    let mut last_use_end: Option<usize> = None;

    let mut i = 0usize;
    while i < lex.len() {
        if lex.is_ident(i, "use") {
            let use_start = i;
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi >= lex.len() {
                break;
            }
            let use_slice = &src[lex.tokens[use_start].start..lex.tokens[semi].end];
            last_use_end = Some(lex.tokens[semi].end);
            if use_slice.contains("nativeview::") {
                uses_nativeview_crate = true;
            }
            if imports_recipe(lex, use_start + 1, semi) {
                return None;
            }
            if style_group_insert.is_none()
                && let Some(pos) = find_style_use_group_insert(lex, use_start + 1, semi)
            {
                style_group_insert = Some(pos);
            } else if style_single_use.is_none()
                && let Some(single) = find_style_single_use(lex, use_start + 1, semi)
            {
                style_single_use = Some(single);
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

    if let Some(pos) = style_group_insert {
        return Some(Change::new(pos..pos, "recipe, "));
    }
    if let Some((item_start, item_end, item_name)) = style_single_use {
        return Some(Change::new(item_start..item_end, format!("{{recipe, {item_name}}}")));
    }

    let nl = detect_newline(src);
    let import_line = if uses_nativeview_crate {
        format!("use nativeview::prelude::recipe;{nl}")
    } else {
        format!("use nativeview_style::recipe;{nl}")
    };
    if let Some(end) = last_use_end {
        let insert_at = src[end..].find('\n').map_or(src.len(), |n| end + n + 1);
        Some(Change::new(insert_at..insert_at, import_line))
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
        Some(Change::new(at..at, format!("{import_line}{nl}")))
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
    if lex.is_ident(cur, "nativeview_style") && lex.is_punct(cur + 1, b':') && lex.is_punct(cur + 2, b':') {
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

fn find_style_use_group_insert(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    let after = is_style_import_prefix(lex, start)?;
    if after < end && lex.is_punct(after, b'{') && after + 1 < lex.close(after) {
        return Some(lex.tokens[after + 1].start);
    }
    None
}

fn find_style_single_use(lex: &Lex<'_>, start: usize, end: usize) -> Option<(usize, usize, String)> {
    let after = is_style_import_prefix(lex, start)?;
    if after + 1 == end
        && let Some(id) = lex.ident(after)
    {
        return Some((lex.tokens[after].start, lex.tokens[after].end, id.to_owned()));
    }
    None
}

pub(crate) fn find_closures_in_body(lex: &Lex<'_>, start: usize, end: usize) -> Vec<BodyClosure> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if lex.is_punct(i, b'|') && can_start_closure(lex, i, start) {
            let is_move = i > start && lex.is_ident(i - 1, "move");
            let pipe_start = lex.tokens[i].start;
            let is_iterator_adaptor = is_iterator_adaptor_arg(lex, i, start, is_move);
            let after_pipes = if i + 1 < end
                && lex.is_punct(i + 1, b'|')
                && lex.tokens[i].end == lex.tokens[i + 1].start
            {
                Some(i + 2)
            } else {
                find_closing_pipe(lex, i + 1, end).map(|close_pipe| close_pipe + 1)
            };
            if let Some(mut body_tok) = after_pipes
                && body_tok < end
            {
                if body_tok + 1 < end
                    && lex.is_punct(body_tok, b'-')
                    && lex.is_punct(body_tok + 1, b'>')
                {
                    body_tok += 2;
                    while body_tok < end && !lex.is_punct(body_tok, b'{') {
                        body_tok = lex.step_over(body_tok);
                    }
                }
                if body_tok < end {
                    let body_start = lex.tokens[body_tok].start;
                    let body_end = if lex.is_punct(body_tok, b'{') {
                        lex.tokens[lex.close(body_tok)].end
                    } else {
                        find_closure_expr_end(lex, body_tok, end)
                    };
                    out.push(BodyClosure {
                        pipe_start,
                        body_start,
                        body_end,
                        is_move,
                        is_iterator_adaptor,
                    });
                }
            }
        }
        i += 1;
    }
    out
}

fn can_start_closure(lex: &Lex<'_>, pipe: usize, body_start: usize) -> bool {
    if pipe == body_start {
        return true;
    }
    let prev = pipe - 1;
    if lex.is_punct(prev, b'|') {
        return false;
    }
    if let Some(b) = lex.punct_byte(prev) {
        return matches!(b, b'(' | b'[' | b'{' | b',' | b';' | b'=' | b':' | b'>' | b'&' | b'!');
    }
    matches!(lex.ident(prev), Some("move" | "async" | "return" | "break" | "yield" | "static"))
}

fn find_closing_pipe(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    let mut angles = 0usize;
    while i < end {
        match lex.punct_byte(i) {
            Some(b'|') if angles == 0 => return Some(i),
            Some(b'<') => angles += 1,
            Some(b'>') if i > 0 && !lex.is_punct(i - 1, b'-') => angles = angles.saturating_sub(1),
            Some(b';') if angles == 0 => return None,
            Some(b'(' | b'[' | b'{') => {
                i = lex.close(i) + 1;
                continue;
            }
            Some(b')' | b']' | b'}') => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_closure_expr_end(lex: &Lex<'_>, start: usize, end: usize) -> usize {
    let mut i = start;
    while i < end {
        match lex.punct_byte(i) {
            Some(b',' | b';' | b')' | b']' | b'}') => return lex.tokens[i].start,
            Some(b'(' | b'[' | b'{') => i = lex.close(i) + 1,
            _ => i += 1,
        }
    }
    lex.tokens[end.saturating_sub(1)].end
}

fn is_iterator_adaptor_arg(lex: &Lex<'_>, pipe: usize, body_start: usize, is_move: bool) -> bool {
    let first = if is_move { pipe.saturating_sub(1) } else { pipe };
    if first <= body_start + 2 {
        return false;
    }
    let mut i = first;
    let mut depth = 0usize;
    while i > body_start {
        i -= 1;
        match lex.punct_byte(i) {
            Some(b')' | b']' | b'}') => depth += 1,
            Some(b'(') if depth == 0 => {
                if i >= 2
                    && lex.is_punct(i - 2, b'.')
                    && let Some(method) = lex.ident(i - 1)
                {
                    return ITERATOR_ADAPTORS.contains(&method);
                }
                return false;
            }
            Some(b'(' | b'[' | b'{') => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    false
}
