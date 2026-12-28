//! Switching a selected call site to a new variant and propagating `use` / `pub use` imports
//! between the component definition file and the call-site file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{Lex, LexTables, SyntaxError};

use super::recipe_parse::ParsedAxis;
use crate::change::Change;
use crate::edit::{Edit, EditError, Input};
use crate::project::Project;
use crate::signature::params;
use crate::source::Source;

/// Reads the variant name passed for `prop_name` at the call site `use_offset`,
/// if any (e.g. `KpiCard(variant: KpiCardVariant::Compact)` -> `Some("Compact")`).
pub(crate) fn active_variant_at_call(
    use_text: &str,
    use_offset: usize,
    prop_name: &str,
    axis: &ParsedAxis,
) -> Option<String> {
    let tables = LexTables::tokenize(use_text).ok()?;
    let source = Source::new(tables.lex(use_text));
    let at = source
        .lex
        .tokens
        .binary_search_by_key(&use_offset, |t| t.start)
        .ok()?;
    let call = source.call(at).ok()?;
    let span = source.given(&call, prop_name, &[]).ok()??;
    let expr = span.slice(use_text).trim();
    let variant = expr.rsplit("::").next()?.trim();
    axis.arms
        .iter()
        .any(|a| a.key == variant)
        .then(|| variant.to_owned())
}

