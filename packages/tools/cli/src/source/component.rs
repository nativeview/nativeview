//! Structured `#[component]` inspection over [`super::Sources`] (`SourceRequest::Component` /
//! `nv_get_component`).

use std::path::Path;

use nativeview_engine::devtools::{
    ComponentAxisMeta, ComponentInfo, ComponentPropInfo, ComponentQuery, ComponentRecipeInfo,
    ComponentUseSite, SourceChange, SourceEdit, SourcePlace,
};

use super::Sources;

impl Sources {
    /// Inspects a `#[component]` by name or source place, returning its props, optional `recipe!`,
    /// all project call sites, and shared styles (`nv_get_component` / `SourceRequest::Component`).
    pub(crate) fn inspect_component(&self, query: &ComponentQuery) -> Result<ComponentInfo, String> {
        let (def_path, def_offset) = match query {
            ComponentQuery::Name(name) => self
                .project
                .find_component_by_name(name.trim())
                .map_err(|e| e.to_string())?,
            ComponentQuery::Place(place) => {
                let edit = SourceEdit {
                    place: place.clone(),
                    change: SourceChange::AddVariant { name: "Probe".into() },
                    component: None,
                };
                let (p, off, _, _) = self.resolve_variant_target(&edit)?;
                (p, off)
            }
        };
        let summary = self
            .project
            .inspect_component_with_library_recipes(
                &def_path,
                def_offset,
                nativeview_ui::source::RECIPE_FILES,
            )
            .map_err(|e| e.to_string())?;
        let def_file = relative_display_path(&summary.path);
        let shared = summary
            .shared
            .into_iter()
            .map(|s| SourcePlace {
                file: def_file.clone(),
                line: s.line,
                col: s.col,
                code: Some(s.code),
                now: None,
                value: None,
            })
            .collect();
        Ok(ComponentInfo {
            name: summary.name,
            file: def_file,
            line: summary.line,
            col: summary.col,
            props: summary
                .props
                .into_iter()
                .map(|p| ComponentPropInfo {
                    name: p.name,
                    ty: p.ty,
                    default: p.default,
                    required: p.required,
                })
                .collect(),
            recipe: summary.recipe.map(|r| ComponentRecipeInfo {
                name: r.name,
                slots: r.slots,
                axes: r
                    .axes
                    .into_iter()
                    .map(|a| ComponentAxisMeta {
                        name: a.name,
                        enum_name: a.enum_name,
                        cases: a.cases,
                        default: a.default,
                    })
                    .collect(),
            }),
            uses: summary
                .uses
                .into_iter()
                .map(|u| ComponentUseSite {
                    file: relative_display_path(&u.path),
                    line: u.line,
                    col: u.col,
                    args: u.args,
                })
                .collect(),
            shared,
        })
    }
}

fn relative_display_path(path: &Path) -> String {
    if let Ok(cwd) = std::env::current_dir()
        && let Ok(rel) = path.strip_prefix(&cwd)
    {
        return rel.display().to_string();
    }
    path.display().to_string()
}
