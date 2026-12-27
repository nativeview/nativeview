//! Tracked Rust module path indexing (files + recursive inline `mod` blocks), `use` / `pub use`
//! import-tree extraction, and module path matching.

use std::path::{Component, Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex};

/// One Rust module scope inside a tracked file (top-level or inline `mod name { ... }`).
pub(crate) struct TrackedModule {
    pub(crate) path: PathBuf,
    pub(crate) crate_name: Option<String>,
    pub(crate) mods: Vec<String>,
    pub(crate) is_inline: bool,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Collects the top-level module and every nested inline `mod name { ... }` in `lex`.
pub(crate) fn collect_tracked_modules(
    path: &Path,
    crate_name: Option<String>,
    lex: &Lex<'_>,
    out: &mut Vec<TrackedModule>,
) {
    let mut mods = file_module_segments(path);
    out.push(TrackedModule {
        path: path.to_path_buf(),
        crate_name: crate_name.clone(),
        mods: mods.clone(),
        is_inline: false,
        start: 0,
        end: lex.len(),
    });
    scan_inline_modules(path, &crate_name, lex, 0, lex.len(), &mut mods, out);
}

fn scan_inline_modules(
    path: &Path,
    crate_name: &Option<String>,
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    mods: &mut Vec<String>,
    out: &mut Vec<TrackedModule>,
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
            mods.push(mod_name.to_owned());
            out.push(TrackedModule {
                path: path.to_path_buf(),
                crate_name: crate_name.clone(),
                mods: mods.clone(),
                is_inline: true,
                start: i + 3,
                end: close,
            });
            scan_inline_modules(path, crate_name, lex, i + 3, close, mods, out);
            mods.pop();
            i = close + 1;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
}

/// Resolves an explicit qualifier (`tag::Tone` -> `["tag"]`) by checking whether its leading
/// segment was imported via `use` (e.g. `use crate::ui::tag;` or `use crate::ui::tag as t;`).
pub(crate) fn resolve_qualifier_paths(lex: &Lex<'_>, qualifier: &[&str]) -> Vec<Vec<String>> {
    let Some(&first) = qualifier.first() else {
        return Vec::new();
    };
    let rest = &qualifier[1..];
    if matches!(first, "crate" | "self" | "super") {
        return vec![qualifier.iter().map(|s| (*s).to_owned()).collect()];
    }
    let (named, globs) = find_imported_module_paths(lex, 0, lex.len(), first, false);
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

/// Returns named import module paths if any `use` directly inside `[start..end)` names
/// `item_name`, otherwise falls back to glob import module paths.
pub(crate) fn resolve_imported_paths(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    item_name: &str,
    pub_only: bool,
) -> Vec<Vec<String>> {
    let (named, globs) = find_imported_module_paths(lex, start, end, item_name, pub_only);
    if !named.is_empty() {
        named.into_iter().map(|(prefix, _)| prefix).collect()
    } else {
        globs
    }
}

/// Returns named import `(module_prefix, original_ident)` pairs and glob import module prefixes
/// directly inside `[start..end)`.
pub(crate) fn find_imported_module_paths(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    item_name: &str,
    pub_only: bool,
) -> (Vec<(Vec<String>, String)>, Vec<Vec<String>>) {
    let mut named = Vec::new();
    let mut globs = Vec::new();
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "use") {
            let is_pub = is_pub_before(lex, start, i);
            let mut semi = i + 1;
            while semi < end && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi < end && (!pub_only || is_pub) {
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

fn is_pub_before(lex: &Lex<'_>, bound: usize, use_tok: usize) -> bool {
    if use_tok <= bound {
        return false;
    }
    if lex.is_ident(use_tok - 1, "pub") {
        return true;
    }
    if lex.is_punct(use_tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = use_tok - 1;
        while cur > bound {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 {
                        return cur > bound && lex.is_ident(cur - 1, "pub");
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

/// Matches `segments` referenced from `(from_crate, from_mods)` against `(cand_crate, cand_mods)`.
pub(crate) fn module_match_rank(
    from_crate: Option<&str>,
    from_mods: &[String],
    cand_crate: Option<&str>,
    cand_mods: &[String],
    segments: &[String],
) -> Option<u8> {
    if segments.is_empty() {
        return None;
    }
    let same_crate = from_crate.is_none() || cand_crate.is_none() || from_crate == cand_crate;

    match segments[0].as_str() {
        "crate" => same_crate.then(|| cand_mods == &segments[1..]).filter(|&ok| ok).map(|_| 3),
        "self" => {
            if !same_crate {
                return None;
            }
            let mut expected = from_mods.to_vec();
            expected.extend(segments[1..].iter().cloned());
            (cand_mods == expected.as_slice()).then_some(3)
        }
        "super" => {
            if !same_crate {
                return None;
            }
            let mut expected = from_mods.to_vec();
            let mut idx = 0usize;
            while idx < segments.len() && segments[idx] == "super" {
                expected.pop();
                idx += 1;
            }
            expected.extend(segments[idx..].iter().cloned());
            (cand_mods == expected.as_slice()).then_some(3)
        }
        first => {
            if same_crate {
                let mut rel = from_mods.to_vec();
                rel.extend(segments.iter().cloned());
                if cand_mods == rel.as_slice() {
                    return Some(3);
                }
                if from_mods.is_empty() && cand_mods == segments {
                    return Some(2);
                }
            }
            if cand_crate == Some(first) && cand_mods == &segments[1..] {
                return Some(3);
            }
            None
        }
    }
}

/// Collects every `use` (or `pub use` when `pub_only` is `true`) item directly inside
/// `[start..end)` returning:
/// - `named`: `(module_prefix, original_ident, local_alias)` tuples
/// - `globs`: `module_prefix` lists from `use foo::bar::*;`
pub(crate) fn collect_all_use_imports(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    pub_only: bool,
) -> (Vec<(Vec<String>, String, String)>, Vec<Vec<String>>) {
    let mut named = Vec::new();
    let mut globs = Vec::new();
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "use") {
            let is_pub = is_pub_before(lex, start, i);
            let mut semi = i + 1;
            while semi < end && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi < end && (!pub_only || is_pub) {
                collect_all_use_tree(lex, i + 1, semi, &mut Vec::new(), &mut named, &mut globs);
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

fn collect_all_use_tree(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    prefix: &mut Vec<String>,
    named: &mut Vec<(Vec<String>, String, String)>,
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
                collect_all_use_tree(lex, k + 1, close, prefix, named, globs);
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
                let local = if k + 2 < item_end && lex.is_ident(k + 1, "as") {
                    lex.ident(k + 2).unwrap_or(id)
                } else {
                    id
                };
                if !prefix.is_empty() {
                    named.push((prefix.clone(), id.to_owned(), local.to_owned()));
                }
                break;
            }
            k += 1;
        }
        prefix.truncate(saved_len);
        cur = if item_end < end { item_end + 1 } else { end };
    }
}

/// Extracts the normalized Rust crate identifier from the directory directly preceding `src/`.
pub(crate) fn crate_name_of(path: &Path) -> Option<String> {
    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str(),
            _ => None,
        })
        .collect();
    let src_idx = comps.iter().rposition(|&c| c == "src")?;
    let dir = (src_idx > 0).then(|| comps[src_idx - 1])?;
    (!dir.is_empty() && dir != "." && dir != "..").then(|| dir.replace('-', "_"))
}

/// Extracts crate-relative module segments for a `.rs` path (`src/ui/tag.rs` -> `["ui", "tag"]`).
pub(crate) fn file_module_segments(path: &Path) -> Vec<String> {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str().map(str::to_owned),
            _ => None,
        })
        .collect();
    let start = comps.iter().rposition(|c| c == "src").map_or(0, |idx| idx + 1);
    let mut segs = comps[start..].to_vec();
    if let Some(last) = segs.last_mut()
        && let Some(stem) = last.strip_suffix(".rs")
    {
        *last = stem.to_owned();
    }
    if matches!(segs.last().map(String::as_str), Some("lib" | "main" | "mod")) {
        segs.pop();
    }
    segs
}