/// Plans edits to switch `(use_path, use_offset)` to pass `<prop_name>: <Enum>::<variant_name>`
/// and update `use` / `pub use` imports between `def_path` and `use_path`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_call_site_and_imports(
    project: &Project,
    def_path: &Path,
    comp_name: &str,
    prop_name: &str,
    enum_name: &str,
    variant_name: &str,
    use_path: &Path,
    use_offset: usize,
) -> Result<BTreeMap<PathBuf, Vec<Change>>, EditError> {
    let mut out: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
    let use_doc = project
        .document(use_path)
        .ok_or_else(|| EditError::MissingFile(use_path.to_path_buf()))?;
    let use_text = use_doc.text();
    let tables = LexTables::tokenize(use_text)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let source = Source::new(tables.lex(use_text));
    let at = source
        .lex
        .tokens
        .binary_search_by_key(&use_offset, |t| t.start)
        .map_err(|_| EditError::NoCode)?;
    let call = source.call(at)?;

    // Determine whether the call uses a module prefix (e.g. `metrics::KpiCard(...)` or
    // `metrics::KpiCard::new(...)`).
    let module_prefix = call_module_prefix(&call.path_segments, comp_name);
    let variant_expr = match &module_prefix {
        Some(prefix) => format!("{prefix}::{enum_name}::{variant_name}"),
        None => format!("{enum_name}::{variant_name}"),
    };

    // Required positional inputs of `comp_name` (for `Comp::new(...)`).
    let required: Vec<String> = project
        .document(def_path)
        .and_then(|d| {
            let off = crate::signature::component(d.text(), comp_name)?;
            Some(
                params(d.text(), off)?
                    .into_iter()
                    .filter(|p| !p.optional)
                    .map(|p| p.name)
                    .collect(),
            )
        })
        .unwrap_or_default();

    let edit = Edit::Set {
        input: Input::Named(prop_name.to_owned()),
        value: variant_expr,
    };
    let patch = use_doc.patch(use_offset, &required, &edit)?;
    if !patch.is_empty() {
        out.entry(use_path.to_path_buf())
            .or_default()
            .extend(patch.changes().iter().cloned());
    }

    // If call site is in a different file, ensure `<enum_name>` is imported alongside `<comp_name>`
    // in `use_path` (when called unqualified) AND re-exported alongside `<comp_name>` in intermediate
    // `pub use` files whose resolved module path actually targets `def_path` (or a re-exporter of it).
    if use_path != def_path {
        let mut exporting_modules: BTreeSet<Vec<String>> = BTreeSet::new();
        if let Some(def_mod) = module_path_of(def_path) {
            exporting_modules.insert(def_mod);
        }

        // Fixed-point propagation of `pub use` re-exports from `def_path` outward through the
        // module tree, ignoring unrelated `pub use external::Comp;`.
        let candidates: Vec<(PathBuf, String)> = project
            .documents()
            .filter(|(p, doc)| *p != def_path && *p != use_path && doc.text().contains(comp_name))
            .map(|(p, doc)| (p.clone(), doc.text().to_owned()))
            .collect();
        let mut updated_reexports: BTreeSet<PathBuf> = BTreeSet::new();
        loop {
            let mut progressed = false;
            for (path, text) in &candidates {
                if updated_reexports.contains(path) {
                    continue;
                }
                let Ok(re_tables) = LexTables::tokenize(text) else {
                    continue;
                };
                let re_lex = re_tables.lex(text);
                let cur_mod = module_path_of(path);
                let filter = |prefix: &[String]| {
                    matches_exporting_module(cur_mod.as_deref(), prefix, &exporting_modules)
                };
                if let Some(change) =
                    add_sibling_to_use(&re_lex, comp_name, enum_name, true, &filter)
                {
                    out.entry(path.clone()).or_default().push(change);
                    updated_reexports.insert(path.clone());
                    if let Some(m) = cur_mod {
                        if exporting_modules.insert(m) {
                            progressed = true;
                        }
                    }
                } else if file_reexports_from_module(&re_lex, comp_name, &filter)
                    && let Some(m) = cur_mod
                    && exporting_modules.insert(m)
                {
                    updated_reexports.insert(path.clone());
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }

        if module_prefix.is_none() {
            let use_mod = module_path_of(use_path);
            let filter = |prefix: &[String]| {
                matches_exporting_module(use_mod.as_deref(), prefix, &exporting_modules)
            };
            let change = add_sibling_to_use(&source.lex, comp_name, enum_name, false, &filter)
                .or_else(|| {
                    add_sibling_to_use(&source.lex, comp_name, enum_name, false, &|_| true)
                });
            if let Some(change) = change {
                out.entry(use_path.to_path_buf()).or_default().push(change);
            }
        }
    }

    Ok(out)
}

/// Derives a crate-relative module path from a Rust source path (e.g. `src/metrics/card.rs` ->
/// `["metrics", "card"]`, `src/metrics/mod.rs` -> `["metrics"]`, `src/lib.rs` -> `[]`).
fn module_path_of(path: &Path) -> Option<Vec<String>> {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(ToOwned::to_owned))
        .collect();
    let src_idx = comps.iter().rposition(|c| c == "src");
    let rel = match src_idx {
        Some(idx) => &comps[idx + 1..],
        None => &comps[..],
    };
    if rel.is_empty() {
        return None;
    }
    let mut segs: Vec<String> = rel[..rel.len() - 1].to_vec();
    let file = rel.last()?;
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    if !matches!(stem, "mod" | "lib" | "main") {
        segs.push(stem.to_owned());
    }
    Some(segs)
}

/// Resolves a `use` prefix (e.g. `["super", "metrics", "card"]`, `["crate", "metrics"]`,
/// `["card"]`) relative to `current_mod` and checks whether it targets any module in `exporting`.
fn matches_exporting_module(
    current_mod: Option<&[String]>,
    use_prefix: &[String],
    exporting: &BTreeSet<Vec<String>>,
) -> bool {
    if exporting.is_empty() || use_prefix.is_empty() {
        return true;
    }
    let Some(cur) = current_mod else {
        return true;
    };
    let resolved = resolve_use_prefix(cur, use_prefix);
    if let Some(ref r) = resolved
        && exporting.contains(r)
    {
        return true;
    }
    // Also check if `use_prefix` starts from crate root (Rust 2018 edition absolute path or
    // crate-name path like `my_crate::metrics::card`).
    if use_prefix.len() >= 2 && exporting.contains(&use_prefix[1..].to_vec()) {
        return true;
    }
    false
}

fn resolve_use_prefix(cur: &[String], prefix: &[String]) -> Option<Vec<String>> {
    let mut segs: Vec<String> = match prefix.first().map(String::as_str) {
        Some("crate") => Vec::new(),
        Some("self") => cur.to_vec(),
        Some("super") => cur.to_vec(),
        Some(_) => cur.to_vec(),
        None => return Some(cur.to_vec()),
    };
    let mut idx = 0usize;
    if matches!(prefix.first().map(String::as_str), Some("crate" | "self")) {
        idx = 1;
    }
    while idx < prefix.len() && prefix[idx] == "super" {
        segs.pop()?;
        idx += 1;
    }
    for seg in &prefix[idx..] {
        if seg == "self" {
            continue;
        }
        segs.push(seg.clone());
    }
    Some(segs)
}

fn file_reexports_from_module(
    lex: &Lex<'_>,
    comp_name: &str,
    prefix_matches: &dyn Fn(&[String]) -> bool,
) -> bool {
    let mut i = 0usize;
    while i < lex.len() {
        let mut is_pub = false;
        let item_start = i;
        if lex.is_ident(i, "pub") {
            is_pub = true;
            i += 1;
            if i < lex.len() && lex.is_punct(i, b'(') {
                i = lex.close(i) + 1;
            }
        }
        if i < lex.len() && lex.is_ident(i, "use") {
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if is_pub
                && semi < lex.len()
                && find_leaf_in_use_tree(lex, i + 1, semi, comp_name, prefix_matches).is_some()
            {
                return true;
            }
            i = semi + 1;
            continue;
        }
        if item_start == i {
            if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
                i = lex.close(i) + 1;
            } else {
                i += 1;
            }
        }
    }
    false
}

fn call_module_prefix(segments: &[String], comp_name: &str) -> Option<String> {
    let comp_pos = segments.iter().rposition(|s| s == comp_name)?;
    if comp_pos == 0 {
        None
    } else {
        Some(segments[..comp_pos].join("::"))
    }
}

