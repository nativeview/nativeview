//! Closure detection (safe `move` insertion without breaking borrows) for first-variant
//! derivation.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_view_syntax::Lex;

use super::copy_analysis::{format_string_idents, known_copy_bindings};
use super::{ComponentFn, collect_pat_ident_names};

/// Iterator adaptor method names whose direct closure argument does NOT need `move` inserted.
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
    /// Token index range of the parameter list inside `|...|` (empty for `||`).
    pub(crate) params_toks: (usize, usize),
    /// Token index range of the closure body.
    pub(crate) body_toks: (usize, usize),
    /// Byte offset where the closure body begins.
    pub(crate) body_start: usize,
    /// Byte offset where the closure body ends.
    pub(crate) body_end: usize,
    pub(crate) is_move: bool,
    pub(crate) is_iterator_adaptor: bool,
}

pub(crate) fn find_closures_in_body(lex: &Lex<'_>, start: usize, end: usize) -> Vec<BodyClosure> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if lex.is_punct(i, b'|') && can_start_closure(lex, i, start) {
            let is_move = i > start && lex.is_ident(i - 1, "move");
            let pipe_start = lex.tokens[i].start;
            let is_iterator_adaptor = is_iterator_adaptor_arg(lex, i, start, is_move);
            let (params_toks, after_pipes) = if i + 1 < end
                && lex.is_punct(i + 1, b'|')
                && lex.tokens[i].end == lex.tokens[i + 1].start
            {
                ((i + 1, i + 1), Some(i + 2))
            } else {
                match find_closing_pipe(lex, i + 1, end) {
                    Some(close_pipe) => ((i + 1, close_pipe), Some(close_pipe + 1)),
                    None => ((i + 1, i + 1), None),
                }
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
                    let body_start_tok = body_tok;
                    let (body_end_tok, body_end) = if lex.is_punct(body_tok, b'{') {
                        let c = lex.close(body_tok);
                        (c + 1, lex.tokens[c].end)
                    } else {
                        let end_t = find_closure_expr_end_tok(lex, body_tok, end);
                        let end_b = if end_t > body_tok {
                            lex.tokens[end_t - 1].end
                        } else {
                            lex.tokens[body_tok].end
                        };
                        (end_t, end_b)
                    };
                    out.push(BodyClosure {
                        pipe_start,
                        params_toks,
                        body_toks: (body_start_tok, body_end_tok),
                        body_start: lex.tokens[body_start_tok].start,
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

/// Returns `true` when `closure` references at least one non-`Copy` outer local/parameter binding
/// whose lexical scope encloses `closure` and either:
/// - is also referenced elsewhere in `comp` outside `closure` (including inside `format!("{x}")`),
/// - or was declared outside a loop (`for`/`while`/`loop`) that encloses `closure` (moving it into
///   a closure created inside a loop would cause E0382 on the second iteration).
pub(crate) fn closure_borrows_shared_outer(
    lex: &Lex<'_>,
    comp: &ComponentFn,
    closure: &BodyClosure,
    all_closures: &[BodyClosure],
) -> bool {
    // 1. Collect bindings whose lexical scope encloses `closure` alongside their declaration token
    //    index, plus bindings known to be `Copy` (such as `&'static str`, primitives, `Signal`).
    let copy_bindings = known_copy_bindings(lex, comp);
    let mut enclosing_outer: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(ps) = crate::signature::params(lex.src, comp.name_span.start) {
        for p in ps {
            enclosing_outer.insert(p.name, comp.params_open);
        }
    }
    let mut non_ancestor_ranges: Vec<(usize, usize)> = Vec::new();
    for other in all_closures {
        let is_ancestor = other.pipe_start < closure.pipe_start
            && other.body_start <= closure.pipe_start
            && other.body_end >= closure.body_end;
        let start_tok = lex
            .tokens
            .partition_point(|tok| tok.start < other.pipe_start);
        if is_ancestor {
            let mut ancestor_params = BTreeSet::new();
            collect_closure_param_names(
                lex,
                other.params_toks.0,
                other.params_toks.1,
                &mut ancestor_params,
            );
            for name in ancestor_params {
                enclosing_outer.insert(name, start_tok);
            }
        } else {
            non_ancestor_ranges.push((start_tok, other.body_toks.1));
        }
    }
    visit_local_decl_pats(
        lex,
        comp.body_open + 1,
        comp.body_close,
        &non_ancestor_ranges,
        |pat_start, pat_end| {
            let mut names = BTreeSet::new();
            collect_pat_ident_names(lex, pat_start, pat_end, &mut names);
            for name in names {
                enclosing_outer.entry(name).or_insert(pat_start);
            }
        },
    );

    // 2. Collect all bindings introduced inside `closure` (its own params, nested closure params,
    //    and inner `let`/`for` declarations) so shadowed names are never mistaken for outer captures.
    let mut closure_locals: BTreeSet<String> = BTreeSet::new();
    collect_closure_param_names(
        lex,
        closure.params_toks.0,
        closure.params_toks.1,
        &mut closure_locals,
    );
    visit_local_decl_pats(
        lex,
        closure.body_toks.0,
        closure.body_toks.1,
        &[],
        |s, e| {
            collect_pat_ident_names(lex, s, e, &mut closure_locals);
        },
    );
    for nested in all_closures {
        if nested.pipe_start >= closure.body_start && nested.body_end <= closure.body_end {
            collect_closure_param_names(
                lex,
                nested.params_toks.0,
                nested.params_toks.1,
                &mut closure_locals,
            );
        }
    }

    let mut used_outer: BTreeSet<String> = BTreeSet::new();
    for t in closure.body_toks.0..closure.body_toks.1 {
        if let Some(id) = ident_value_ref(lex, t, closure.body_toks.1)
            && enclosing_outer.contains_key(id)
            && !closure_locals.contains(id)
            && !copy_bindings.contains(id)
        {
            used_outer.insert(id.to_owned());
        } else if let Some(str_ids) = format_string_idents(lex, t) {
            for id in str_ids {
                if enclosing_outer.contains_key(id.as_str())
                    && !closure_locals.contains(id.as_str())
                    && !copy_bindings.contains(id.as_str())
                {
                    used_outer.insert(id);
                }
            }
        }
    }
    if used_outer.is_empty() {
        return false;
    }

    let closure_full_start = lex
        .tokens
        .partition_point(|tok| tok.start < closure.pipe_start);
    let closure_full_end = closure.body_toks.1;

    // 3. If `closure` sits inside a loop (`for`/`while`/`loop`), any non-`Copy` capture declared
    //    outside that loop cannot be moved into the closure without causing E0382 on iteration 2.
    let loop_bodies = collect_loop_body_ranges(lex, comp.body_open + 1, comp.body_close);
    for (loop_start, loop_end) in loop_bodies {
        if closure_full_start >= loop_start && closure_full_end <= loop_end {
            for id in &used_outer {
                if enclosing_outer
                    .get(id)
                    .is_some_and(|&decl| decl < loop_start)
                {
                    return true;
                }
            }
        }
    }

    // 4. Check if any identifier in `used_outer` is referenced anywhere else in `comp` outside
    //    `closure` (skipping `let`/`for` binding declaration tokens themselves).
    let mut decl_toks: BTreeSet<usize> = BTreeSet::new();
    visit_local_decl_pats(lex, comp.body_open + 1, comp.body_close, &[], |s, e| {
        for t in s..e {
            if lex.ident(t).is_some() {
                decl_toks.insert(t);
            }
        }
    });

    for t in comp.body_open + 1..comp.body_close {
        if t >= closure_full_start && t < closure_full_end {
            continue;
        }
        if decl_toks.contains(&t) {
            continue;
        }
        if let Some(id) = ident_value_ref(lex, t, comp.body_close)
            && used_outer.contains(id)
        {
            return true;
        }
        if let Some(str_ids) = format_string_idents(lex, t)
            && str_ids.iter().any(|id| used_outer.contains(id))
        {
            return true;
        }
    }
    false
}

/// Visits the pattern token range `(pat_start, pat_end)` of every `let` and `for` binding
/// declaration in `start..end`, skipping any token falling within `excluded`.
fn visit_local_decl_pats(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    excluded: &[(usize, usize)],
    mut on_pat: impl FnMut(usize, usize),
) {
    let mut i = start;
    while i < end {
        if excluded.iter().any(|&(s, e)| i >= s && i < e) {
            i += 1;
            continue;
        }
        if lex.is_ident(i, "let") {
            let mut pat_end = i + 1;
            while pat_end < end
                && !lex.is_punct(pat_end, b'=')
                && !lex.is_punct(pat_end, b';')
                && !(lex.is_punct(pat_end, b':') && !lex.is_punct(pat_end + 1, b':'))
            {
                pat_end = lex.step_over(pat_end);
            }
            on_pat(i + 1, pat_end);
            i = pat_end;
            continue;
        }
        if lex.is_ident(i, "for") {
            let mut pat_end = i + 1;
            while pat_end < end && !lex.is_ident(pat_end, "in") {
                pat_end = lex.step_over(pat_end);
            }
            on_pat(i + 1, pat_end);
            i = pat_end;
            continue;
        }
        i += 1;
    }
}

/// Collects all identifier bindings introduced by closure parameters in token range `start..end`.
pub(crate) fn collect_closure_param_names(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    out: &mut BTreeSet<String>,
) {
    let mut cur = start;
    while cur < end {
        let param_start = cur;
        let mut colon = None;
        while cur < end && !lex.is_punct(cur, b',') {
            if colon.is_none() && lex.is_punct(cur, b':') && !lex.is_punct(cur + 1, b':') {
                colon = Some(cur);
            }
            cur = lex.step_over(cur);
        }
        let pat_end = colon.unwrap_or(cur);
        collect_pat_ident_names(lex, param_start, pat_end, out);
        if cur < end && lex.is_punct(cur, b',') {
            cur += 1;
        }
    }
}

/// Collects token ranges `(body_open + 1, body_close)` of every `for`/`while`/`loop` body in
/// `start..end`.
fn collect_loop_body_ranges(lex: &Lex<'_>, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = start;
    while i < end {
        if lex.is_ident(i, "loop") && i + 1 < end && lex.is_punct(i + 1, b'{') {
            let open = i + 1;
            ranges.push((open + 1, lex.close(open)));
        } else if lex.is_ident(i, "for") || lex.is_ident(i, "while") {
            let mut cur = i + 1;
            while cur < end && !lex.is_punct(cur, b'{') && !lex.is_punct(cur, b';') {
                cur = lex.step_over(cur);
            }
            if cur < end && lex.is_punct(cur, b'{') {
                ranges.push((cur + 1, lex.close(cur)));
            }
        }
        i += 1;
    }
    ranges
}

/// Returns the identifier at token `t` if it looks like a local variable reference (not a field
/// access `.x`, path tail `::x`, macro `x!`, or named label/prop `x:`).
fn ident_value_ref<'a>(lex: &'a Lex<'a>, t: usize, end: usize) -> Option<&'a str> {
    let id = lex.ident(t)?;
    if t > 0 && lex.is_punct(t - 1, b'.') {
        return None;
    }
    if t >= 2 && lex.is_punct(t - 1, b':') && lex.is_punct(t - 2, b':') {
        return None;
    }
    if t + 1 < end && lex.is_punct(t + 1, b'!') {
        return None;
    }
    if t + 1 < end && lex.is_punct(t + 1, b':') && !(t + 2 < end && lex.is_punct(t + 2, b':')) {
        return None;
    }
    Some(id)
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
        return matches!(
            b,
            b'(' | b'[' | b'{' | b',' | b';' | b'=' | b':' | b'>' | b'&' | b'!'
        );
    }
    matches!(
        lex.ident(prev),
        Some("move" | "async" | "return" | "break" | "yield" | "static")
    )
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

fn find_closure_expr_end_tok(lex: &Lex<'_>, start: usize, end: usize) -> usize {
    let mut i = start;
    while i < end {
        match lex.punct_byte(i) {
            Some(b',' | b';' | b')' | b']' | b'}') => return i,
            Some(b'(' | b'[' | b'{') => i = lex.close(i) + 1,
            _ => i += 1,
        }
    }
    end
}

fn is_iterator_adaptor_arg(lex: &Lex<'_>, pipe: usize, body_start: usize, is_move: bool) -> bool {
    let first = if is_move {
        pipe.saturating_sub(1)
    } else {
        pipe
    };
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
