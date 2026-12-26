//! Module-identity-aware call site discovery across `view!` elements and Rust `::new` /
//! `::builder` calls, following `pub use` re-exports, local `use` statements inside functions and
//! inline `mod` blocks, aliased imports, same-file inline `mod` boundaries, and nested calls.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables, ViewArg};

use super::super::component::find_all_components;
use super::super::mod_paths::{
    collect_all_use_imports, collect_tracked_modules, crate_name_of, file_module_segments,
    module_match_rank, TrackedModule,
};
use crate::change::display_position;
use crate::project::Project;
use crate::source::Source;

/// One call site invoking a `#[component]` across the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentUseSummary {
    /// Source file path of the call site.
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// 1-based display-width column.
    pub col: u32,
    /// Passed `(prop_name_or_index, expression)` arguments.
    pub args: Vec<(String, String)>,
}

/// One module path + exported item name that resolves to the target component (either its
/// defining module or any `pub use` re-export chain up to 4 hops).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExportedTarget {
    crate_name: Option<String>,
    mods: Vec<String>,
    export_name: String,
}

struct DefIdentity {
    path: PathBuf,
    mods: Vec<String>,
    exports: Vec<ExportedTarget>,
    name_is_unique_in_project: bool,
}

impl DefIdentity {
    fn matches_path(
        &self,
        from_crate: Option<&str>,
        from_mods: &[String],
        prefix: &[String],
        item_name: &str,
    ) -> bool {
        self.exports.iter().any(|exp| {
            exp.export_name == item_name
                && module_match_rank(
                    from_crate,
                    from_mods,
                    exp.crate_name.as_deref(),
                    &exp.mods,
                    prefix,
                )
                .is_some()
        })
    }

    fn matches_glob(&self, from_crate: Option<&str>, from_mods: &[String], prefix: &[String]) -> Vec<String> {
        let mut names = Vec::new();
        for exp in &self.exports {
            if module_match_rank(
                from_crate,
                from_mods,
                exp.crate_name.as_deref(),
                &exp.mods,
                prefix,
            )
            .is_some()
                && !names.contains(&exp.export_name)
            {
                names.push(exp.export_name.clone());
            }
        }
        names
    }
}

fn build_def_identity(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    def_offset: usize,
    comp_name: &str,
) -> DefIdentity {
    let def_crate = crate_name_of(def_path);
    let mut def_file_mods = Vec::new();
    collect_tracked_modules(def_path, def_crate.clone(), def_lex, &mut def_file_mods);
    let def_mods = enclosing_module(&def_file_mods, def_lex, def_offset)
        .map(|m| m.mods.clone())
        .unwrap_or_else(|| file_module_segments(def_path));

    let mut def_count = 0usize;
    let mut all_modules: Vec<TrackedModule> = Vec::new();
    for (path, doc) in project.documents() {
        let Ok(tables) = LexTables::tokenize(doc.text()) else {
            continue;
        };
        let lex = tables.lex(doc.text());
        if doc.text().contains(comp_name) {
            def_count += find_all_components(&lex)
                .into_iter()
                .filter(|c| c.name == comp_name)
                .count();
        }
        collect_tracked_modules(path, crate_name_of(path), &lex, &mut all_modules);
    }

    // Bounded fixed-point expansion of `pub use` re-exports across all tracked modules (files +
    // inline `mod` blocks) so `use crate::ui::Card;` and `crate::ui::Card(...)` through `pub use`
    // (including renamed `pub use inner::Card as UiCard;` and `pub use inner::*;`) resolve cleanly.
    let mut exports = vec![ExportedTarget {
        crate_name: def_crate,
        mods: def_mods.clone(),
        export_name: comp_name.to_owned(),
    }];

    for _round in 0..4 {
        let mut added = false;
        for tm in &all_modules {
            let Some(doc) = project.document(&tm.path) else {
                continue;
            };
            if !doc.text().contains("use") {
                continue;
            }
            let Ok(tables) = LexTables::tokenize(doc.text()) else {
                continue;
            };
            let lex = tables.lex(doc.text());
            let (pub_named, pub_globs) = collect_all_use_imports(&lex, tm.start, tm.end, true);
            for (prefix, orig, local) in &pub_named {
                let matches = exports.iter().any(|exp| {
                    exp.export_name == *orig
                        && module_match_rank(
                            tm.crate_name.as_deref(),
                            &tm.mods,
                            exp.crate_name.as_deref(),
                            &exp.mods,
                            prefix,
                        )
                        .is_some()
                });
                if matches {
                    let next = ExportedTarget {
                        crate_name: tm.crate_name.clone(),
                        mods: tm.mods.clone(),
                        export_name: local.clone(),
                    };
                    if !exports.contains(&next) {
                        exports.push(next);
                        added = true;
                    }
                }
            }
            for glob_prefix in &pub_globs {
                let matching_names: Vec<String> = exports
                    .iter()
                    .filter(|exp| {
                        module_match_rank(
                            tm.crate_name.as_deref(),
                            &tm.mods,
                            exp.crate_name.as_deref(),
                            &exp.mods,
                            glob_prefix,
                        )
                        .is_some()
                    })
                    .map(|exp| exp.export_name.clone())
                    .collect();
                for name in matching_names {
                    let next = ExportedTarget {
                        crate_name: tm.crate_name.clone(),
                        mods: tm.mods.clone(),
                        export_name: name,
                    };
                    if !exports.contains(&next) {
                        exports.push(next);
                        added = true;
                    }
                }
            }
        }
        if !added {
            break;
        }
    }

    DefIdentity {
        path: def_path.to_path_buf(),
        mods: def_mods,
        exports,
        name_is_unique_in_project: def_count <= 1,
    }
}

