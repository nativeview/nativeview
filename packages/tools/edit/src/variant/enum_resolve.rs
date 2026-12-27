//! Project-wide app-defined enum resolution (disambiguating same-named enums across modules,
//! inline `mod` blocks, `pub use` re-exports, and workspace crates) and variant insertion
//! preserving enum discriminants.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables};

use super::extend::is_app_rust_path;
use super::mod_paths::{
    collect_tracked_modules, crate_name_of, file_module_segments, find_imported_module_paths,
    module_match_rank, resolve_imported_paths, resolve_qualifier_paths, TrackedModule,
};
use super::{detect_newline, line_indent};
use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

pub(crate) struct EnumLocation {
    pub(crate) path: PathBuf,
    pub(crate) variants: Vec<String>,
    crate_name: Option<String>,
    mods: Vec<String>,
    is_inline: bool,
    insert_offset: usize,
    needs_comma: bool,
    indent: String,
    nl: &'static str,
}

/// Resolves an explicit axis enum type (`Tone`, `tag::Tone`, `crate::tag::Tone`, etc.) referenced
/// from `recipe_path` to its app-defined [`EnumLocation`].
pub(crate) fn resolve_project_enum(
    project: &Project,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    explicit_ty: &str,
    required_arms: &[&str],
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
    let mut tracked_modules: Vec<TrackedModule> = Vec::new();
    let mut tracked_crates: HashSet<String> = HashSet::new();
    for (path, doc) in project.documents() {
        if !is_app_rust_path(path) {
            continue;
        }
        let cname = crate_name_of(path);
        if let Some(ref c) = cname {
            tracked_crates.insert(c.clone());
        }
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        let first_mod = tracked_modules.len();
        collect_tracked_modules(path, cname, &lex, &mut tracked_modules);
        for tm in &tracked_modules[first_mod..] {
            for loc in find_enums_in_module(tm, &lex, simple_name) {
                if arms_compatible(&loc.variants, required_arms) {
                    candidates.push(loc);
                }
            }
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }

    // 1. Unqualified name defined directly at top-level of the recipe's own file wins.
    if qualifier.is_empty()
        && let Some(idx) = candidates
            .iter()
            .position(|c| c.path == recipe_path && !c.is_inline)
    {
        return Ok(Some(candidates.swap_remove(idx)));
    }

    // 2. Determine target module path segments from either an explicit qualifier or `use` imports.
    let imported_paths = if qualifier.is_empty() {
        resolve_imported_paths(recipe_lex, 0, recipe_lex.len(), simple_name, false)
    } else {
        resolve_qualifier_paths(recipe_lex, qualifier)
    };

    if !imported_paths.is_empty() {
        // 3. Direct match + bounded `pub use` re-export BFS across all tracked modules (files and
        //    inline `mod` blocks), carrying the origin `(crate_name, mods)` in each queue entry.
        let mut best_rank: u8 = 0;
        let mut best_indices: Vec<usize> = Vec::new();
        let mut visited: HashSet<(Option<String>, Vec<String>, Vec<String>)> = HashSet::new();
        let mut queue: VecDeque<(Option<String>, Vec<String>, Vec<String>, u8)> = VecDeque::new();
        let mut saw_untracked_in_project = false;
        let mut untracked_crates: HashSet<String> = HashSet::new();

        let recipe_crate = crate_name_of(recipe_path);
        let recipe_mods = file_module_segments(recipe_path);
        for segs in &imported_paths {
            let key = (recipe_crate.clone(), recipe_mods.clone(), segs.clone());
            if visited.insert(key) {
                queue.push_back((recipe_crate.clone(), recipe_mods.clone(), segs.clone(), 0));
            }
        }

        while let Some((orig_crate, orig_mods, segs, depth)) = queue.pop_front() {
            let mut matched_candidate = false;
            for (idx, cand) in candidates.iter().enumerate() {
                if let Some(rank) = module_match_rank(
                    orig_crate.as_deref(),
                    &orig_mods,
                    cand.crate_name.as_deref(),
                    &cand.mods,
                    &segs,
                ) {
                    matched_candidate = true;
                    if rank > best_rank {
                        best_rank = rank;
                        best_indices.clear();
                        best_indices.push(idx);
                    } else if rank == best_rank && !best_indices.contains(&idx) {
                        best_indices.push(idx);
                    }
                }
            }
            if depth >= 4 {
                continue;
            }
            let mut matched_reexport_mod = false;
            for tm in &tracked_modules {
                if module_match_rank(
                    orig_crate.as_deref(),
                    &orig_mods,
                    tm.crate_name.as_deref(),
                    &tm.mods,
                    &segs,
                )
                .is_none()
                {
                    continue;
                }
                matched_reexport_mod = true;
                let Some(doc) = project.document(&tm.path) else { continue };
                let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
                let mod_lex = tables.lex(doc.text());
                for next_segs in
                    resolve_imported_paths(&mod_lex, tm.start, tm.end, simple_name, true)
                {
                    let key = (tm.crate_name.clone(), tm.mods.clone(), next_segs.clone());
                    if visited.insert(key) {
                        queue.push_back((
                            tm.crate_name.clone(),
                            tm.mods.clone(),
                            next_segs,
                            depth + 1,
                        ));
                    }
                }
            }
            if !matched_candidate && !matched_reexport_mod {
                let owned_item = is_owned_tracked_item(
                    project,
                    &tracked_modules,
                    &tracked_crates,
                    orig_crate.as_deref(),
                    &orig_mods,
                    &segs,
                );
                if !owned_item && let Some(first) = segs.first().map(String::as_str) {
                    if matches!(first, "crate" | "self" | "super") {
                        saw_untracked_in_project = true;
                    } else if tracked_crates.contains(first) {
                        saw_untracked_in_project = true;
                        untracked_crates.insert(first.to_owned());
                    }
                }
            }
        }

        if best_indices.len() == 1 {
            return Ok(Some(candidates.swap_remove(best_indices[0])));
        }
        if best_indices.len() > 1 {
            let matched: Vec<&EnumLocation> =
                best_indices.iter().map(|&idx| &candidates[idx]).collect();
            return Err(ambiguous_enum_error(explicit_ty, &matched));
        }

        // 4. Only fall back when the search reached an untracked in-project module.
        if !saw_untracked_in_project {
            return Ok(None);
        }

        if !untracked_crates.is_empty() {
            let crate_scoped: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter(|(_, cand)| {
                    cand.crate_name.as_ref().is_some_and(|c| untracked_crates.contains(c))
                })
                .map(|(idx, _)| idx)
                .collect();
            return match crate_scoped.len() {
                0 => Ok(None),
                1 => Ok(Some(candidates.swap_remove(crate_scoped[0]))),
                _ => {
                    let matched: Vec<&EnumLocation> =
                        crate_scoped.iter().map(|&idx| &candidates[idx]).collect();
                    Err(ambiguous_enum_error(explicit_ty, &matched))
                }
            };
        }

        if candidates.len() == 1 {
            return Ok(Some(candidates.remove(0)));
        }
        let refs: Vec<&EnumLocation> = candidates.iter().collect();
        return Err(ambiguous_enum_error(explicit_ty, &refs));
    }

    if candidates.len() == 1 {
        return Ok(Some(candidates.remove(0)));
    }
    let refs: Vec<&EnumLocation> = candidates.iter().collect();
    Err(ambiguous_enum_error(explicit_ty, &refs))
}

fn is_owned_tracked_item(
    project: &Project,
    tracked_modules: &[TrackedModule],
    tracked_crates: &HashSet<String>,
    orig_crate: Option<&str>,
    orig_mods: &[String],
    segs: &[String],
) -> bool {
    if segs.len() < 2 {
        return false;
    }
    let mut visited: HashSet<(Option<String>, Vec<String>, Vec<String>, String)> = HashSet::new();
    let mut queue: VecDeque<(Option<String>, Vec<String>, Vec<String>, String, u8)> =
        VecDeque::new();
    let init_parent = segs[..segs.len() - 1].to_vec();
    let init_item = segs[segs.len() - 1].clone();
    let init_key = (
        orig_crate.map(str::to_owned),
        orig_mods.to_vec(),
        init_parent.clone(),
        init_item.clone(),
    );
    visited.insert(init_key);
    queue.push_back((
        orig_crate.map(str::to_owned),
        orig_mods.to_vec(),
        init_parent,
        init_item,
        0,
    ));

    while let Some((cur_crate, cur_mods, parent_segs, item_name, depth)) = queue.pop_front() {
        for tm in tracked_modules {
            if module_match_rank(
                cur_crate.as_deref(),
                &cur_mods,
                tm.crate_name.as_deref(),
                &tm.mods,
                &parent_segs,
            )
            .is_none()
            {
                continue;
            }
            let Some(doc) = project.document(&tm.path) else { continue };
            let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
            let lex = tables.lex(doc.text());
            if module_declares_non_mod_item(&lex, tm.start, tm.end, &item_name) {
                return true;
            }
            if depth >= 4 {
                continue;
            }
            let (named, globs) =
                find_imported_module_paths(&lex, tm.start, tm.end, &item_name, true);
            for (next_parent, orig_ident) in named {
                // An explicit named `pub use external_crate::Item;` inside a tracked module
                // resolves `item_name` to that external crate, so it must NOT trigger Step 4's
                // fallback into an unrelated local file.
                if next_parent.first().is_some_and(|first| {
                    !matches!(first.as_str(), "crate" | "self" | "super")
                        && !tracked_crates.contains(first.as_str())
                }) {
                    return true;
                }
                let key = (
                    tm.crate_name.clone(),
                    tm.mods.clone(),
                    next_parent.clone(),
                    orig_ident.clone(),
                );
                if visited.insert(key) {
                    queue.push_back((
                        tm.crate_name.clone(),
                        tm.mods.clone(),
                        next_parent,
                        orig_ident,
                        depth + 1,
                    ));
                }
            }
            for next_parent in globs {
                let key = (
                    tm.crate_name.clone(),
                    tm.mods.clone(),
                    next_parent.clone(),
                    item_name.clone(),
                );
                if visited.insert(key) {
                    queue.push_back((
                        tm.crate_name.clone(),
                        tm.mods.clone(),
                        next_parent,
                        item_name.clone(),
                        depth + 1,
                    ));
                }
            }
        }
    }
    false
}

fn module_declares_non_mod_item(lex: &Lex<'_>, start: usize, end: usize, name: &str) -> bool {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if i + 1 < end
            && matches!(lex.ident(i), Some("enum" | "struct" | "trait" | "type"))
            && lex.is_ident(i + 1, name)
        {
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

fn arms_compatible(variants: &[String], required_arms: &[&str]) -> bool {
    required_arms
        .iter()
        .all(|arm| variants.iter().any(|v| v == arm))
}

fn ambiguous_enum_error(explicit_ty: &str, matches: &[&EnumLocation]) -> EditError {
    let files: Vec<String> = matches.iter().map(|m| m.path.display().to_string()).collect();
    EditError::Variant(format!(
        "ambiguous enum `{explicit_ty}`: multiple definitions found ({}); qualify the axis enum path or import it explicitly",
        files.join(", ")
    ))
}

/// Scans directly inside one [`TrackedModule`] range `[tm.start..tm.end)` (skipping nested `{}`)
/// for `enum <enum_name> { ... }` definitions.
fn find_enums_in_module(tm: &TrackedModule, lex: &Lex<'_>, enum_name: &str) -> Vec<EnumLocation> {
    let mut out = Vec::new();
    let mut i = tm.start;
    while i < tm.end {
        if let Some(behind) = is_macro_rules_at(lex, i, tm.end) {
            i = behind;
            continue;
        }
        if i + 2 < tm.end && lex.is_ident(i, "enum") && lex.is_ident(i + 1, enum_name) {
            let mut cur = i + 2;
            while cur < tm.end && !lex.is_punct(cur, b'{') {
                if lex.is_punct(cur, b';') {
                    break;
                }
                cur = lex.step_over(cur);
            }
            if cur < tm.end && lex.is_punct(cur, b'{') {
                let open = cur;
                let close = lex.close(open);
                out.push(parse_enum_location(tm, lex, i, open, close));
                i = close + 1;
                continue;
            }
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn parse_enum_location(
    tm: &TrackedModule,
    lex: &Lex<'_>,
    enum_tok: usize,
    open: usize,
    close: usize,
) -> EnumLocation {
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
        .unwrap_or_else(|| format!("{}    ", line_indent(src, lex.tokens[enum_tok].start)));
    EnumLocation {
        path: tm.path.clone(),
        variants,
        crate_name: tm.crate_name.clone(),
        mods: tm.mods.clone(),
        is_inline: tm.is_inline,
        insert_offset,
        needs_comma: !has_trailing_comma && last_variant_end_tok.is_some(),
        indent,
        nl,
    }
}

pub(crate) fn insert_enum_variant_change(loc: &EnumLocation, variant_name: &str) -> Change {
    let comma = if loc.needs_comma { "," } else { "" };
    Change::new(
        loc.insert_offset..loc.insert_offset,
        format!("{comma}{}{}{variant_name},", loc.nl, loc.indent),
    )
}
