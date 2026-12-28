//! Project-wide exhaustive `match` detection for app-defined and `recipe!`-generated enums.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;

use nativeview_view_syntax::{Lex, LexTables, is_macro_rules_at};
use syn::Pat;

use super::extend::is_app_rust_path;
use super::match_pats::{flatten_or_pat, pat_mentions_enum, pats_cover_new_variant};
use crate::change::display_position;
use crate::project::Project;

/// Scans every tracked file in `project` for an exhaustive `match` expression on `enum_name`
/// (covering direct references, `use ...::Enum as Alias`, `type T = Enum;`,
/// `impl Enum { match self { Self::... } }`, `use Enum::*` / `use Enum::{...}` / `use Enum::Var`,
/// block-bodied arms without trailing commas, slice `[..]` / `[_, ..]`, and tuple catch-alls).
/// Returns `Some((path, 1-based line))` for the first exhaustive `match` found.
pub(crate) fn find_exhaustive_match(
    project: &Project,
    enum_name: &str,
    variants: &[String],
) -> Option<(PathBuf, u32)> {
    let variant_set: BTreeSet<&str> = variants.iter().map(String::as_str).collect();
    for (path, doc) in project.documents() {
        if !is_app_rust_path(path) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(doc.text()) else {
            continue;
        };
        let lex = tables.lex(doc.text());
        let enum_names = collect_enum_names(&lex, enum_name);
        let impl_ranges = collect_enum_impl_ranges(&lex, &enum_names);
        let unqualified_variants = collect_unqualified_variants(&lex, &enum_names, &variant_set);
        if let Some(line) = find_exhaustive_match_in_lex(
            &lex,
            &enum_names,
            &impl_ranges,
            &variant_set,
            &unqualified_variants,
        ) {
            return Some((path.clone(), line));
        }
    }
    None
}

/// Collects `enum_name`, `use ...::Enum as Alias;` aliases, and `type Alias = ...::Enum;` aliases
/// (propagating transitive chains such as `type U = T;`).
fn collect_enum_names(lex: &Lex<'_>, enum_name: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    names.insert(enum_name.to_owned());

    loop {
        let before = names.len();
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
                    if let Some(id) = lex.ident(k)
                        && names.contains(id)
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
            if lex.is_ident(i, "type") && i + 3 < lex.len() {
                if let Some(alias) = lex.ident(i + 1) {
                    let mut eq = i + 2;
                    while eq < lex.len() && !lex.is_punct(eq, b'=') && !lex.is_punct(eq, b';') {
                        eq = lex.step_over(eq);
                    }
                    if eq < lex.len() && lex.is_punct(eq, b'=') {
                        let mut semi = eq + 1;
                        while semi < lex.len() && !lex.is_punct(semi, b';') {
                            semi = lex.step_over(semi);
                        }
                        if rhs_is_enum_path(lex, eq + 1, semi, &names) {
                            names.insert(alias.to_owned());
                        }
                        i = semi + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
        if names.len() == before {
            break;
        }
    }
    names
}

/// Returns `true` when `start..end` is a bare or module-qualified path ending in one of `names`
/// (e.g. `Tone` or `crate::tag::Tone`).
fn rhs_is_enum_path(lex: &Lex<'_>, start: usize, end: usize, names: &BTreeSet<String>) -> bool {
    if start >= end {
        return false;
    }
    let mut cur = start;
    if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
        cur += 2;
    }
    let mut last_ident = None;
    while cur < end {
        let Some(id) = lex.ident(cur) else {
            return false;
        };
        last_ident = Some(id);
        cur += 1;
        if cur == end {
            break;
        }
        if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
            cur += 2;
        } else {
            return false;
        }
    }
    last_ident.is_some_and(|id| names.contains(id))
}

/// Collects unqualified variant identifiers brought into scope via `use ...::Enum::*`,
/// `use ...::Enum::{A, B}`, `use ...::Enum::A`, or `use ...::Enum::A as LocalA`.
fn collect_unqualified_variants(
    lex: &Lex<'_>,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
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
            if semi < lex.len() {
                collect_use_variants(lex, i + 1, semi, false, enum_names, variants, &mut out);
            }
            i = semi + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn collect_use_variants(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    under_enum: bool,
    enum_names: &BTreeSet<String>,
    variants: &BTreeSet<&str>,
    out: &mut BTreeSet<String>,
) {
    let mut cur = start;
    while cur < end {
        let mut item_end = cur;
        while item_end < end && !lex.is_punct(item_end, b',') {
            item_end = lex.step_over(item_end);
        }
        let mut k = cur;
        let mut in_enum = under_enum;
        if k + 1 < item_end && lex.is_punct(k, b':') && lex.is_punct(k + 1, b':') {
            k += 2;
        }
        while k < item_end {
            if lex.is_punct(k, b'{') {
                let close = lex.close(k);
                collect_use_variants(lex, k + 1, close, in_enum, enum_names, variants, out);
                break;
            }
            if lex.is_punct(k, b'*') {
                if in_enum {
                    for v in variants {
                        out.insert((*v).to_owned());
                    }
                }
                break;
            }
            if let Some(id) = lex.ident(k) {
                if k + 2 < item_end && lex.is_punct(k + 1, b':') && lex.is_punct(k + 2, b':') {
                    in_enum = enum_names.contains(id);
                    k += 3;
                    continue;
                }
                if in_enum && variants.contains(id) {
                    let local_name = if k + 2 < item_end && lex.is_ident(k + 1, "as") {
                        lex.ident(k + 2).unwrap_or(id)
                    } else {
                        id
                    };
                    if local_name != "_" {
                        out.insert(local_name.to_owned());
                    }
                }
                break;
            }
            k += 1;
        }
        cur = if item_end < end { item_end + 1 } else { end };
    }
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
    unqualified_variants: &BTreeSet<String>,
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
                    unqualified_variants,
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
    unqualified_variants: &BTreeSet<String>,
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
            if let Ok(parsed) =
                syn::parse::Parser::parse_str(Pat::parse_multi_with_leading_vert, pat_src)
            {
                let mut flat = Vec::new();
                flatten_or_pat(parsed, &mut flat);
                for pat in flat {
                    if pat_mentions_enum(&pat, enum_names, variants, unqualified_variants) {
                        enum_mentioning.push(pat.clone());
                    }
                    if !has_guard {
                        unguarded_pats.push(pat);
                    }
                }
            }
        }

        cur = skip_match_arm_body(lex, arrow_tok + 2, end);
    }

    if enum_mentioning.is_empty() {
        return false;
    }
    enum_mentioning.iter().any(|target| {
        !pats_cover_new_variant(
            &unguarded_pats,
            target,
            enum_names,
            variants,
            unqualified_variants,
        )
    })
}