/// Finds a `use` (or `pub use` when `only_pub` is true) item in `lex` that imports `comp_name`
/// from a module matching `prefix_matches` without already importing `enum_name`, and returns a
/// byte-exact [`Change`] adding `enum_name` alongside `comp_name`.
fn add_sibling_to_use(
    lex: &Lex<'_>,
    comp_name: &str,
    enum_name: &str,
    only_pub: bool,
    prefix_matches: &dyn Fn(&[String]) -> bool,
) -> Option<Change> {
    if file_already_imports(lex, enum_name, only_pub) {
        return None;
    }
    let mut i = 0usize;
    while i < lex.len() {
        let mut is_pub = false;
        let item_start = i;
        if lex.is_ident(i, "pub") {
            is_pub = true;
            i += 1;
            if i < lex.len() && lex.is_punct(i, b'(') {
                i = lex.close(i) + 1;
            }
        }
        if i < lex.len() && lex.is_ident(i, "use") {
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi < lex.len()
                && (!only_pub || is_pub)
                && let Some(change) =
                    insert_into_use_tree(lex, i + 1, semi, comp_name, enum_name, prefix_matches)
            {
                return Some(change);
            }
            i = semi + 1;
            continue;
        }
        if item_start == i {
            if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
                i = lex.close(i) + 1;
            } else {
                i += 1;
            }
        }
    }
    None
}

fn file_already_imports(lex: &Lex<'_>, ident: &str, only_pub: bool) -> bool {
    let mut i = 0usize;
    while i < lex.len() {
        let mut is_pub = false;
        let item_start = i;
        if lex.is_ident(i, "pub") {
            is_pub = true;
            i += 1;
            if i < lex.len() && lex.is_punct(i, b'(') {
                i = lex.close(i) + 1;
            }
        }
        if i < lex.len() && lex.is_ident(i, "use") {
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if (!only_pub || is_pub) && (i + 1..semi).any(|t| lex.is_ident(t, ident)) {
                return true;
            }
            i = semi + 1;
            continue;
        }
        if item_start == i {
            if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
                i = lex.close(i) + 1;
            } else {
                i += 1;
            }
        }
    }
    false
}

struct UseLeafMatch {
    tok: usize,
    leaf_end_tok: usize,
    in_direct_group: bool,
}

fn find_leaf_in_use_tree(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    comp_name: &str,
    prefix_matches: &dyn Fn(&[String]) -> bool,
) -> Option<UseLeafMatch> {
    let mut prefix_stack: Vec<Vec<String>> = vec![Vec::new()];
    let mut cur_segs: Vec<String> = Vec::new();
    let mut in_group_depth = 0usize;
    let mut i = start;

    while i < end {
        if lex.is_punct(i, b'{') {
            let mut combined = prefix_stack.last().cloned().unwrap_or_default();
            combined.extend(cur_segs.drain(..));
            prefix_stack.push(combined);
            in_group_depth += 1;
            i += 1;
            continue;
        }
        if lex.is_punct(i, b'}') {
            prefix_stack.pop();
            in_group_depth = in_group_depth.saturating_sub(1);
            cur_segs.clear();
            i += 1;
            continue;
        }
        if lex.is_punct(i, b',') {
            cur_segs.clear();
            i += 1;
            continue;
        }
        if let Some(id) = lex.ident(i) {
            let is_path_prefix =
                i + 2 < end && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b':');
            if is_path_prefix {
                cur_segs.push(id.to_owned());
                i += 3;
                continue;
            }
            let leaf_end_tok =
                if i + 2 < end && lex.is_ident(i + 1, "as") && lex.ident(i + 2).is_some() {
                    i + 2
                } else {
                    i
                };
            if id == comp_name {
                let mut full_prefix = prefix_stack.last().cloned().unwrap_or_default();
                full_prefix.extend(cur_segs.iter().cloned());
                if prefix_matches(&full_prefix) {
                    let in_direct_group = in_group_depth > 0 && cur_segs.is_empty();
                    return Some(UseLeafMatch {
                        tok: i,
                        leaf_end_tok,
                        in_direct_group,
                    });
                }
            }
            cur_segs.clear();
            i = leaf_end_tok + 1;
            continue;
        }
        i += 1;
    }
    None
}

/// Inserts `enum_name` alongside `comp_name` inside a `use` tree `start..end`.
fn insert_into_use_tree(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    comp_name: &str,
    enum_name: &str,
    prefix_matches: &dyn Fn(&[String]) -> bool,
) -> Option<Change> {
    let m = find_leaf_in_use_tree(lex, start, end, comp_name, prefix_matches)?;
    if m.in_direct_group {
        let pos = lex.tokens[m.leaf_end_tok].end;
        Some(Change::new(pos..pos, format!(", {enum_name}")))
    } else {
        let leaf_start = lex.tokens[m.tok].start;
        let leaf_end = lex.tokens[m.leaf_end_tok].end;
        let leaf_text = &lex.src[leaf_start..leaf_end];
        Some(Change::new(
            leaf_start..leaf_end,
            format!("{{{leaf_text}, {enum_name}}}"),
        ))
    }
}
