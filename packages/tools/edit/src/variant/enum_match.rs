//! App-defined enum lookup, variant insertion, and project-wide exhaustive `match` detection.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables};
use syn::Pat;

use super::{detect_newline, line_indent};
use crate::change::{display_position, Change};
use crate::project::Project;

pub(crate) struct EnumLocation {
    pub(crate) path: PathBuf,
    pub(crate) variants: Vec<String>,
    insert_offset: usize,
    needs_comma: bool,
    indent: String,
    nl: &'static str,
}

pub(crate) fn find_project_enum(project: &Project, enum_name: &str) -> Option<EnumLocation> {
    for (path, doc) in project.documents() {
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        if let Some(loc) = find_enum_in_lex(path, &lex, enum_name) {
            return Some(loc);
        }
    }
    None
}

fn find_enum_in_lex(path: &Path, lex: &Lex<'_>, enum_name: &str) -> Option<EnumLocation> {
    let mut i = 0usize;
    while i + 2 < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "enum") && lex.is_ident(i + 1, enum_name) {
            let mut cur = i + 2;
            while cur < lex.len() && !lex.is_punct(cur, b'{') {
                if lex.is_punct(cur, b';') {
                    break;
                }
                cur = lex.step_over(cur);
            }
            if cur < lex.len() && lex.is_punct(cur, b'{') {
                let open = cur;
                let close = lex.close(open);
                let mut variants = Vec::new();
                let mut last_variant_start_tok = None;
                let mut last_variant_end_tok = None;
                let mut k = open + 1;
                while k < close {
                    if lex.is_punct(k, b'#') && lex.is_punct(k + 1, b'[') {
                        k = lex.close(k + 1) + 1;
                        continue;
                    }
                    if let Some(v) = lex.ident(k) {
                        variants.push(v.to_owned());
                        last_variant_start_tok = Some(k);
                        k += 1;
                        while k < close && !lex.is_punct(k, b',') {
                            k = lex.step_over(k);
                        }
                        last_variant_end_tok = Some(k - 1);
                        if k < close && lex.is_punct(k, b',') {
                            k += 1;
                        }
                    } else {
                        k += 1;
                    }
                }
                let src = lex.src;
                let nl = detect_newline(src);
                let prev_tok = close - 1;
                let has_trailing_comma = prev_tok > open && lex.is_punct(prev_tok, b',');
                let insert_offset = if has_trailing_comma {
                    lex.tokens[prev_tok].end
                } else if let Some(last_end) = last_variant_end_tok {
                    lex.tokens[last_end].end
                } else {
                    lex.tokens[open].end
                };
                let indent = last_variant_start_tok
                    .map(|t| line_indent(src, lex.tokens[t].start).to_owned())
                    .unwrap_or_else(|| format!("{}    ", line_indent(src, lex.tokens[i].start)));
                return Some(EnumLocation {
                    path: path.to_path_buf(),
                    variants,
                    insert_offset,
                    needs_comma: !has_trailing_comma && last_variant_end_tok.is_some(),
                    indent,
                    nl,
                });
            }
        }
        i += 1;
    }
    None
}

pub(crate) fn insert_enum_variant_change(loc: &EnumLocation, variant_name: &str) -> Change {
    let comma = if loc.needs_comma { "," } else { "" };
    Change::new(
        loc.insert_offset..loc.insert_offset,
        format!("{comma}{}{}{variant_name},", loc.nl, loc.indent),
    )
}

/// Scans every tracked file in `project` for an exhaustive `match` expression on `enum_name`
/// (covering direct references, `use ...::Enum as Alias`, `impl Enum { match self { Self::... } }`,
/// glob/variant imports, and wildcard-covered wrapper patterns such as `Some(_)`).
/// Returns `Some((path, 1-based line))` for the first exhaustive `match` found.
pub(crate) fn find_exhaustive_match(
    project: &Project,
    enum_name: &str,
    variants: &[String],
) -> Option<(PathBuf, u32)> {
    let variant_set: BTreeSet<&str> = variants.iter().map(String::as_str).collect();
    for (path, doc) in project.documents() {
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        let enum_names = collect_enum_names(&lex, enum_name);
        let impl_ranges = collect_enum_impl_ranges(&lex, &enum_names);
        let has_unqualified = has_unqualified_variant_import(doc.text(), &enum_names);
        if let Some(line) = find_exhaustive_match_in_lex(
            &lex,
            &enum_names,
            &impl_ranges,
            &variant_set,
            has_unqualified,
        ) {
            return Some((path.clone(), line));
        }
    }
    None
}