/// Advances past one match-arm body starting at `start` (right after `=>`), properly terminating
/// block-bodied expressions (`{ ... }`, `if ... { ... } else { ... }`, `match ... { ... }`,
/// `loop { ... }`, `while ... { ... }`, `for ... { ... }`, `unsafe { ... }`, `async { ... }`,
/// `const { ... }`) even when no trailing comma follows the closing brace.
fn skip_match_arm_body(lex: &Lex<'_>, start: usize, end: usize) -> usize {
    let mut cur = start;
    if cur >= end {
        return end;
    }
    // Skip optional loop/block label `'label:`.
    if lex.text(cur).starts_with('\'')
        && cur + 1 < end
        && lex.is_punct(cur + 1, b':')
        && !(cur + 2 < end && lex.is_punct(cur + 2, b':'))
    {
        cur += 2;
    }
    if let Some(after_block) = try_skip_expr_with_block(lex, cur, end) {
        if after_block < end && lex.is_punct(after_block, b',') {
            return after_block + 1;
        }
        // Only keep scanning to `,` if the block expression is continued by an operator/postfix
        // (e.g. `if c { 1 } else { 2 } + 1,`). Otherwise the arm ended cleanly without a comma.
        if after_block >= end || !continues_after_block_expr(lex, after_block, end) {
            return after_block;
        }
        cur = after_block;
    }
    while cur < end && !lex.is_punct(cur, b',') {
        cur = lex.step_over(cur);
    }
    if cur < end && lex.is_punct(cur, b',') {
        cur += 1;
    }
    cur
}

fn try_skip_expr_with_block(lex: &Lex<'_>, start: usize, end: usize) -> Option<usize> {
    if start >= end {
        return None;
    }
    if lex.is_punct(start, b'{') {
        return Some(lex.close(start) + 1);
    }
    if matches!(lex.ident(start), Some("unsafe" | "const" | "try" | "loop")) {
        if start + 1 < end && lex.is_punct(start + 1, b'{') {
            return Some(lex.close(start + 1) + 1);
        }
        return None;
    }
    if lex.is_ident(start, "async") {
        let mut k = start + 1;
        if k < end && lex.is_ident(k, "move") {
            k += 1;
        }
        if k < end && lex.is_punct(k, b'{') {
            return Some(lex.close(k) + 1);
        }
        return None;
    }
    if matches!(lex.ident(start), Some("match" | "while" | "for")) {
        let mut k = start + 1;
        while k < end && !lex.is_punct(k, b'{') && !lex.is_punct(k, b',') {
            k = lex.step_over(k);
        }
        if k < end && lex.is_punct(k, b'{') {
            return Some(lex.close(k) + 1);
        }
        return None;
    }
    if lex.is_ident(start, "if") {
        let mut k = start + 1;
        loop {
            while k < end && !lex.is_punct(k, b'{') && !lex.is_punct(k, b',') {
                k = lex.step_over(k);
            }
            if k >= end || !lex.is_punct(k, b'{') {
                return None;
            }
            k = lex.close(k) + 1;
            if k < end && lex.is_ident(k, "else") {
                k += 1;
                if k < end && lex.is_ident(k, "if") {
                    k += 1;
                    continue;
                }
                if k < end && lex.is_punct(k, b'{') {
                    k = lex.close(k) + 1;
                }
            }
            return Some(k);
        }
    }
    None
}

fn continues_after_block_expr(lex: &Lex<'_>, tok: usize, end: usize) -> bool {
    if lex.is_ident(tok, "as") {
        return true;
    }
    match lex.punct_byte(tok) {
        Some(b'.' | b'?' | b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'&' | b'=' | b'<' | b'>') => {
            true
        }
        // `||` continues a boolean expression, whereas a single `|` starts an or-pattern arm.
        Some(b'|') => tok + 1 < end && lex.is_punct(tok + 1, b'|'),
        _ => false,
    }
}
