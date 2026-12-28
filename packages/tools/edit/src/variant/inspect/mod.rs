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
use super::recipe_parse::{ParsedRecipe, parse_recipes};
use super::{SharedStyle, generated_enum_name};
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
            0 => Err(EditError::Variant(format!(
                "no `#[component]` named `{name}` found in project"
            ))),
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
        self.inspect_component_with_library_recipes(def_path, def_offset, &[])
    }

    /// Like [`Self::inspect_component`], also searching `library_recipe_sources` (e.g.
    /// `nativeview_ui::source::RECIPE_FILES`) when resolving `for Target` / `extends Target`
    /// base recipes defined outside the project without any hand-copied recipe tables.
    pub fn inspect_component_with_library_recipes(
        &self,
        def_path: &Path,
        def_offset: usize,
        library_recipe_sources: &[&str],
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
            summarize_recipe(
                self,
                Some(&found.path),
                &found.recipe,
                library_recipe_sources,
                0,
            )
        });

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
    recipe_path: Option<&Path>,
    recipe: &ParsedRecipe,
    library_sources: &[&str],
    depth: u8,
) -> ComponentRecipeSummary {
    let mut slots = Vec::new();
    let mut axes: Vec<ComponentAxisSummary> = Vec::new();

    if depth < 4
        && let Some(target_path) = recipe.override_for.as_deref().or(recipe.extends.as_deref())
        && let Some(inherited) = resolve_target_recipe(
            project,
            recipe_path,
            target_path,
            library_sources,
            depth + 1,
        )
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

    let recipe_lex_tables = recipe_path.and_then(|rp| {
        project.document(rp).and_then(|d| {
            LexTables::tokenize(d.text())
                .ok()
                .map(|t| (rp, d.text(), t))
        })
    });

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
                    .and_then(|(rp, src, tbl)| {
                        let rlex = tbl.lex(src);
                        resolve_project_enum(project, rp, &rlex, explicit, &arm_keys)
                            .ok()
                            .flatten()
                            .map(|loc| loc.variants)
                    })
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| ax.arms.iter().map(|a| a.key.clone()).collect())
            } else {
                ax.arms.iter().map(|a| a.key.clone()).collect()
            };

            let explicit_default = recipe.default_variants.as_ref().and_then(|dv| {
                dv.pairs
                    .iter()
                    .find(|(k, _)| k == &ax.name)
                    .map(|(_, v)| v.clone())
            });

            if let Some(existing) = axes.iter_mut().find(|a| a.name == ax.name) {
                // `for Target` overrides reuse `Target`'s generated enum & props struct and
                // preserve `Target`'s default variant unless explicitly overridden in
                // `default_variants: { ... }`.
                if recipe.override_for.is_none() && ax.explicit_ty.is_some() {
                    existing.enum_name = enum_name;
                }
                if existing.cases.is_empty() {
                    existing.cases = cases;
                } else {
                    for c in cases {
                        if !existing.cases.contains(&c) {
                            existing.cases.push(c);
                        }
                    }
                }
                if let Some(def) = explicit_default {
                    existing.default = Some(def);
                }
            } else {
                let default = explicit_default.or_else(|| {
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
    }

    ComponentRecipeSummary {
        name: recipe.name.clone(),
        slots,
        axes,
    }
}

fn resolve_target_recipe(
    project: &Project,
    from_path: Option<&Path>,
    target_path: &str,
    library_sources: &[&str],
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
    let from_crate = from_path.and_then(crate_name_of);
    let from_mods = from_path.map(file_module_segments).unwrap_or_default();

    let from_tables = from_path.and_then(|fp| {
        project
            .document(fp)
            .and_then(|d| LexTables::tokenize(d.text()).ok().map(|t| (d.text(), t)))
    });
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
        let Ok(tables) = LexTables::tokenize(doc.text()) else {
            continue;
        };
        let lex = tables.lex(doc.text());
        let cand_crate = crate_name_of(path);
        let cand_mods = file_module_segments(path);
        for rec in parse_recipes(&lex) {
            if rec.name != target_name {
                continue;
            }
            let rank = if from_path == Some(path.as_path()) && qualifier.is_empty() {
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
        return Some(summarize_recipe(
            project,
            Some(&path),
            &rec,
            library_sources,
            depth,
        ));
    }

    // Parse real library `recipe!` definitions directly from caller-provided source catalog
    // slices (e.g. `nativeview_ui::source::RECIPE_FILES`), with zero hand-copied tables.
    for &src in library_sources {
        if !src.contains(target_name) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(src) else {
            continue;
        };
        let lex = tables.lex(src);
        for rec in parse_recipes(&lex) {
            if rec.name == target_name {
                return Some(summarize_recipe(
                    project,
                    None,
                    &rec,
                    library_sources,
                    depth,
                ));
            }
        }
    }
    None
}