/// Collects `enum_name` plus any local `use ...::Enum as Alias;` aliases in `lex`.
fn collect_enum_names(lex: &Lex<'_>, enum_name: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    names.insert(enum_name.to_owned());
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "use") {
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            let mut k = i + 1;
            while k + 2 < semi {
                if lex.is_ident(k, enum_name)
                    && lex.is_ident(k + 1, "as")
                    && let Some(alias) = lex.ident(k + 2)
                    && alias != "_"
                {
                    names.insert(alias.to_owned());
                    k += 3;
                    continue;
                }
                k += 1;
            }
            i = semi + 1;
            continue;
        }
        i += 1;
    }
    names
}

fn has_unqualified_variant_import(text: &str, enum_names: &BTreeSet<String>) -> bool {
    enum_names
        .iter()
        .any(|n| text.contains(&format!("{n}::*")) || text.contains(&format!("{n}::{{")))
}

/// Finds token-index ranges `(open + 1)..close` of every `impl ... <Enum>` block in `lex`.
fn collect_enum_impl_ranges(lex: &Lex<'_>, enum_names: &BTreeSet<String>) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "impl") {
            let header_start = i + 1;
            let mut cur = header_start;
            while cur < lex.len() && !lex.is_punct(cur, b'{') && !lex.is_punct(cur, b';') {
                cur = lex.step_over(cur);
            }
            if cur < lex.len() && lex.is_punct(cur, b'{') {
                let open = cur;
                let close = lex.close(open);
                if impl_header_targets_enum(lex, header_start, open, enum_names) {
                    ranges.push(open + 1..close);
                }
            }
        }
        i += 1;
    }
    ranges
}

fn impl_header_targets_enum(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    enum_names: &BTreeSet<String>,
) -> bool {
    // Stop at `where` if present; if `for` appears at top level, inspect the target type after `for`.
    let mut type_start = start;
    let mut type_end = end;
    let mut cur = start;
    while cur < end {
        if lex.is_ident(cur, "where") {
            type_end = cur;
            break;
        }
        if lex.is_ident(cur, "for") {
            type_start = cur + 1;
        }
        cur = lex.step_over(cur);
    }
    // Skip leading generic `<...>` on `impl<T> Type`.
    let mut t = type_start;
    if t < type_end && lex.is_punct(t, b'<') {
        let mut depth = 0usize;
        while t < type_end {
            match lex.punct_byte(t) {
                Some(b'<') => depth += 1,
                Some(b'>') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        t += 1;
                        break;
                    }
                }
                _ => {}
            }
            t += 1;
        }
    }
    // The final path identifier before `<...>` / end is the implemented type name.
    let mut last_ident = None;
    while t < type_end {
        if lex.is_punct(t, b'<') {
            break;
        }
        if let Some(id) = lex.ident(t) {
            last_ident = Some(id);
        }
        t = lex.step_over(t);
    }
    last_ident.is_some_and(|id| enum_names.contains(id))
}

