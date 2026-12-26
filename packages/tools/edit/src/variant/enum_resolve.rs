//! Project-wide app-defined enum resolution (disambiguating same-named enums across modules,
//! inline `mod` blocks, `pub use` re-exports, and workspace crates) and variant insertion
//! preserving enum discriminants.

use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables};

use super::{detect_newline, line_indent};
use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

pub(crate) struct EnumLocation {
    pub(crate) path: PathBuf,
    pub(crate) variants: Vec<String>,
    inline_mods: Vec<String>,
    insert_offset: usize,
    needs_comma: bool,
    indent: String,
    nl: &'static str,
}

impl EnumLocation {
    fn full_module_segments(&self) -> Vec<String> {
        let mut segs = file_module_segments(&self.path);
        segs.extend(self.inline_mods.iter().cloned());
        segs
    }
}

/// Resolves an explicit axis enum type (`Tone`, `tag::Tone`, `crate::tag::Tone`, etc.) referenced
/// from `recipe_path` to its app-defined [`EnumLocation`].
///
/// Resolution order:
/// 1. Filter project enum definitions matching `simple_name` to those whose variants cover every
///    arm key in `required_arms` (so an unrelated local enum with the same name can never be
///    mistaken for a library enum).
/// 2. Same file (`recipe_path`, top-level) when `explicit_ty` has no module qualifier.
/// 3. Explicit module qualifier (`tag::Tone`, `crate::tag::Tone`, `super::tag::Tone`,
///    `app_ui::tag::Tone`) — resolving a bare leading segment through `use` imports first — or
///    `use` imports of `simple_name` in `recipe_lex` (with named imports strictly taking
///    precedence over globs). Match against tracked project module paths and inline `mod` blocks
///    and follow `pub use` re-exports up to depth 4 (again preferring named re-exports over globs).
/// 4. Fall back to a unique compatible in-project candidate ONLY when the search hit an untracked
///    in-project module (never when tracked re-exports resolved to an external crate).
///
/// Returns `Ok(None)` when the enum is external (not defined in `project`), and `Err` if multiple
/// distinct tracked enums match without an unambiguous path.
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
    for (path, doc) in project.documents() {
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        for loc in find_enums_in_lex(path, &lex, simple_name) {
            if arms_compatible(&loc.variants, required_arms) {
                candidates.push(loc);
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
            .position(|c| c.path == recipe_path && c.inline_mods.is_empty())
    {
        return Ok(Some(candidates.swap_remove(idx)));
    }

    let tracked_crates: HashSet<String> = project
        .documents()
        .filter_map(|(path, _)| crate_name_of(path))
        .collect();

    // 2. Determine target module path segments from either an explicit qualifier (resolving its
    //    leading segment through `use` imports first) or `use` imports of `simple_name`.
    let imported_paths = if qualifier.is_empty() {
        resolve_imported_paths(recipe_lex, simple_name, false)
    } else {
        resolve_qualifier_paths(recipe_lex, qualifier)
    };

    if !imported_paths.is_empty() {
        // 3. Direct match + bounded `pub use` re-export BFS across tracked project files.
        let mut best_rank: u8 = 0;
        let mut best_indices: Vec<usize> = Vec::new();
        let mut visited: HashSet<(PathBuf, Vec<String>)> = HashSet::new();
        let mut queue: VecDeque<(PathBuf, Vec<String>, u8)> = VecDeque::new();
        let mut saw_untracked_in_project = false;
        let mut untracked_crates: HashSet<String> = HashSet::new();

        for segs in &imported_paths {
            let key = (recipe_path.to_path_buf(), segs.clone());
            if visited.insert(key) {
                queue.push_back((recipe_path.to_path_buf(), segs.clone(), 0));
            }
        }

        while let Some((from_file, segs, depth)) = queue.pop_front() {
            let mut matched_candidate = false;
            for (idx, cand) in candidates.iter().enumerate() {
                if let Some(rank) = candidate_match_rank(&from_file, cand, &segs) {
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
            // Follow `pub use` re-exports in any tracked file whose module matches `segs`.
            let mut matched_reexport_file = false;
            for (mod_path, doc) in project.documents() {
                if file_match_rank(&from_file, mod_path, &segs).is_none() {
                    continue;
                }
                matched_reexport_file = true;
                let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
                let mod_lex = tables.lex(doc.text());
                for next_segs in resolve_imported_paths(&mod_lex, simple_name, true) {
                    let key = (mod_path.to_path_buf(), next_segs.clone());
                    if visited.insert(key) {
                        queue.push_back((mod_path.to_path_buf(), next_segs, depth + 1));
                    }
                }
            }
            if !matched_candidate && !matched_reexport_file {
                if let Some(first) = segs.first().map(String::as_str) {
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

        // 4. Only fall back when the search reached an untracked in-project module (never when
        //    tracked files re-exported from an external crate like `nativeview_ui`).
        if !saw_untracked_in_project {
            return Ok(None);
        }

        if !untracked_crates.is_empty() {
            let crate_scoped: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter(|(_, cand)| {
                    crate_name_of(&cand.path).is_some_and(|c| untracked_crates.contains(&c))
                })
                .map(|(idx, _)| idx)
                .collect();
            if crate_scoped.len() == 1 {
                return Ok(Some(candidates.swap_remove(crate_scoped[0])));
            }
            if crate_scoped.len() > 1 {
                let matched: Vec<&EnumLocation> =
                    crate_scoped.iter().map(|&idx| &candidates[idx]).collect();
                return Err(ambiguous_enum_error(explicit_ty, &matched));
            }
            return Ok(None);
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

/// Resolves an explicit qualifier (`tag::Tone` -> `["tag"]`, `ui::tag::Tone` -> `["ui", "tag"]`)
/// by first checking whether its leading segment was imported via `use` (e.g. `use crate::ui::tag;`
/// or `use crate::ui::tag as t;`).
fn resolve_qualifier_paths(lex: &Lex<'_>, qualifier: &[&str]) -> Vec<Vec<String>> {
    let Some(&first) = qualifier.first() else {
        return Vec::new();
    };
    let rest = &qualifier[1..];
    if matches!(first, "crate" | "self" | "super") {
        return vec![qualifier.iter().map(|s| (*s).to_owned()).collect()];
    }
    let (named, globs) = find_imported_module_paths(lex, first, false);
    if !named.is_empty() {
        return named
            .into_iter()
            .map(|(mut prefix, orig_ident)| {
                prefix.push(orig_ident);
                prefix.extend(rest.iter().map(|s| (*s).to_owned()));
                prefix
            })
            .collect();
    }
    let mut out = vec![qualifier.iter().map(|s| (*s).to_owned()).collect()];
    for mut glob_prefix in globs {
        glob_prefix.extend(qualifier.iter().map(|s| (*s).to_owned()));
        out.push(glob_prefix);
    }
    out
}

/// Returns named import module paths if any `use` explicitly names `item_name`, otherwise falls
/// back to glob import module paths (so a named `use nativeview_ui::Tone;` or
/// `use crate::tag::Tone;` is never shadowed or made ambiguous by an unrelated `use ...::*;`).
fn resolve_imported_paths(lex: &Lex<'_>, item_name: &str, pub_only: bool) -> Vec<Vec<String>> {
    let (named, globs) = find_imported_module_paths(lex, item_name, pub_only);
    if !named.is_empty() {
        named.into_iter().map(|(prefix, _)| prefix).collect()
    } else {
        globs
    }
}

/// Extracts `(named, globs)` module path segments from `use` statements in `lex`:
/// - `named`: `(prefix_segments, original_item_ident)` for `use a::b::Item;` or `use a::b::Orig as Item;`
/// - `globs`: `prefix_segments` for `use a::b::*;`
///
/// When `pub_only` is `true`, only `pub use` / `pub(...) use` re-exports are scanned.
fn find_imported_module_paths(
    lex: &Lex<'_>,
    item_name: &str,
    pub_only: bool,
) -> (Vec<(Vec<String>, String)>, Vec<Vec<String>>) {
    let mut named = Vec::new();
    let mut globs = Vec::new();
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "use") {
            let is_pub = is_pub_before(lex, i);
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi < lex.len() && (!pub_only || is_pub) {
                collect_use_tree_paths(
                    lex,
                    i + 1,
                    semi,
                    &mut Vec::new(),
                    item_name,
                    &mut named,
                    &mut globs,
                );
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
    (named, globs)
}

fn is_pub_before(lex: &Lex<'_>, use_tok: usize) -> bool {
    if use_tok == 0 {
        return false;
    }
    if lex.is_ident(use_tok - 1, "pub") {
        return true;
    }
    if lex.is_punct(use_tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = use_tok - 1;
        while cur > 0 {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 {
                        return cur > 0 && lex.is_ident(cur - 1, "pub");
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn collect_use_tree_paths(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    prefix: &mut Vec<String>,
    target: &str,
    named: &mut Vec<(Vec<String>, String)>,
    globs: &mut Vec<Vec<String>>,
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
                collect_use_tree_paths(lex, k + 1, close, prefix, target, named, globs);
                break;
            }
            if lex.is_punct(k, b'*') {
                if !prefix.is_empty() {
                    globs.push(prefix.clone());
                }
                break;
            }
            if let Some(id) = lex.ident(k) {
                if k + 2 < item_end && lex.is_punct(k + 1, b':') && lex.is_punct(k + 2, b':') {
                    prefix.push(id.to_owned());
                    k += 3;
                    continue;
                }
                let effective = if k + 2 < item_end && lex.is_ident(k + 1, "as") {
                    lex.ident(k + 2).unwrap_or(id)
                } else {
                    id
                };
                if effective == target && !prefix.is_empty() {
                    named.push((prefix.clone(), id.to_owned()));
                }
                break;
            }
            k += 1;
        }
        prefix.truncate(saved_len);
        cur = if item_end < end { item_end + 1 } else { end };
    }
}

/// Ranks how well `cand` (including inline `mod` nesting) matches module `segments` referenced
/// from `from_file`: `Some(3)` = exact module/crate match, `Some(2)` = crate-root match from crate
/// root, `Some(1)` = suffix match, `None` = no match.
fn candidate_match_rank(from_file: &Path, cand: &EnumLocation, segments: &[String]) -> Option<u8> {
    let cand_mods = cand.full_module_segments();
    module_match_rank(from_file, &cand.path, &cand_mods, segments)
}

fn file_match_rank(from_file: &Path, mod_path: &Path, segments: &[String]) -> Option<u8> {
    let cand_mods = file_module_segments(mod_path);
    module_match_rank(from_file, mod_path, &cand_mods, segments)
}

fn module_match_rank(
    from_file: &Path,
    cand_path: &Path,
    cand_mods: &[String],
    segments: &[String],
) -> Option<u8> {
    if segments.is_empty() {
        return None;
    }
    let from_mods = file_module_segments(from_file);
    let from_crate = crate_name_of(from_file);
    let cand_crate = crate_name_of(cand_path);
    let same_crate = from_crate.is_none() || cand_crate.is_none() || from_crate == cand_crate;

    match segments[0].as_str() {
        "crate" => {
            if !same_crate {
                return None;
            }
            let expected = &segments[1..];
            (cand_mods == expected).then_some(3)
        }
        "self" => {
            if !same_crate {
                return None;
            }
            let mut expected = from_mods;
            expected.extend(segments[1..].iter().cloned());
            (cand_mods == expected.as_slice()).then_some(3)
        }
        "super" => {
            if !same_crate {
                return None;
            }
            let mut expected = from_mods;
            let mut idx = 0usize;
            while idx < segments.len() && segments[idx] == "super" {
                expected.pop();
                idx += 1;
            }
            expected.extend(segments[idx..].iter().cloned());
            (cand_mods == expected.as_slice()).then_some(3)
        }
        first => {
            // 1. Exact relative match (e.g. inline `mod tag` or sibling submodule `tag.rs`).
            if same_crate {
                let mut rel = from_mods.clone();
                rel.extend(segments.iter().cloned());
                if cand_mods == rel.as_slice() {
                    return Some(3);
                }
                // 2. Crate-root bare module match only applies when `from_file` IS the crate root
                //    (Rust 2018+ does not resolve bare crate-root paths from nested submodules).
                if from_mods.is_empty() && cand_mods == segments {
                    return Some(2);
                }
            }
            // 3. Exact workspace crate match (`app_ui::Tone` -> `app-ui/src/lib.rs`, or
            //    `app_ui::tag::Tone` -> `app-ui/src/tag.rs`).
            if cand_crate.as_deref() == Some(first) && cand_mods == &segments[1..] {
                return Some(3);
            }
            None
        }
    }
}

/// Extracts the normalized Rust crate identifier from the directory directly preceding `src/`
/// (e.g. `packages/app-ui/src/tag.rs` -> `Some("app_ui")`, `src/tag.rs` -> `None`).
fn crate_name_of(path: &Path) -> Option<String> {
    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str(),
            _ => None,
        })
        .collect();
    let src_idx = comps.iter().rposition(|&c| c == "src")?;
    if src_idx == 0 {
        return None;
    }
    let dir = comps[src_idx - 1];
    if dir.is_empty() || dir == "." || dir == ".." {
        return None;
    }
    Some(dir.replace('-', "_"))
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

fn find_enums_in_lex(path: &Path, lex: &Lex<'_>, enum_name: &str) -> Vec<EnumLocation> {
    let mut out = Vec::new();
    let mut mods = Vec::new();
    scan_enums_range(path, lex, 0, lex.len(), enum_name, &mut mods, &mut out);
    out
}

fn scan_enums_range(
    path: &Path,
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    enum_name: &str,
    inline_mods: &mut Vec<String>,
    out: &mut Vec<EnumLocation>,
) {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "mod")
            && i + 2 < end
            && let Some(mod_name) = lex.ident(i + 1)
            && lex.is_punct(i + 2, b'{')
        {
            let close = lex.close(i + 2);
            inline_mods.push(mod_name.to_owned());
            scan_enums_range(path, lex, i + 3, close, enum_name, inline_mods, out);
            inline_mods.pop();
            i = close + 1;
            continue;
        }
        if i + 2 < end && lex.is_ident(i, "enum") && lex.is_ident(i + 1, enum_name) {
            let mut cur = i + 2;
            while cur < end && !lex.is_punct(cur, b'{') {
                if lex.is_punct(cur, b';') {
                    break;
                }
                cur = lex.step_over(cur);
            }
            if cur < end && lex.is_punct(cur, b'{') {
                let open = cur;
                let close = lex.close(open);
                out.push(parse_enum_location(path, lex, i, open, close, inline_mods));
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
}

fn parse_enum_location(
    path: &Path,
    lex: &Lex<'_>,
    enum_tok: usize,
    open: usize,
    close: usize,
    inline_mods: &[String],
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
        path: path.to_path_buf(),
        variants,
        inline_mods: inline_mods.to_vec(),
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
