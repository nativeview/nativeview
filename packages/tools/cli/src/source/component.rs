//! Structured `#[component]` inspection over [`super::Sources`] (`SourceRequest::Component` /
//! `nv_get_component`).

use std::path::{Path, PathBuf};

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{
    StepId, component, component_has_recipe, enclosing_component, params, shared_styles,
};
use nativeview_engine::devtools::{
    ComponentAxisMeta, ComponentInfo, ComponentPropInfo, ComponentQuery, ComponentRecipeInfo,
    ComponentUseSite, SourceChange, SourceEdit, SourcePlace, SourceQuestion,
};

use super::{Sources, component_name_at_call, is_builtin_view_tag, library, relative_display_path};

impl Sources {
    /// Inspects a `#[component]` by name or source place, returning its props, optional `recipe!`,
    /// all project call sites, and shared styles (`nv_get_component` / `SourceRequest::Component`).
    pub(crate) fn inspect_component(
        &self,
        query: &ComponentQuery,
    ) -> Result<ComponentInfo, String> {
        let (def_path, def_offset) = match query {
            ComponentQuery::Name(name) => self
                .project
                .find_component_by_name(name.trim())
                .map_err(|e| e.to_string())?,
            ComponentQuery::Place(place) => {
                let edit = SourceEdit {
                    place: place.clone(),
                    change: SourceChange::AddVariant {
                        name: "Probe".into(),
                    },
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

    /// Derives a first variant or adds another variant to an existing `recipe!`, applying all
    /// affected files in one atomic [`nativeview_edit::Project`] step and committing them to disk.
    /// Returns `(step_id, saved_paths, shared_style_places)`.
    pub(crate) fn add_variant(
        &mut self,
        edit: &SourceEdit,
        variant_name: &str,
    ) -> Result<(StepId, Vec<PathBuf>, Vec<SourcePlace>), String> {
        for place in core::iter::once(&edit.place).chain(&edit.component) {
            if let Ok(path) = self.file_of(place) {
                self.read(&path)?;
            }
        }
        let (def_path, def_offset, def_file_label, call_site) =
            self.resolve_variant_target(edit)?;

        let mut next = self.project.clone();
        let added = next
            .add_variant(
                &def_path,
                def_offset,
                call_site.as_ref().map(|(p, o)| (p.as_path(), *o)),
                variant_name,
            )
            .map_err(|e| e.to_string())?;
        if added.disk_ops.is_empty() {
            return Ok((added.step_id, Vec::new(), Vec::new()));
        }
        let outcome = self.commit_checked(&added.disk_ops)?;
        for (path, dirs) in outcome.created_dirs {
            self.created_dirs.insert(path, dirs);
        }
        let paths: Vec<PathBuf> = added
            .disk_ops
            .into_iter()
            .map(|op| op.path().to_path_buf())
            .collect();
        self.project = next;

        let shared = added
            .shared
            .into_iter()
            .map(|s| SourcePlace {
                file: def_file_label.clone(),
                line: s.line,
                col: s.col,
                code: Some(s.code),
                now: None,
                value: None,
            })
            .collect();
        Ok((added.step_id, paths, shared))
    }

    /// Resolves `(def_path, def_offset, def_file_label, optional_call_site)` for `AddVariant`.
    #[allow(clippy::type_complexity)]
    pub(super) fn resolve_variant_target(
        &self,
        edit: &SourceEdit,
    ) -> Result<(PathBuf, usize, String, Option<(PathBuf, usize)>), String> {
        if let Some(comp_place) = &edit.component {
            let def_found = self.find(comp_place)?;
            self.check_place_fresh(comp_place, &def_found)?;
            let call_site = if edit.place.file != comp_place.file
                || edit.place.line != comp_place.line
                || edit.place.col != comp_place.col
                || edit.place.now != comp_place.now
            {
                let use_found = self.find(&edit.place)?;
                self.check_place_fresh(&edit.place, &use_found)?;
                Some((use_found.path, use_found.offset))
            } else {
                None
            };
            return Ok((
                def_found.path,
                def_found.offset,
                comp_place.file.clone(),
                call_site,
            ));
        }

        let found = self.find(&edit.place)?;
        self.check_place_fresh(&edit.place, &found)?;
        let doc = self
            .project
            .document(&found.path)
            .expect("validated tracked file");
        let text = doc.text();

        if params(text, found.offset).is_some()
            && enclosing_component(text, found.offset) == Some(found.offset)
        {
            return Ok((found.path, found.offset, edit.place.file.clone(), None));
        }

        if let Some(comp_name) = component_name_at_call(text, found.offset) {
            let mut matches: Vec<(PathBuf, usize)> = self
                .project
                .documents()
                .filter(|(p, _)| library::is_app_rust_file(p))
                .filter_map(|(p, d)| Some((p.clone(), component(d.text(), &comp_name)?)))
                .collect();
            if matches.len() == 1 {
                let (def_path, def_offset) = matches.remove(0);
                let label = self.display_file_label(&def_path, &edit.place.file);
                return Ok((
                    def_path,
                    def_offset,
                    label,
                    Some((found.path, found.offset)),
                ));
            }
            if matches.len() > 1 {
                return Err(format!(
                    "more than one component named `{comp_name}` exists; pass the component definition place"
                ));
            }
            if !is_builtin_view_tag(&comp_name) {
                return Err(format!(
                    "component `{comp_name}` is not defined in this app (external library or aliased component); copy it into the app or target its `#[component]` definition"
                ));
            }
        }

        if let Some(def_offset) = enclosing_component(text, found.offset) {
            return Ok((found.path, def_offset, edit.place.file.clone(), None));
        }

        Ok((found.path, found.offset, edit.place.file.clone(), None))
    }

    fn display_file_label(&self, path: &Path, fallback: &str) -> String {
        if !self.project.contains(path) {
            return fallback.to_owned();
        }
        if let Some(found) = self.roots.find(fallback)
            && canonicalize_preserving_missing(&found) == path
        {
            fallback.to_owned()
        } else {
            path.display().to_string()
        }
    }

    /// Returns a customized-origin label when the inspected component/recipe in `asked` is
    /// recorded under `[ui.copied.*]` in the app's `nativeview.toml`.
    pub(crate) fn customized_for(&self, asked: &[SourceQuestion]) -> Option<String> {
        library::customized_label_for(self, asked)
    }

    /// Collects shared styles for the innermost component referenced in `asked` (matching the
    /// DevTools `Source` pane's component selection), only when that component uses a `recipe!`.
    pub(crate) fn shared_styles_for(&self, asked: &[SourceQuestion]) -> Vec<SourcePlace> {
        let comp_place = asked.iter().rev().find_map(|q| q.component.as_ref());
        let Some(comp_place) = comp_place else {
            return Vec::new();
        };
        let Ok(found) = self.find(comp_place) else {
            return Vec::new();
        };
        if !component_has_recipe(&self.project, &found.path, found.offset) {
            return Vec::new();
        }
        let Some(doc) = self.project.document(&found.path) else {
            return Vec::new();
        };
        shared_styles(doc.text(), found.offset)
            .into_iter()
            .map(|s| SourcePlace {
                file: comp_place.file.clone(),
                line: s.line,
                col: s.col,
                code: Some(s.code),
                now: None,
                value: None,
            })
            .collect()
    }
}