fn find_exhaustive_match_in_lex(
    lex: &Lex<'_>,
    enum_names: &BTreeSet<String>,
    impl_ranges: &[Range<usize>],
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> Option<u32> {
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "recipe")
            && i + 2 < lex.len()
            && lex.is_punct(i + 1, b'!')
            && lex.is_punct(i + 2, b'{')
        {
            i = lex.close(i + 2) + 1;
            continue;
        }
        if lex.is_ident(i, "match") {
            let match_tok = i;
            let mut cur = i + 1;
            while cur < lex.len() && !lex.is_punct(cur, b'{') {
                cur = lex.step_over(cur);
            }
            if cur < lex.len() && lex.is_punct(cur, b'{') {
                let open = cur;
                let close = lex.close(open);
                let in_self_impl = impl_ranges.iter().any(|r| r.contains(&match_tok));
                let mut active_names = enum_names.clone();
                if in_self_impl {
                    active_names.insert("Self".to_owned());
                }
                if is_exhaustive_match_block(
                    lex,
                    open + 1,
                    close,
                    &active_names,
                    variants,
                    has_unqualified,
                ) {
                    let (line, _) = display_position(lex.src, lex.tokens[match_tok].start);
                    return Some(line);
                }
            }
        }
        i += 1;
    }
    None
}

fn is_exhaustive_match_block(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    let mut enum_mentioning: Vec<Pat> = Vec::new();
    let mut unguarded_pats: Vec<Pat> = Vec::new();

    let mut cur = start;
    while cur < end {
        while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
            cur = lex.close(cur + 1) + 1;
        }
        if cur >= end {
            break;
        }
        let pat_start = cur;
        let mut guard_start = None;
        let mut arrow = None;
        while cur < end {
            if cur + 1 < end && lex.is_punct(cur, b'=') && lex.is_punct(cur + 1, b'>') {
                arrow = Some(cur);
                break;
            }
            if guard_start.is_none() && lex.is_ident(cur, "if") {
                guard_start = Some(cur);
            }
            cur = lex.step_over(cur);
        }
        let Some(arrow_tok) = arrow else { break };
        let pat_end = guard_start.unwrap_or(arrow_tok);
        let has_guard = guard_start.is_some();

        if pat_start < pat_end {
            let pat_src = &lex.src[lex.tokens[pat_start].start..lex.tokens[pat_end - 1].end];
            if let Ok(parsed) = syn::parse::Parser::parse_str(Pat::parse_multi_with_leading_vert, pat_src) {
                let mut flat = Vec::new();
                flatten_or_pat(parsed, &mut flat);
                for pat in flat {
                    if pat_mentions_enum(&pat, enum_names, variants, has_unqualified) {
                        enum_mentioning.push(pat.clone());
                    }
                    if !has_guard {
                        unguarded_pats.push(pat);
                    }
                }
            }
        }

        cur = arrow_tok + 2;
        if cur < end && lex.is_punct(cur, b'{') {
            cur = lex.close(cur) + 1;
            if cur < end && lex.is_punct(cur, b',') {
                cur += 1;
            }
        } else {
            while cur < end && !lex.is_punct(cur, b',') {
                cur = lex.step_over(cur);
            }
            if cur < end && lex.is_punct(cur, b',') {
                cur += 1;
            }
        }
    }

    if enum_mentioning.is_empty() {
        return false;
    }
    // Exhaustive if ANY enum-mentioning pattern is not covered by an unguarded catch-all arm
    // in the same wrapper context.
    enum_mentioning.iter().any(|target| {
        !unguarded_pats
            .iter()
            .any(|cover| pat_covers_new_variant(cover, target, enum_names, variants, has_unqualified))
    })
}

fn flatten_or_pat(pat: Pat, out: &mut Vec<Pat>) {
    match pat {
        Pat::Or(or) => {
            for case in or.cases {
                flatten_or_pat(case, out);
            }
        }
        Pat::Paren(p) => flatten_or_pat(*p.pat, out),
        other => out.push(other),
    }
}

fn is_catch_all_pat(pat: &Pat, variants: &BTreeSet<&str>, has_unqualified: bool) -> bool {
    match pat {
        Pat::Wild(_) => true,
        Pat::Paren(p) => is_catch_all_pat(&p.pat, variants, has_unqualified),
        Pat::Reference(r) => is_catch_all_pat(&r.pat, variants, has_unqualified),
        Pat::Ident(pi) => {
            if let Some((_, sub)) = &pi.subpat {
                return is_catch_all_pat(sub, variants, has_unqualified);
            }
            let name = pi.ident.to_string();
            if name == "_" {
                return true;
            }
            if has_unqualified && variants.contains(name.as_str()) {
                return false;
            }
            name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        }
        _ => false,
    }
}

