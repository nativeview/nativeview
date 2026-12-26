//! Project-wide structured inspection of `#[component]` definitions, props, `recipe!` metadata,
//! call sites, and shared styles (`nv_get_component` / `SourceRequest::Component`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{is_macro_rules_at, Lex, LexTables, SyntaxError, ViewArg};

use super::component::{find_all_components, locate_component};
use super::derive::collect_shared_styles;
use super::enum_resolve::resolve_project_enum;
use super::extend::find_component_recipe;
use super::recipe_parse::ParsedRecipe;
use super::{generated_enum_name, SharedStyle};
use crate::change::display_position;
use crate::edit::EditError;
use crate::project::Project;
use crate::signature::params;
use crate::source::Source;

/// One parameter declared on a `#[component]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentPropSummary {
    /// Parameter name.
    pub name: String,
    /// Parameter type expression as written in Rust source.
    pub ty: String,
    /// Explicit `#[prop(default = ...)]` expression, if present.
    pub default: Option<String>,
    /// `true` when callers must supply this prop.
    pub required: bool,
}

/// One variant axis declared in a component's `recipe!`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentAxisSummary {
    /// Axis name (e.g. `"variant"`, `"size"`, `"disabled"`).
    pub name: String,
    /// Enum type name (e.g. `"KpiCardVariant"` or `"bool"`).
    pub enum_name: String,
    /// Case names in declaration order.
    pub cases: Vec<String>,
    /// Default case name, if declared or inferred.
    pub default: Option<String>,
}

/// Associated `recipe!` summary for a `#[component]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentRecipeSummary {
    /// Recipe struct name.
    pub name: String,
    /// Declared (or touched) slot names in order.
    pub slots: Vec<String>,
    /// Variant axes on the recipe.
    pub axes: Vec<ComponentAxisSummary>,
}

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

/// Complete structured summary of a `#[component]` across a [`Project`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentSummary {
    /// Component name.
    pub name: String,
    /// Definition file path.
    pub path: PathBuf,
    /// 1-based definition line.
    pub line: u32,
    /// 1-based definition column.
    pub col: u32,
    /// Declared props in signature order.
    pub props: Vec<ComponentPropSummary>,
    /// Associated `recipe!` metadata, if present.
    pub recipe: Option<ComponentRecipeSummary>,
    /// All call sites invoking this component across tracked files.
    pub uses: Vec<ComponentUseSummary>,
    /// Style expressions inside the component that stay shared across variants.
    pub shared: Vec<SharedStyle>,
}

impl Project {
    /// Finds a unique `#[component]` named `name` across all tracked project files, returning its
    /// `(path, name_byte_offset)`.
    pub fn find_component_by_name(&self, name: &str) -> Result<(PathBuf, usize), EditError> {
        let mut matches: Vec<(PathBuf, usize)> = Vec::new();
        for (path, doc) in self.documents() {
            let Ok(tables) = LexTables::tokenize(doc.text()) else {
                continue;
            };
            let lex = tables.lex(doc.text());
            for comp in find_all_components(&lex) {
                if comp.name == name {
                    matches.push((path.clone(), comp.name_span.start));
                }
            }
        }
        match matches.len() {
            0 => Err(EditError::Variant(format!("no `#[component]` named `{name}` found in project"))),
            1 => Ok(matches.remove(0)),
            n => Err(EditError::Variant(format!(
                "found {n} components named `{name}`; specify `FILE:LINE:COLUMN` to disambiguate"
            ))),
        }
    }

    /// Inspects the `#[component]` defined at `(def_path, def_offset)`, returning its props,
    /// optional `recipe!` metadata (slots & axes), all project call sites, and shared styles.
    pub fn inspect_component(
        &self,
        def_path: &Path,
        def_offset: usize,
    ) -> Result<ComponentSummary, EditError> {
        let def_doc = self
            .document(def_path)
            .ok_or_else(|| EditError::MissingFile(def_path.to_path_buf()))?;
        let def_text = def_doc.text();
        let tables = LexTables::tokenize(def_text)
            .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
        let lex = tables.lex(def_text);
        let comp = locate_component(&lex, def_offset)?;
        let (line, col) = display_position(def_text, comp.name_span.start);

        let raw_params = params(def_text, comp.name_span.start).unwrap_or_default();
        let required_names: Vec<String> = raw_params
            .iter()
            .filter(|p| !p.optional)
            .map(|p| p.name.clone())
            .collect();
        let props: Vec<ComponentPropSummary> = raw_params
            .into_iter()
            .map(|p| ComponentPropSummary {
                name: p.name,
                ty: p.ty,
                default: p.default,
                required: !p.optional,
            })
            .collect();

        let recipe = find_component_recipe(self, def_path, &lex, &comp).map(|found| {
            summarize_recipe(self, &found.path, &found.recipe)
        });

        let uses = collect_component_uses(self, &comp.name, &required_names);
        let shared = collect_shared_styles(&lex, &comp);

        Ok(ComponentSummary {
            name: comp.name,
            path: def_path.to_path_buf(),
            line,
            col,
            props,
            recipe,
            uses,
            shared,
        })
    }
}

