//! Project-wide structured inspection of `#[component]` definitions, props, `recipe!` metadata
//! (including `for Target` and `extends Target` inheritance), module-resolved call sites, and
//! shared styles (`nv_get_component` / `SourceRequest::Component`).

mod uses;

use std::path::{Path, PathBuf};

use nativeview_view_syntax::{LexTables, SyntaxError};

use super::component::{find_all_components, locate_component};
use super::derive::collect_shared_styles;
use super::enum_resolve::resolve_project_enum;
use super::extend::find_component_recipe;
use super::mod_paths::{
    crate_name_of, file_module_segments, module_match_rank, resolve_qualifier_paths,
};
use super::recipe_parse::{parse_recipes, ParsedRecipe};
use super::{generated_enum_name, SharedStyle};
use crate::change::display_position;
use crate::edit::EditError;
use crate::project::Project;
use crate::signature::params;

pub use uses::ComponentUseSummary;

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
    /// Declared (or inherited/touched) slot names in order.
    pub slots: Vec<String>,
    /// Variant axes on the recipe (including inherited `for`/`extends` axes).
    pub axes: Vec<ComponentAxisSummary>,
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

        let recipe = find_component_recipe(self, def_path, &lex, &comp)
            .map(|found| summarize_recipe(self, &found.path, &found.recipe, 0));

        let uses = uses::collect_component_uses(
            self,
            def_path,
            &lex,
            comp.name_span.start,
            &comp.name,
            &required_names,
        );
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
    depth: u8,
) -> ComponentRecipeSummary {
    let mut slots = Vec::new();
    let mut axes: Vec<ComponentAxisSummary> = Vec::new();

    if depth < 4
        && let Some(target_path) = recipe.override_for.as_deref().or(recipe.extends.as_deref())
        && let Some(inherited) = resolve_target_recipe(project, recipe_path, target_path, depth + 1)
    {
        slots = inherited.slots;
        axes = inherited.axes;
    }

    for slot in &recipe.slots {
        if !slots.contains(slot) {
            slots.push(slot.clone());
        }
    }
    if slots.is_empty()
        && let Some(ref base) = recipe.base_section
    {
        for (slot, _) in &base.entries {
            if !slots.contains(slot) {
                slots.push(slot.clone());
            }
        }
    }

    let recipe_lex_tables = project
        .document(recipe_path)
        .and_then(|d| LexTables::tokenize(d.text()).ok().map(|t| (d.text(), t)));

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

            let summary = ComponentAxisSummary {
                name: ax.name.clone(),
                enum_name,
                cases,
                default,
            };
            if let Some(existing) = axes.iter_mut().find(|a| a.name == ax.name) {
                if summary.cases.len() >= existing.cases.len() {
                    *existing = summary;
                } else if summary.default.is_some() {
                    existing.default = summary.default;
                }
            } else {
                axes.push(summary);
            }
        }
    }

    ComponentRecipeSummary {
        name: recipe.name.clone(),
        slots,
        axes,
    }
}

fn resolve_target_recipe(
    project: &Project,
    from_path: &Path,
    target_path: &str,
    depth: u8,
) -> Option<ComponentRecipeSummary> {
    let segs: Vec<&str> = target_path
        .trim()
        .split("::")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let target_name = *segs.last()?;
    let qualifier = &segs[..segs.len() - 1];
    let from_crate = crate_name_of(from_path);
    let from_mods = file_module_segments(from_path);

    let from_tables = project
        .document(from_path)
        .and_then(|d| LexTables::tokenize(d.text()).ok().map(|t| (d.text(), t)));
    let qual_paths: Vec<Vec<String>> = if !qualifier.is_empty() {
        from_tables
            .as_ref()
            .map(|(src, tbl)| resolve_qualifier_paths(&tbl.lex(src), qualifier))
            .unwrap_or_else(|| vec![qualifier.iter().map(|s| (*s).to_owned()).collect()])
    } else {
        Vec::new()
    };

    let mut best: Option<(u8, PathBuf, ParsedRecipe)> = None;
    for (path, doc) in project.documents() {
        if !doc.text().contains(target_name) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        let cand_crate = crate_name_of(path);
        let cand_mods = file_module_segments(path);
        for rec in parse_recipes(&lex) {
            if rec.name != target_name {
                continue;
            }
            let rank = if path == from_path && qualifier.is_empty() {
                4
            } else if !qual_paths.is_empty() {
                match qual_paths
                    .iter()
                    .filter_map(|p| {
                        module_match_rank(
                            from_crate.as_deref(),
                            &from_mods,
                            cand_crate.as_deref(),
                            &cand_mods,
                            p,
                        )
                    })
                    .max()
                {
                    Some(r) => r,
                    None => continue,
                }
            } else {
                1
            };
            if best.as_ref().is_none_or(|(br, _, _)| rank > *br) {
                best = Some((rank, path.clone(), rec));
            }
        }
    }
    if let Some((_, path, rec)) = best {
        return Some(summarize_recipe(project, &path, &rec, depth));
    }
    builtin_ui_recipe_summary(target_name)
}

fn builtin_ui_recipe_summary(name: &str) -> Option<ComponentRecipeSummary> {
    let mk_ax = |n: &str, e: &str, cases: &[&str], def: &str| ComponentAxisSummary {
        name: n.to_owned(),
        enum_name: e.to_owned(),
        cases: cases.iter().map(|&s| s.to_owned()).collect(),
        default: Some(def.to_owned()),
    };
    match name {
        "ButtonRecipe" => Some(ComponentRecipeSummary {
            name: name.to_owned(),
            slots: vec!["root".into(), "label".into(), "icon".into()],
            axes: vec![
                mk_ax("variant", "ButtonVariant", &["Primary", "Secondary", "Ghost", "Destructive", "Outline", "Glass"], "Primary"),
                mk_ax("size", "ButtonSize", &["Sm", "Md", "Lg"], "Md"),
                mk_ax("disabled", "bool", &["false", "true"], "false"),
                mk_ax("loading", "bool", &["false", "true"], "false"),
            ],
        }),
        "BadgeRecipe" => Some(ComponentRecipeSummary {
            name: name.to_owned(),
            slots: vec!["root".into(), "label".into()],
            axes: vec![
                mk_ax("variant", "BadgeVariant", &["Neutral", "Accent", "Success", "Warning", "Danger", "Hairline"], "Neutral"),
                mk_ax("subtle", "bool", &["false", "true"], "false"),
            ],
        }),
        "CardRecipe" => Some(ComponentRecipeSummary {
            name: name.to_owned(),
            slots: vec!["root".into()],
            axes: vec![mk_ax("variant", "CardVariant", &["Elevated", "Outlined", "Subtle"], "Elevated")],
        }),
        _ => None,
    }
}