fn enclosing_module<'a>(
    modules: &'a [TrackedModule],
    lex: &Lex<'_>,
    byte_offset: usize,
) -> Option<&'a TrackedModule> {
    modules
        .iter()
        .filter(|m| {
            let start_byte = lex.tokens.get(m.start).map_or(0, |t| t.start);
            let end_byte = lex
                .tokens
                .get(m.end.saturating_sub(1))
                .map_or(lex.src.len(), |t| t.end);
            byte_offset >= start_byte && byte_offset <= end_byte
        })
        .max_by_key(|m| m.mods.len())
}

/// Precomputed per-file module boundaries & locally defined component names per inline module.
struct FileContext {
    path: PathBuf,
    modules: Vec<TrackedModule>,
    /// Component names defined directly inside each module index of `modules`.
    local_comp_names: Vec<BTreeSet<String>>,
}

fn build_file_context(path: &Path, lex: &Lex<'_>) -> FileContext {
    let mut modules = Vec::new();
    collect_tracked_modules(path, crate_name_of(path), lex, &mut modules);
    let mut local_comp_names = vec![BTreeSet::new(); modules.len()];
    for comp in find_all_components(lex) {
        if let Some((idx, _)) = modules
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let s = lex.tokens.get(m.start).map_or(0, |t| t.start);
                let e = lex
                    .tokens
                    .get(m.end.saturating_sub(1))
                    .map_or(lex.src.len(), |t| t.end);
                comp.name_span.start >= s && comp.name_span.start <= e
            })
            .max_by_key(|(_, m)| m.mods.len())
        {
            local_comp_names[idx].insert(comp.name);
        }
    }
    FileContext {
        path: path.to_path_buf(),
        modules,
        local_comp_names,
    }
}

/// Effective lexical scope at one call-site byte offset: its enclosing module (file root or
/// innermost inline `mod`) plus any enclosing function/block `use` statements inside that module.
struct SiteScope {
    from_crate: Option<String>,
    from_mods: Vec<String>,
    /// Named imports in scope (`local_ident -> (module_prefix, original_ident)`), inner overrides outer.
    named_by_local: BTreeMap<String, (Vec<String>, String)>,
    globs: Vec<Vec<String>>,
    /// Unqualified names that resolve to `def` at this exact site.
    unqualified_targets: BTreeSet<String>,
}

