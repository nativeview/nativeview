//! App-defined enum lookup, variant insertion, and project-wide exhaustive `match` detection.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables};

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
                let mut last_variant_tok = None;
                let mut k = open + 1;
                while k < close {
                    if lex.is_punct(k, b'#') && lex.is_punct(k + 1, b'[') {
                        k = lex.close(k + 1) + 1;
                        continue;
                    }
                    if let Some(v) = lex.ident(k) {
                        variants.push(v.to_owned());
                        last_variant_tok = Some(k);
                        k += 1;
                        while k < close && !lex.is_punct(k, b',') {
                            k = lex.step_over(k);
                        }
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
                } else if let Some(last) = last_variant_tok {
                    lex.tokens[last].end
                } else {
                    lex.tokens[open].end
                };
                let indent = last_variant_tok
                    .map(|t| line_indent(src, lex.tokens[t].start).to_owned())
                    .unwrap_or_else(|| format!("{}    ", line_indent(src, lex.tokens[i].start)));
                return Some(EnumLocation {
                    path: path.to_path_buf(),
                    variants,
                    insert_offset,
                    needs_comma: !has_trailing_comma && last_variant_tok.is_some(),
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

/// Scans every tracked file in `project` for an exhaustive `match` expression on `enum_name`.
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
        let has_glob_or_variant_import =
            doc.text().contains(&format!("{enum_name}::*"))
                || doc.text().contains(&format!("{enum_name}::{{"));
        if let Some(line) =
            find_exhaustive_match_in_lex(&lex, enum_name, &variant_set, has_glob_or_variant_import)
        {
            return Some((path.clone(), line));
        }
    }
    None
}

fn find_exhaustive_match_in_lex(
    lex: &Lex<'_>,
    enum_name: &str,
    variants: &BTreeSet<&str>,
    has_unqualified_import: bool,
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
                if is_exhaustive_match_block(
                    lex,
                    open + 1,
                    close,
                    enum_name,
                    variants,
                    has_unqualified_import,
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
    enum_name: &str,
    variants: &BTreeSet<&str>,
    has_unqualified_import: bool,
) -> bool {
    let mut mentions_enum = false;
    let mut has_wildcard = false;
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

        let mut p = pat_start;
        while p < pat_end {
            if lex.is_ident(p, enum_name)
                && p + 3 < pat_end
                && lex.is_punct(p + 1, b':')
                && lex.is_punct(p + 2, b':')
                && lex.ident(p + 3).is_some_and(|v| variants.contains(v))
            {
                mentions_enum = true;
            } else if has_unqualified_import
                && lex.ident(p).is_some_and(|v| variants.contains(v))
                && (p == pat_start || !lex.is_punct(p - 1, b':'))
            {
                mentions_enum = true;
            }
            p += 1;
        }

        if !has_guard && is_catch_all_pattern(lex, pat_start, pat_end, variants) {
            has_wildcard = true;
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
    mentions_enum && !has_wildcard
}

fn is_catch_all_pattern(lex: &Lex<'_>, start: usize, end: usize, variants: &BTreeSet<&str>) -> bool {
    let mut cur = start;
    if cur < end && lex.is_ident(cur, "ref") {
        cur += 1;
    }
    if cur < end && lex.is_ident(cur, "mut") {
        cur += 1;
    }
    if cur + 1 != end {
        return false;
    }
    let Some(id) = lex.ident(cur) else { return false };
    if id == "_" {
        return true;
    }
    !variants.contains(id) && id.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
}