fn path_is_enum_variant(
    path: &syn::Path,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    match segs.as_slice() {
        [single] => has_unqualified && variants.contains(single.as_str()),
        [.., parent, leaf] => enum_names.contains(parent) && variants.contains(leaf.as_str()),
        _ => false,
    }
}

fn is_direct_enum_pat(
    pat: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    match pat {
        Pat::Path(p) => path_is_enum_variant(&p.path, enum_names, variants, has_unqualified),
        Pat::TupleStruct(ts) => path_is_enum_variant(&ts.path, enum_names, variants, has_unqualified),
        Pat::Struct(st) => path_is_enum_variant(&st.path, enum_names, variants, has_unqualified),
        Pat::Ident(pi) if pi.subpat.is_none() => {
            has_unqualified && variants.contains(pi.ident.to_string().as_str())
        }
        Pat::Reference(r) => is_direct_enum_pat(&r.pat, enum_names, variants, has_unqualified),
        Pat::Paren(p) => is_direct_enum_pat(&p.pat, enum_names, variants, has_unqualified),
        _ => false,
    }
}

fn pat_mentions_enum(
    pat: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    if is_direct_enum_pat(pat, enum_names, variants, has_unqualified) {
        return true;
    }
    match pat {
        Pat::Ident(pi) => pi
            .subpat
            .as_ref()
            .is_some_and(|(_, sub)| pat_mentions_enum(sub, enum_names, variants, has_unqualified)),
        Pat::Tuple(t) => t
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, has_unqualified)),
        Pat::TupleStruct(ts) => ts
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, has_unqualified)),
        Pat::Struct(st) => st
            .fields
            .iter()
            .any(|f| pat_mentions_enum(&f.pat, enum_names, variants, has_unqualified)),
        Pat::Slice(sl) => sl
            .elems
            .iter()
            .any(|e| pat_mentions_enum(e, enum_names, variants, has_unqualified)),
        Pat::Reference(r) => pat_mentions_enum(&r.pat, enum_names, variants, has_unqualified),
        Pat::Paren(p) => pat_mentions_enum(&p.pat, enum_names, variants, has_unqualified),
        Pat::Or(or) => or
            .cases
            .iter()
            .any(|c| pat_mentions_enum(c, enum_names, variants, has_unqualified)),
        _ => false,
    }
}

