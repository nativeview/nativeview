//! Module-identity-aware call site discovery across `view!` elements and Rust `::new` /
//! `::builder` calls (including aliased imports and nested constructor calls).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables, ViewArg};

use super::super::component::find_all_components;
use super::super::mod_paths::{
    collect_all_use_imports, collect_tracked_modules, crate_name_of, file_module_segments,
    module_match_rank, resolve_qualifier_paths,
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

struct DefModuleIdentity {
    path: PathBuf,
    crate_name: Option<String>,
    mods: Vec<String>,
    name_is_unique_in_project: bool,
}

fn def_module_identity(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    def_offset: usize,
    comp_name: &str,
) -> DefModuleIdentity {
    let crate_name = crate_name_of(def_path);
    let mut modules = Vec::new();
    collect_tracked_modules(def_path, crate_name.clone(), def_lex, &mut modules);
    let mods = modules
        .into_iter()
        .filter(|m| {
            let start_byte = def_lex.tokens.get(m.start).map_or(0, |t| t.start);
            let end_byte = def_lex
                .tokens
                .get(m.end.saturating_sub(1))
                .map_or(def_lex.src.len(), |t| t.end);
            def_offset >= start_byte && def_offset <= end_byte
        })
        .max_by_key(|m| m.mods.len())
        .map(|m| m.mods)
        .unwrap_or_else(|| file_module_segments(def_path));

    let mut def_count = 0usize;
    for (_, doc) in project.documents() {
        if !doc.text().contains(comp_name) {
            continue;
        }
        if let Ok(tables) = LexTables::tokenize(doc.text()) {
            let lex = tables.lex(doc.text());
            def_count += find_all_components(&lex)
                .into_iter()
                .filter(|c| c.name == comp_name)
                .count();
        }
    }

    DefModuleIdentity {
        path: def_path.to_path_buf(),
        crate_name,
        mods,
        name_is_unique_in_project: def_count <= 1,
    }
}

struct FileMatchScope {
    unqualified_names: BTreeSet<String>,
    from_crate: Option<String>,
    from_mods: Vec<String>,
}

fn build_file_match_scope(
    path: &Path,
    lex: &Lex<'_>,
    comp_name: &str,
    def: &DefModuleIdentity,
) -> FileMatchScope {
    let from_crate = crate_name_of(path);
    let from_mods = file_module_segments(path);
    let (named, globs) = collect_all_use_imports(lex, 0, lex.len());

    let mut unqualified_names = BTreeSet::new();
    let mut comp_name_imported_elsewhere = false;

    for (prefix, orig, local) in &named {
        if orig == comp_name {
            let matches_def = module_match_rank(
                from_crate.as_deref(),
                &from_mods,
                def.crate_name.as_deref(),
                &def.mods,
                prefix,
            )
            .is_some();
            if matches_def {
                unqualified_names.insert(local.clone());
            } else if local == comp_name {
                comp_name_imported_elsewhere = true;
            }
        } else if local == comp_name {
            comp_name_imported_elsewhere = true;
        }
    }

    let defines_other_local = path != def.path
        && find_all_components(lex)
            .into_iter()
            .any(|c| c.name == comp_name);

    let glob_matches_def = globs.iter().any(|g| {
        module_match_rank(
            from_crate.as_deref(),
            &from_mods,
            def.crate_name.as_deref(),
            &def.mods,
            g,
        )
        .is_some()
    });

    if !comp_name_imported_elsewhere
        && !defines_other_local
        && (path == def.path || glob_matches_def || def.name_is_unique_in_project)
    {
        unqualified_names.insert(comp_name.to_owned());
    }

    FileMatchScope {
        unqualified_names,
        from_crate,
        from_mods,
    }
}

fn qualifier_matches_def(
    lex: &Lex<'_>,
    scope: &FileMatchScope,
    def: &DefModuleIdentity,
    qualifier: &[&str],
) -> bool {
    let resolved = resolve_qualifier_paths(lex, qualifier);
    resolved.iter().any(|segs| {
        module_match_rank(
            scope.from_crate.as_deref(),
            &scope.from_mods,
            def.crate_name.as_deref(),
            &def.mods,
            segs,
        )
        .is_some()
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
    let def = def_module_identity(project, def_path, def_lex, def_offset, comp_name);
    let mut uses = Vec::new();
    for (path, doc) in project.documents() {
        let src = doc.text();
        if !src.contains(comp_name) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(src) else {
            continue;
        };
        let source = Source::new(tables.lex(src));
        let scope = build_file_match_scope(path, &source.lex, comp_name, &def);
        let mut seen_offsets: BTreeSet<usize> = BTreeSet::new();

        for el in &source.elements {
            let matched = if el.path_segments.len() > 1 {
                let tag = el.tag_name();
                let qual: Vec<&str> = el.path_segments[..el.path_segments.len() - 1]
                    .iter()
                    .map(String::as_str)
                    .collect();
                tag == comp_name && qualifier_matches_def(&source.lex, &scope, &def, &qual)
            } else {
                scope.unqualified_names.contains(el.tag_name())
            };
            if !matched {
                continue;
            }
            let off = el.tag_span.start;
            if !seen_offsets.insert(off) {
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
            path,
            comp_name,
            &scope,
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

#[allow(clippy::too_many_arguments)]
fn collect_rust_constructor_uses(
    lex: &Lex<'_>,
    path: &Path,
    comp_name: &str,
    scope: &FileMatchScope,
    def: &DefModuleIdentity,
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

            let matched = if !qual.is_empty() {
                ident == comp_name && qualifier_matches_def(lex, scope, def, &qual)
            } else {
                scope.unqualified_names.contains(ident)
            };

            if matched {
                let off = lex.tokens[start_tok].start;
                if seen_offsets.insert(off) {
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
                        path: path.to_path_buf(),
                        line,
                        col,
                        args,
                    });
                }
            }
            // Step by 1 (not `close + 1`) so nested calls like `Card::new(Card::new(...))`
            // inside argument expressions are captured too.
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