fn resolve_site_scope(
    fctx: &FileContext,
    lex: &Lex<'_>,
    byte_offset: usize,
    comp_name: &str,
    def: &DefIdentity,
) -> SiteScope {
    let mod_idx = fctx
        .modules
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            let s = lex.tokens.get(m.start).map_or(0, |t| t.start);
            let e = lex
                .tokens
                .get(m.end.saturating_sub(1))
                .map_or(lex.src.len(), |t| t.end);
            byte_offset >= s && byte_offset <= e
        })
        .max_by_key(|(_, m)| m.mods.len())
        .map(|(i, _)| i)
        .unwrap_or(0);

    let tm = &fctx.modules[mod_idx];
    let from_crate = tm.crate_name.clone();
    let from_mods = tm.mods.clone();

    // Collect `use` items from the enclosing module first, then each nested non-`mod` brace block
    // containing `byte_offset` (outermost to innermost so inner local `use` shadows outer `use`).
    let mut blocks: Vec<(usize, usize)> = vec![(tm.start, tm.end)];
    collect_enclosing_brace_blocks(lex, tm.start, tm.end, byte_offset, &mut blocks);

    let mut named_by_local: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
    let mut globs: Vec<Vec<String>> = Vec::new();
    for (s, e) in blocks {
        let (named, g) = collect_all_use_imports(lex, s, e, false);
        for (prefix, orig, local) in named {
            named_by_local.insert(local, (prefix, orig));
        }
        globs.extend(g);
    }

    let mut unqualified_targets = BTreeSet::new();
    let mut comp_name_shadowed_by_import = false;
    for (local, (prefix, orig)) in &named_by_local {
        if def.matches_path(from_crate.as_deref(), &from_mods, prefix, orig) {
            unqualified_targets.insert(local.clone());
        } else if local == comp_name {
            comp_name_shadowed_by_import = true;
        }
    }

    for g in &globs {
        for exported in def.matches_glob(from_crate.as_deref(), &from_mods, g) {
            if !named_by_local.contains_key(&exported) {
                unqualified_targets.insert(exported);
            }
        }
        if g.iter().all(|s| s == "super") && from_mods.len() >= g.len() {
            let parent_mods = &from_mods[..from_mods.len() - g.len()];
            if let Some(ptm) = fctx.modules.iter().find(|m| m.mods.as_slice() == parent_mods) {
                let (p_named, _) = collect_all_use_imports(lex, ptm.start, ptm.end, false);
                for (prefix, orig, local) in p_named {
                    if def.matches_path(ptm.crate_name.as_deref(), &ptm.mods, &prefix, &orig)
                        && !named_by_local.contains_key(&local)
                    {
                        unqualified_targets.insert(local);
                    }
                }
            }
        }
    }

    let in_def_module = fctx.path == def.path && from_mods == def.mods;
    let defines_other_local = !in_def_module && fctx.local_comp_names[mod_idx].contains(comp_name);
    let has_unmatched_glob = globs
        .iter()
        .any(|g| def.matches_glob(from_crate.as_deref(), &from_mods, g).is_empty());

    if !comp_name_shadowed_by_import
        && !defines_other_local
        && (in_def_module || (def.name_is_unique_in_project && !has_unmatched_glob))
    {
        unqualified_targets.insert(comp_name.to_owned());
    }

    SiteScope {
        from_crate,
        from_mods,
        named_by_local,
        globs,
        unqualified_targets,
    }
}

fn collect_enclosing_brace_blocks(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    byte_offset: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        // Inline `mod name { ... }` starts a new module scope (already selected as `tm`), so skip.
        if lex.is_ident(i, "mod")
            && i + 2 < end
            && lex.ident(i + 1).is_some()
            && lex.is_punct(i + 2, b'{')
        {
            i = lex.close(i + 2) + 1;
            continue;
        }
        if lex.is_punct(i, b'{') {
            let close = lex.close(i);
            let open_byte = lex.tokens[i].start;
            let close_byte = lex.tokens.get(close).map_or(lex.src.len(), |t| t.end);
            if byte_offset > open_byte && byte_offset < close_byte {
                out.push((i + 1, close));
                collect_enclosing_brace_blocks(lex, i + 1, close, byte_offset, out);
                return;
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
}

fn qualified_call_matches_def(
    scope: &SiteScope,
    def: &DefIdentity,
    qualifier: &[&str],
    item_name: &str,
) -> bool {
    let Some(&first) = qualifier.first() else {
        return false;
    };
    let rest = &qualifier[1..];
    let mut candidates: Vec<Vec<String>> = Vec::new();
    if matches!(first, "crate" | "self" | "super") {
        candidates.push(qualifier.iter().map(|s| (*s).to_owned()).collect());
    } else if let Some((prefix, orig)) = scope.named_by_local.get(first) {
        let mut full = prefix.clone();
        full.push(orig.clone());
        full.extend(rest.iter().map(|s| (*s).to_owned()));
        candidates.push(full);
    } else {
        candidates.push(qualifier.iter().map(|s| (*s).to_owned()).collect());
        for g in &scope.globs {
            let mut full = g.clone();
            full.extend(qualifier.iter().map(|s| (*s).to_owned()));
            candidates.push(full);
        }
    }
    candidates.iter().any(|segs| {
        def.matches_path(
            scope.from_crate.as_deref(),
            &scope.from_mods,
            segs,
            item_name,
        )
    })
}

pub(super) fn collect_component_uses(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    def_offset: usize,
    comp_name: &str,
    required_names: &[String],
) -> Vec<ComponentUseSummary> {
    let def = build_def_identity(project, def_path, def_lex, def_offset, comp_name);
    let candidate_export_names: Vec<&str> =
        def.exports.iter().map(|e| e.export_name.as_str()).collect();
    let mut uses = Vec::new();
    for (path, doc) in project.documents() {
        let src = doc.text();
        if !candidate_export_names.iter().any(|n| src.contains(n)) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(src) else {
            continue;
        };
        let source = Source::new(tables.lex(src));
        let fctx = build_file_context(path, &source.lex);
        let mut seen_offsets: BTreeSet<usize> = BTreeSet::new();

        for el in &source.elements {
            let off = el.tag_span.start;
            let scope = resolve_site_scope(&fctx, &source.lex, off, comp_name, &def);
            let matched = if el.path_segments.len() > 1 {
                let tag = el.tag_name();
                let qual: Vec<&str> = el.path_segments[..el.path_segments.len() - 1]
                    .iter()
                    .map(String::as_str)
                    .collect();
                qualified_call_matches_def(&scope, &def, &qual, tag)
            } else {
                scope.unqualified_targets.contains(el.tag_name())
            };
            if !matched || !seen_offsets.insert(off) {
                continue;
            }
            let (line, col) = display_position(src, off);
            let mut args = Vec::new();
            let mut pos_idx = 0usize;
            if let Some(ref el_args) = el.args {
                for arg in el_args {
                    match arg {
                        ViewArg::Named { name, value, .. } => {
                            args.push((
                                name.trim().to_owned(),
                                value.span.slice(src).trim().to_owned(),
                            ));
                        }
                        ViewArg::Positional { value, .. } => {
                            let label = required_names
                                .get(pos_idx)
                                .cloned()
                                .unwrap_or_else(|| pos_idx.to_string());
                            pos_idx += 1;
                            args.push((label, value.span.slice(src).trim().to_owned()));
                        }
                    }
                }
            }
            uses.push(ComponentUseSummary {
                path: path.clone(),
                line,
                col,
                args,
            });
        }

        collect_rust_constructor_uses(
            &source.lex,
            &fctx,
            comp_name,
            &def,
            required_names,
            &mut seen_offsets,
            &mut uses,
        );
    }

    uses.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then(a.line.cmp(&b.line))
            .then(a.col.cmp(&b.col))
    });
    uses
}