/// Returns `true` if unguarded pattern `cover` matches a brand-new variant of the enum in every
/// position where `target` matched an existing variant (while subsuming all sibling sub-patterns).
fn pat_covers_new_variant(
    cover: &Pat,
    target: &Pat,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    if is_catch_all_pat(cover, variants, has_unqualified) {
        return true;
    }
    if is_direct_enum_pat(target, enum_names, variants, has_unqualified) {
        return false;
    }
    match (cover, target) {
        (Pat::Paren(c), t) => pat_covers_new_variant(&c.pat, t, enum_names, variants, has_unqualified),
        (c, Pat::Paren(t)) => pat_covers_new_variant(c, &t.pat, enum_names, variants, has_unqualified),
        (Pat::Reference(c), Pat::Reference(t)) => {
            pat_covers_new_variant(&c.pat, &t.pat, enum_names, variants, has_unqualified)
        }
        (Pat::Ident(ci), t) if ci.subpat.is_some() => pat_covers_new_variant(
            &ci.subpat.as_ref().unwrap().1,
            t,
            enum_names,
            variants,
            has_unqualified,
        ),
        (c, Pat::Ident(ti)) if ti.subpat.is_some() => pat_covers_new_variant(
            c,
            &ti.subpat.as_ref().unwrap().1,
            enum_names,
            variants,
            has_unqualified,
        ),
        (Pat::Or(co), t) => co
            .cases
            .iter()
            .any(|c| pat_covers_new_variant(c, t, enum_names, variants, has_unqualified)),
        (Pat::Tuple(ct), Pat::Tuple(tt)) if ct.elems.len() == tt.elems.len() => {
            ct.elems.iter().zip(&tt.elems).all(|(ce, te)| {
                if pat_mentions_enum(te, enum_names, variants, has_unqualified) {
                    pat_covers_new_variant(ce, te, enum_names, variants, has_unqualified)
                } else {
                    pat_subsumes_sibling(ce, te, variants, has_unqualified)
                }
            })
        }
        (Pat::TupleStruct(cts), Pat::TupleStruct(tts))
            if path_last_ident(&cts.path) == path_last_ident(&tts.path)
                && cts.elems.len() == tts.elems.len() =>
        {
            cts.elems.iter().zip(&tts.elems).all(|(ce, te)| {
                if pat_mentions_enum(te, enum_names, variants, has_unqualified) {
                    pat_covers_new_variant(ce, te, enum_names, variants, has_unqualified)
                } else {
                    pat_subsumes_sibling(ce, te, variants, has_unqualified)
                }
            })
        }
        (Pat::Struct(cs), Pat::Struct(ts))
            if path_last_ident(&cs.path) == path_last_ident(&ts.path) =>
        {
            let target_fields_ok = ts.fields.iter().all(|tf| {
                if let Some(cf) = cs.fields.iter().find(|f| f.member == tf.member) {
                    if pat_mentions_enum(&tf.pat, enum_names, variants, has_unqualified) {
                        pat_covers_new_variant(&cf.pat, &tf.pat, enum_names, variants, has_unqualified)
                    } else {
                        pat_subsumes_sibling(&cf.pat, &tf.pat, variants, has_unqualified)
                    }
                } else {
                    cs.rest.is_some()
                }
            });
            let extra_cover_fields_ok = cs.fields.iter().all(|cf| {
                ts.fields.iter().any(|tf| tf.member == cf.member)
                    || is_catch_all_pat(&cf.pat, variants, has_unqualified)
            });
            target_fields_ok && extra_cover_fields_ok
        }
        (Pat::Slice(csl), Pat::Slice(tsl)) if csl.elems.len() == tsl.elems.len() => {
            csl.elems.iter().zip(&tsl.elems).all(|(ce, te)| {
                if pat_mentions_enum(te, enum_names, variants, has_unqualified) {
                    pat_covers_new_variant(ce, te, enum_names, variants, has_unqualified)
                } else {
                    pat_subsumes_sibling(ce, te, variants, has_unqualified)
                }
            })
        }
        _ => false,
    }
}

fn pat_subsumes_sibling(
    cover: &Pat,
    target: &Pat,
    variants: &BTreeSet<&str>,
    has_unqualified: bool,
) -> bool {
    if is_catch_all_pat(cover, variants, has_unqualified) {
        return true;
    }
    match (cover, target) {
        (Pat::Paren(c), t) => pat_subsumes_sibling(&c.pat, t, variants, has_unqualified),
        (c, Pat::Paren(t)) => pat_subsumes_sibling(c, &t.pat, variants, has_unqualified),
        (Pat::Reference(c), Pat::Reference(t)) => {
            pat_subsumes_sibling(&c.pat, &t.pat, variants, has_unqualified)
        }
        (Pat::Lit(cl), Pat::Lit(tl)) => cl.lit == tl.lit,
        (Pat::Path(cp), Pat::Path(tp)) => path_last_ident(&cp.path) == path_last_ident(&tp.path),
        (Pat::Tuple(ct), Pat::Tuple(tt)) if ct.elems.len() == tt.elems.len() => ct
            .elems
            .iter()
            .zip(&tt.elems)
            .all(|(ce, te)| pat_subsumes_sibling(ce, te, variants, has_unqualified)),
        (Pat::TupleStruct(cts), Pat::TupleStruct(tts))
            if path_last_ident(&cts.path) == path_last_ident(&tts.path)
                && cts.elems.len() == tts.elems.len() =>
        {
            cts.elems
                .iter()
                .zip(&tts.elems)
                .all(|(ce, te)| pat_subsumes_sibling(ce, te, variants, has_unqualified))
        }
        _ => false,
    }
}

fn path_last_ident(path: &syn::Path) -> Option<String> {
    path.segments.last().map(|s| s.ident.to_string())
}