fn summarize_recipe(
    project: &Project,
    recipe_path: &Path,
    recipe: &ParsedRecipe,
) -> ComponentRecipeSummary {
    let mut slots = recipe.slots.clone();
    if slots.is_empty() {
        let mut seen = BTreeSet::new();
        if let Some(ref base) = recipe.base_section {
            for (slot, _) in &base.entries {
                if seen.insert(slot.clone()) {
                    slots.push(slot.clone());
                }
            }
        }
    }

    let recipe_lex_tables = project
        .document(recipe_path)
        .and_then(|d| LexTables::tokenize(d.text()).ok().map(|t| (d.text(), t)));

    let mut axes = Vec::new();
    if let Some(ref vs) = recipe.variants_section {
        for ax in &vs.axes {
            let enum_name = if ax.is_bool {
                "bool".to_owned()
            } else if let Some(ref explicit) = ax.explicit_ty {
                explicit.clone()
            } else {
                generated_enum_name(&recipe.name, &ax.name)
            };

            let cases = if ax.is_bool {
                vec!["false".to_owned(), "true".to_owned()]
            } else if let Some(ref explicit) = ax.explicit_ty {
                let arm_keys: Vec<&str> = ax.arms.iter().map(|a| a.key.as_str()).collect();
                recipe_lex_tables
                    .as_ref()
                    .and_then(|(src, tbl)| {
                        let rlex = tbl.lex(src);
                        resolve_project_enum(project, recipe_path, &rlex, explicit, &arm_keys)
                            .ok()
                            .flatten()
                            .map(|loc| loc.variants)
                    })
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| ax.arms.iter().map(|a| a.key.clone()).collect())
            } else {
                ax.arms.iter().map(|a| a.key.clone()).collect()
            };

            let default = recipe
                .default_variants
                .as_ref()
                .and_then(|dv| dv.pairs.iter().find(|(k, _)| k == &ax.name).map(|(_, v)| v.clone()))
                .or_else(|| {
                    if ax.is_bool {
                        Some("false".to_owned())
                    } else if ax.explicit_ty.is_none() {
                        cases.first().cloned()
                    } else {
                        None
                    }
                });

            axes.push(ComponentAxisSummary {
                name: ax.name.clone(),
                enum_name,
                cases,
                default,
            });
        }
    }

    ComponentRecipeSummary {
        name: recipe.name.clone(),
        slots,
        axes,
    }
}

fn collect_component_uses(
    project: &Project,
    comp_name: &str,
    required_names: &[String],
) -> Vec<ComponentUseSummary> {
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
        let mut seen_offsets: BTreeSet<usize> = BTreeSet::new();

        // 1. All `view! { Comp(...) }` / `view! { path::Comp(...) }` elements.
        for el in &source.elements {
            if el.tag_name() != comp_name {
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

        // 2. Direct Rust `Comp::new(...)` and `Comp::builder()...` calls outside `view!`.
        collect_rust_constructor_uses(&source.lex, path, comp_name, required_names, &mut seen_offsets, &mut uses);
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
    path: &Path,
    comp_name: &str,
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
        if lex.ident(i) == Some(comp_name)
            && i + 4 < lex.len()
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && matches!(lex.ident(i + 3), Some("new" | "builder"))
            && lex.is_punct(i + 4, b'(')
        {
            // Find the start of any module path prefix (e.g. `ui::Card::new(...)`).
            let mut start_tok = i;
            while start_tok >= 3
                && lex.is_punct(start_tok - 1, b':')
                && lex.is_punct(start_tok - 2, b':')
                && lex.ident(start_tok - 3).is_some()
            {
                start_tok -= 3;
            }
            let off = lex.tokens[start_tok].start;
            if seen_offsets.insert(off) {
                let (line, col) = display_position(lex.src, off);
                let mut args = Vec::new();
                let open = i + 4;
                let close = lex.close(open);
                if lex.ident(i + 3) == Some("new") {
                    for (pos_idx, expr) in split_call_args(lex, open + 1, close).into_iter().enumerate() {
                        let label = required_names
                            .get(pos_idx)
                            .cloned()
                            .unwrap_or_else(|| pos_idx.to_string());
                        args.push((label, expr));
                    }
                }
                // Follow chained `.prop(value)` setters after `::new(...)` / `::builder()`.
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
            i = lex.close(i + 4) + 1;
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
