//! Project-wide app-defined enum resolution (disambiguating same-named enums across modules) and
//! variant insertion preserving enum discriminants.

use std::path::{Component, Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables};

use super::{detect_newline, line_indent};
use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

pub(crate) struct EnumLocation {
    pub(crate) path: PathBuf,
    pub(crate) variants: Vec<String>,
    insert_offset: usize,
    needs_comma: bool,
    indent: String,
    nl: &'static str,
}

/// Resolves an explicit axis enum type (`Tone`, `tag::Tone`, `crate::tag::Tone`, etc.) referenced
/// from `recipe_path` to its app-defined [`EnumLocation`].
///
/// Resolution order:
/// 1. Same file (`recipe_path`) when `explicit_ty` has no module qualifier.
/// 2. Explicit module qualifier (`tag::Tone`, `crate::tag::Tone`, `super::tag::Tone`) or a `use`
///    import of `simple_name` in `recipe_lex` matched against tracked project module paths.
/// 3. Single matching definition in `project` when no conflicting candidates exist.
///
/// Returns `Ok(None)` when the enum is external (not defined in `project`), and `Err` if multiple
/// distinct tracked enums match without an unambiguous path.
pub(crate) fn resolve_project_enum(
    project: &Project,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    explicit_ty: &str,
) -> Result<Option<EnumLocation>, EditError> {
    let raw_segs: Vec<&str> = explicit_ty
        .split("::")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&simple_name) = raw_segs.last() else {
        return Ok(None);
    };
    let qualifier = &raw_segs[..raw_segs.len() - 1];

    let mut candidates: Vec<EnumLocation> = Vec::new();
    for (path, doc) in project.documents() {
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        if let Some(loc) = find_enum_in_lex(path, &lex, simple_name) {
            candidates.push(loc);
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }

    // 1. Unqualified name defined directly in the recipe's own file wins.
    if qualifier.is_empty()
        && let Some(idx) = candidates.iter().position(|c| c.path == recipe_path)
    {
        return Ok(Some(candidates.swap_remove(idx)));
    }

    // 2. Determine target module path segments from either an explicit qualifier or a `use` import.
    let imported_paths = if qualifier.is_empty() {
        find_imported_module_paths(recipe_lex, simple_name)
    } else {
        vec![qualifier.iter().map(|s| (*s).to_owned()).collect()]
    };

    if !imported_paths.is_empty() {
        let mut matched: Vec<EnumLocation> = candidates
            .into_iter()
            .filter(|cand| {
                imported_paths
                    .iter()
                    .any(|segs| path_matches_module_segments(recipe_path, &cand.path, segs))
            })
            .collect();
        return match matched.len() {
            0 => Ok(None),
            1 => Ok(Some(matched.remove(0))),
            _ => Err(ambiguous_enum_error(explicit_ty, &matched)),
        };
    }

    if candidates.len() == 1 {
        return Ok(Some(candidates.remove(0)));
    }

    Err(ambiguous_enum_error(explicit_ty, &candidates))
}

fn ambiguous_enum_error(explicit_ty: &str, matches: &[EnumLocation]) -> EditError {
    let files: Vec<String> = matches.iter().map(|m| m.path.display().to_string()).collect();
    EditError::Variant(format!(
        "ambiguous enum `{explicit_ty}`: multiple definitions found ({}); qualify the axis enum path or import it explicitly",
        files.join(", ")
    ))
}

/// Extracts module path segments (excluding the final item name) from `use` statements in `lex`
/// that import `item_name` directly (e.g. `use crate::tag::Tone;` -> `["crate", "tag"]`,
/// `use super::tag::{Other, Tone};` -> `["super", "tag"]`).
fn find_imported_module_paths(lex: &Lex<'_>, item_name: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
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
                collect_use_tree_paths(lex, i + 1, semi, &mut Vec::new(), item_name, &mut out);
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
    out
}

fn collect_use_tree_paths(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    prefix: &mut Vec<String>,
    target: &str,
    out: &mut Vec<Vec<String>>,
) {
    let mut cur = start;
    while cur < end {
        let mut item_end = cur;
        while item_end < end && !lex.is_punct(item_end, b',') {
            item_end = lex.step_over(item_end);
        }
        let saved_len = prefix.len();
        let mut k = cur;
        if k + 1 < item_end && lex.is_punct(k, b':') && lex.is_punct(k + 1, b':') {
            k += 2;
        }
        while k < item_end {
            if lex.is_punct(k, b'{') {
                let close = lex.close(k);
                collect_use_tree_paths(lex, k + 1, close, prefix, target, out);
                break;
            }
            if lex.is_punct(k, b'*') {
                // Glob import `use crate::tag::*;` could provide `target`.
                if !prefix.is_empty() {
                    out.push(prefix.clone());
                }
                break;
            }
            if let Some(id) = lex.ident(k) {
                if k + 2 < item_end && lex.is_punct(k + 1, b':') && lex.is_punct(k + 2, b':') {
                    prefix.push(id.to_owned());
                    k += 3;
                    continue;
                }
                // Leaf `id` (possibly `id as alias`).
                let effective = if k + 2 < item_end && lex.is_ident(k + 1, "as") {
                    lex.ident(k + 2).unwrap_or(id)
                } else {
                    id
                };
                if effective == target && !prefix.is_empty() {
                    out.push(prefix.clone());
                }
                break;
            }
            k += 1;
        }
        prefix.truncate(saved_len);
        cur = if item_end < end { item_end + 1 } else { end };
    }
}

/// Checks whether tracked file `candidate` corresponds to Rust module `segments` resolved relative
/// to `from_file`.
fn path_matches_module_segments(from_file: &Path, candidate: &Path, segments: &[String]) -> bool {
    if segments.is_empty() {
        return false;
    }
    let cand_mods = file_module_segments(candidate);
    let from_mods = file_module_segments(from_file);
    let expected: Vec<String> = match segments[0].as_str() {
        "crate" => segments[1..].to_vec(),
        "self" => {
            let mut v = from_mods;
            v.extend(segments[1..].iter().cloned());
            v
        }
        "super" => {
            let mut v = from_mods;
            let mut idx = 0usize;
            while idx < segments.len() && segments[idx] == "super" {
                v.pop();
                idx += 1;
            }
            v.extend(segments[idx..].iter().cloned());
            v
        }
        _ => {
            // Bare path `tag` or `ui::tag`: may be relative to current module or crate root.
            if cand_mods.ends_with(segments) {
                return true;
            }
            let mut rel = from_mods;
            rel.extend(segments.iter().cloned());
            return cand_mods == rel;
        }
    };
    cand_mods == expected || (!expected.is_empty() && cand_mods.ends_with(&expected))
}

/// Extracts crate-relative module segments for a `.rs` path (e.g. `src/ui/tag.rs` -> `["ui", "tag"]`,
/// `src/lib.rs` -> `[]`, `src/tag/mod.rs` -> `["tag"]`).
fn file_module_segments(path: &Path) -> Vec<String> {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str().map(str::to_owned),
            _ => None,
        })
        .collect();
    let start = comps
        .iter()
        .rposition(|c| c == "src")
        .map_or(0, |idx| idx + 1);
    let mut segs = comps[start..].to_vec();
    if let Some(last) = segs.last_mut() {
        if let Some(stem) = last.strip_suffix(".rs") {
            *last = stem.to_owned();
        }
    }
    if matches!(segs.last().map(String::as_str), Some("lib" | "main" | "mod")) {
        segs.pop();
    }
    segs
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