fn collect_rust_constructor_uses(
    lex: &Lex<'_>,
    fctx: &FileContext,
    comp_name: &str,
    def: &DefIdentity,
    required_names: &[String],
    seen_offsets: &mut BTreeSet<usize>,
    out: &mut Vec<ComponentUseSummary>,
) {
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if let Some(ident) = lex.ident(i)
            && i + 4 < lex.len()
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && matches!(lex.ident(i + 3), Some("new" | "builder"))
            && lex.is_punct(i + 4, b'(')
        {
            let mut start_tok = i;
            let mut qual: Vec<&str> = Vec::new();
            while start_tok >= 3
                && lex.is_punct(start_tok - 1, b':')
                && lex.is_punct(start_tok - 2, b':')
                && let Some(seg) = lex.ident(start_tok - 3)
            {
                qual.push(seg);
                start_tok -= 3;
            }
            qual.reverse();

            let off = lex.tokens[start_tok].start;
            let scope = resolve_site_scope(fctx, lex, off, comp_name, def);
            let matched = if !qual.is_empty() {
                qualified_call_matches_def(&scope, def, &qual, ident)
            } else {
                scope.unqualified_targets.contains(ident)
            };

            if matched && seen_offsets.insert(off) {
                let (line, col) = display_position(lex.src, off);
                let mut args = Vec::new();
                let open = i + 4;
                let close = lex.close(open);
                if lex.ident(i + 3) == Some("new") {
                    for (pos_idx, expr) in
                        split_call_args(lex, open + 1, close).into_iter().enumerate()
                    {
                        let label = required_names
                            .get(pos_idx)
                            .cloned()
                            .unwrap_or_else(|| pos_idx.to_string());
                        args.push((label, expr));
                    }
                }
                let mut cur = close + 1;
                while cur + 2 < lex.len()
                    && lex.is_punct(cur, b'.')
                    && let Some(method) = lex.ident(cur + 1)
                    && lex.is_punct(cur + 2, b'(')
                {
                    let m_close = lex.close(cur + 2);
                    if method == "build" {
                        break;
                    }
                    let m_args = split_call_args(lex, cur + 3, m_close);
                    if let Some(first) = m_args.into_iter().next() {
                        args.push((method.to_owned(), first));
                    }
                    cur = m_close + 1;
                }
                out.push(ComponentUseSummary {
                    path: fctx.path.clone(),
                    line,
                    col,
                    args,
                });
            }
            i += 1;
            continue;
        }
        i += 1;
    }
}

fn split_call_args(lex: &Lex<'_>, start: usize, end: usize) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = start;
    let mut seg_start = start;
    while cur < end {
        if lex.is_punct(cur, b',') {
            if cur > seg_start {
                let text = lex.range_span(seg_start, cur).slice(lex.src).trim();
                if !text.is_empty() {
                    args.push(text.to_owned());
                }
            }
            cur += 1;
            seg_start = cur;
            continue;
        }
        cur = lex.step_over(cur);
    }
    if end > seg_start {
        let text = lex.range_span(seg_start, end).slice(lex.src).trim();
        if !text.is_empty() {
            args.push(text.to_owned());
        }
    }
    args
}
