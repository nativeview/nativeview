//! Switching a selected call site to a new variant and propagating `use` / `pub use` imports
//! between the component definition file and the call-site file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{Lex, LexTables, SyntaxError};

use super::recipe_parse::ParsedRecipe;
use crate::change::Change;
use crate::edit::{Edit, EditError, Input};
use crate::project::Project;
use crate::signature::params;
use crate::source::Source;

/// Reads the variant name passed for `recipe`'s primary enum axis at the call site `use_offset`,
/// if any (e.g. `KpiCard(variant: KpiCardVariant::Compact)` -> `Some("Compact")`).
pub(crate) fn active_variant_at_call(
    use_text: &str,
    use_offset: usize,
    recipe: &ParsedRecipe,
) -> Option<String> {
    let tables = LexTables::tokenize(use_text).ok()?;
    let source = Source::new(tables.lex(use_text));
    let at = source.lex.tokens.binary_search_by_key(&use_offset, |t| t.start).ok()?;
    let call = source.call(at).ok()?;
    let axis = recipe.variants_section.as_ref().and_then(|vs| {
        vs.axes
            .iter()
            .find(|a| !a.is_bool && a.name == "variant")
            .or_else(|| vs.axes.iter().find(|a| !a.is_bool && a.name == "look"))
            .or_else(|| vs.axes.iter().find(|a| !a.is_bool))
    })?;
    let span = source.given(&call, &axis.name, &[]).ok()??;
    let expr = span.slice(use_text).trim();
    let variant = expr.rsplit("::").next()?.trim();
    axis.arms.iter().any(|a| a.key == variant).then(|| variant.to_owned())
}

/// Plans edits to switch `(use_path, use_offset)` to pass `<axis>: <Enum>::<variant_name>` and
/// update `use` / `pub use` imports between `def_path` and `use_path`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_call_site_and_imports(
    project: &Project,
    def_path: &Path,
    comp_name: &str,
    axis: &str,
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
    let tables =
        LexTables::tokenize(use_text).map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let source = Source::new(tables.lex(use_text));
    let at = source.lex.tokens.binary_search_by_key(&use_offset, |t| t.start).map_err(|_| EditError::NoCode)?;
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
            Some(params(d.text(), off)?.into_iter().filter(|p| !p.optional).map(|p| p.name).collect())
        })
        .unwrap_or_default();

    let edit = Edit::Set { input: Input::Named(axis.to_owned()), value: variant_expr };
    let patch = use_doc.patch(use_offset, &required, &edit)?;
    if !patch.is_empty() {
        out.entry(use_path.to_path_buf()).or_default().extend(patch.changes().iter().cloned());
    }

    // If call site is in a different file, ensure `<enum_name>` is imported alongside `<comp_name>`
    // in `use_path` (when called unqualified) AND re-exported alongside `<comp_name>` in any
    // intermediate `pub use` files in `project`.
    if use_path != def_path {
        if module_prefix.is_none()
            && let Some(change) = add_sibling_to_use(&source.lex, comp_name, enum_name, false)
        {
            out.entry(use_path.to_path_buf()).or_default().push(change);
        }
        // Propagate through any `pub use ... <comp_name>` re-exports in tracked files.
        for (path, doc) in project.documents() {
            if path == def_path || path == use_path {
                continue;
            }
            if !doc.text().contains(comp_name) {
                continue;
            }
            let Ok(re_tables) = LexTables::tokenize(doc.text()) else { continue };
            let re_lex = re_tables.lex(doc.text());
            if let Some(change) = add_sibling_to_use(&re_lex, comp_name, enum_name, true) {
                out.entry(path.clone()).or_default().push(change);
            }
        }
    }

    Ok(out)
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
/// without already importing `enum_name`, and returns a byte-exact [`Change`] adding `enum_name`
/// alongside `comp_name`.
fn add_sibling_to_use(
    lex: &Lex<'_>,
    comp_name: &str,
    enum_name: &str,
    only_pub: bool,
) -> Option<Change> {
    // If `enum_name` is already imported in a `use` statement in this file, nothing to add.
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
                && let Some(change) = insert_into_use_tree(lex, i + 1, semi, comp_name, enum_name)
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

/// Inserts `enum_name` alongside `comp_name` inside a `use` tree `start..end`.
/// Handles:
/// - `use a::b::Comp;` -> `use a::b::{Comp, CompVariant};`
/// - `use a::b::Comp as Alias;` -> `use a::b::{Comp as Alias, CompVariant};`
/// - `use a::b::{Comp, Other};` -> `use a::b::{Comp, CompVariant, Other};`
/// - Nested groups `use a::{b::{Comp}};` -> `use a::{b::{Comp, CompVariant}};`
fn insert_into_use_tree(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    comp_name: &str,
    enum_name: &str,
) -> Option<Change> {
    // Walk tokens in `start..end`, tracking whether `comp_name` sits directly inside a `{ ... }`
    // group or at the leaf of a path without braces.
    let mut brace_stack: Vec<usize> = Vec::new();
    let mut i = start;
    while i < end {
        if lex.is_punct(i, b'{') {
            brace_stack.push(i);
            i += 1;
            continue;
        }
        if lex.is_punct(i, b'}') {
            brace_stack.pop();
            i += 1;
            continue;
        }
        if lex.is_ident(i, comp_name) {
            // Skip module-path segments (`comp_name::...`), only match the imported item leaf.
            let is_path_prefix = i + 2 < end && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b':');
            if is_path_prefix {
                i += 1;
                continue;
            }
            // Optional `as Alias`.
            let leaf_end_tok = if i + 2 < end && lex.is_ident(i + 1, "as") && lex.ident(i + 2).is_some() {
                i + 2
            } else {
                i
            };
            // Check if this leaf is directly inside `{ ... }` (not preceded by `sub::` inside the brace).
            let preceded_by_colon = i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
            let in_direct_group = brace_stack.last().is_some() && !preceded_by_colon;
            if in_direct_group {
                let pos = lex.tokens[leaf_end_tok].end;
                return Some(Change::new(pos..pos, format!(", {enum_name}")));
            } else {
                let leaf_start = lex.tokens[i].start;
                let leaf_end = lex.tokens[leaf_end_tok].end;
                let leaf_text = &lex.src[leaf_start..leaf_end];
                return Some(Change::new(leaf_start..leaf_end, format!("{{{leaf_text}, {enum_name}}}")));
            }
        }
        i += 1;
    }
    None
}
