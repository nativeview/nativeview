//! Deriving the first variant of a `#[component]` and adding further variants to a `recipe!`.
//!
//! Every edit preserves comments and surrounding formatting and bundles all affected files
//! (definition file, enum file, re-export files, and call-site file) into one atomic
//! [`Project::apply_step`](crate::Project::apply_step) so a single `undo` restores every byte.

mod closures;
mod component;
pub(crate) mod copy_analysis;
mod derive;
mod enum_match;
mod enum_resolve;
mod extend;
mod imports;
mod inspect;
mod match_pats;
pub(crate) mod mod_paths;
mod props_wire;
mod recipe_parse;
mod tw_import;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{LexTables, SyntaxError, is_rust_keyword};

use crate::change::{Change, Patch, display_position};
use crate::edit::EditError;
use crate::project::{DiskOp, Project, StepId, StepOp};

pub(crate) use component::{
    ComponentFn, collect_pat_ident_names, component_bound_names, declared_type_names,
    find_all_components, insert_variant_prop_change, locate_component,
};
pub(crate) use extend::recipe_arm_at;
pub use inspect::{
    ComponentAxisSummary, ComponentPropSummary, ComponentRecipeSummary, ComponentSummary,
    ComponentUseSummary,
};

/// A style expression inside a component that stays shared across all variants
/// (`TypedStyle` builder chains, helper functions, `const` styles, or dynamic props).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedStyle {
    /// Byte offset in the component's definition file (in the post-edit text for [`VariantAdded`],
    /// or in the current text for [`shared_styles`]).
    pub offset: usize,
    /// 1-based line number in the component's definition file.
    pub line: u32,
    /// 1-based rustc display-width column in the component's definition file.
    pub col: u32,
    /// First line of source code of the shared expression.
    pub code: String,
}

/// Result of deriving a first variant or adding another variant to a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantAdded {
    /// Name of the `#[component]` function (e.g. `"KpiCard"`).
    pub component: String,
    /// Name of the `recipe!` struct (e.g. `"KpiCardRecipe"`).
    pub recipe: String,
    /// Prop / variant axis name (e.g. `"variant"` or `"look"`).
    pub axis: String,
    /// Enum type name (e.g. `"KpiCardVariant"` or an app-defined enum name).
    pub enum_name: String,
    /// Name of the newly created variant (e.g. `"Compact"`).
    pub variant: String,
    /// `true` when this created a new `recipe!`, `false` when it extended an existing one.
    pub created_recipe: bool,
    /// Style expressions inside the component that stayed shared across variants.
    pub shared: Vec<SharedStyle>,
    /// Monotonic [`StepId`] assigned to the single atomic [`Project`] step.
    pub step_id: StepId,
    /// Disk operations produced by applying the single atomic [`Project`] step.
    pub disk_ops: Vec<DiskOp>,
}

/// Validates that `name` is a valid PascalCase Rust enum variant identifier.
pub(crate) fn validate_variant_name(name: &str) -> Result<(), EditError> {
    if name.is_empty() {
        return Err(EditError::Variant("variant name cannot be empty".into()));
    }
    if is_rust_keyword(name) || matches!(name, "Self" | "self" | "super" | "crate") {
        return Err(EditError::Variant(format!(
            "`{name}` is a Rust keyword and cannot be a variant name"
        )));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(EditError::Variant("variant name cannot be empty".into()));
    };
    if !first.is_ascii_uppercase() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(EditError::Variant(format!(
            "variant name must be a PascalCase Rust identifier (e.g. `Compact`), got `{name}`"
        )));
    }
    if syn::parse_str::<syn::Ident>(name).is_err() {
        return Err(EditError::Variant(format!(
            "`{name}` is not a valid Rust identifier"
        )));
    }
    Ok(())
}

/// Returns the byte offset of the name of the `#[component]` function enclosing `offset`, if any.
pub fn enclosing_component(text: &str, offset: usize) -> Option<usize> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    find_all_components(&lex)
        .into_iter()
        .find(|c| offset >= c.item_start && offset <= lex.tokens[c.body_close].end)
        .map(|c| c.name_span.start)
}

/// Returns `true` if the `#[component]` at `(def_path, def_offset)` directly uses a tracked
/// `recipe!` definition in `project`.
pub fn component_has_recipe(project: &Project, def_path: &Path, def_offset: usize) -> bool {
    let Some(doc) = project.document(def_path) else {
        return false;
    };
    let Ok(tables) = LexTables::tokenize(doc.text()) else {
        return false;
    };
    let lex = tables.lex(doc.text());
    let Ok(comp) = locate_component(&lex, def_offset) else {
        return false;
    };
    extend::find_component_recipe(project, def_path, &lex, &comp).is_some()
}

/// Returns style expressions in the `#[component]` at `def_offset` that remain shared across
/// variants (`TypedStyle` chains, helper functions, `const` styles, dynamic `style:` / `class:`).
pub fn shared_styles(text: &str, def_offset: usize) -> Vec<SharedStyle> {
    let Ok(tables) = LexTables::tokenize(text) else {
        return Vec::new();
    };
    let lex = tables.lex(text);
    let Some(comp) = locate_component(&lex, def_offset).ok() else {
        return Vec::new();
    };
    derive::collect_shared_styles(&lex, &comp)
}

impl Project {
    /// Derives the first variant (emitting a new `recipe!`) or adds another variant to an existing
    /// `recipe!` for the `#[component]` at `(def_path, def_offset)`, optionally switching
    /// `call_site` to the new variant and updating `use` / `pub use` imports across tracked files.
    ///
    /// All file edits are applied as a single atomic [`Project::apply_step`] so one `undo` restores
    /// every byte across every file.
    pub fn add_variant(
        &mut self,
        def_path: &Path,
        def_offset: usize,
        call_site: Option<(&Path, usize)>,
        variant_name: &str,
    ) -> Result<VariantAdded, EditError> {
        validate_variant_name(variant_name)?;
        let def_doc = self
            .document(def_path)
            .ok_or_else(|| EditError::MissingFile(def_path.to_path_buf()))?;
        let def_text = def_doc.text().to_owned();
        let tables = LexTables::tokenize(&def_text)
            .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
        let lex = tables.lex(&def_text);
        let comp = locate_component(&lex, def_offset)?;

        let existing_recipe = extend::find_component_recipe(self, def_path, &lex, &comp);

        let mut file_changes: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
        let (recipe_name, axis, prop_name, enum_name, created_recipe, shared_raw) =
            if let Some(found) = existing_recipe {
                let active_at_call = call_site.and_then(|(use_path, use_off)| {
                    let use_text = self.document(use_path)?.text();
                    let axis = extend::choose_primary_enum_axis(&found.recipe)?;
                    let enum_guess = axis
                        .explicit_ty
                        .as_deref()
                        .map(|t| t.rsplit("::").next().unwrap_or(t).trim().to_owned())
                        .unwrap_or_else(|| generated_enum_name(&found.recipe.name, &axis.name));
                    let prop = props_wire::resolve_component_axis_prop(
                        &lex,
                        &comp,
                        &found.recipe,
                        axis,
                        &enum_guess,
                    )
                    .unwrap_or_else(|| axis.name.clone());
                    imports::active_variant_at_call(use_text, use_off, &prop, axis)
                });
                let plan = extend::plan_extend_recipe(
                    self,
                    def_path,
                    &lex,
                    &comp,
                    found,
                    variant_name,
                    active_at_call.as_deref(),
                    call_site.is_some(),
                )?;
                for (path, changes) in plan.file_changes {
                    file_changes.entry(path).or_default().extend(changes);
                }
                let shared = derive::collect_shared_styles(&lex, &comp);
                (
                    plan.recipe,
                    plan.axis,
                    plan.prop_name,
                    plan.enum_name,
                    false,
                    shared,
                )
            } else {
                let plan = derive::plan_first_variant(self, def_path, &lex, &comp, variant_name)?;
                file_changes
                    .entry(def_path.to_path_buf())
                    .or_default()
                    .extend(plan.changes);
                let prop = plan.axis.clone();
                (
                    plan.recipe,
                    plan.axis,
                    Some(prop),
                    plan.enum_name,
                    true,
                    plan.shared,
                )
            };

        let def_patch = file_changes
            .get(def_path)
            .map(|cs| Patch::new(cs.clone()))
            .unwrap_or_default();

        if let Some((use_path, use_offset)) = call_site {
            let call_prop = prop_name.as_deref().unwrap_or(&axis);
            let wire_changes = imports::plan_call_site_and_imports(
                self,
                def_path,
                &comp.name,
                call_prop,
                &enum_name,
                variant_name,
                use_path,
                use_offset,
            )?;
            for (path, changes) in wire_changes {
                file_changes.entry(path).or_default().extend(changes);
            }
        }

        let mut ops: Vec<StepOp> = Vec::with_capacity(file_changes.len());
        for (path, changes) in file_changes {
            if changes.is_empty() {
                continue;
            }
            let patch = Patch::new(changes);
            ops.push(StepOp::Edited { path, patch });
        }

        let (step_id, disk_ops) = self.apply_step(ops)?;
        let step_id = step_id
            .ok_or_else(|| EditError::Variant("variant edit produced no source changes".into()))?;

        let post_def_text = self
            .document(def_path)
            .map(|d| d.text())
            .unwrap_or(&def_text);
        let shared = shared_raw
            .into_iter()
            .map(|s| {
                let mapped = def_patch
                    .map(s.offset)
                    .unwrap_or(s.offset)
                    .min(post_def_text.len());
                let (line, col) = display_position(post_def_text, mapped);
                SharedStyle {
                    offset: mapped,
                    line,
                    col,
                    code: s.code,
                }
            })
            .collect();

        Ok(VariantAdded {
            component: comp.name,
            recipe: recipe_name,
            axis,
            enum_name,
            variant: variant_name.to_owned(),
            created_recipe,
            shared,
            step_id,
            disk_ops,
        })
    }
}

/// Leading indentation of the line containing `offset`.
pub(crate) fn line_indent(src: &str, offset: usize) -> &str {
    let ls = src[..offset].rfind('\n').map_or(0, |i| i + 1);
    let rest = &src[ls..];
    let n = rest
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    &rest[..n]
}

/// Line ending style used in `src` (`"\r\n"` or `"\n"`).
pub(crate) fn detect_newline(src: &str) -> &'static str {
    if src.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Generated enum name for `recipe! { struct <recipe_name> { variants: { <axis>: { ... } } } }`.
pub(crate) fn generated_enum_name(recipe_name: &str, axis_name: &str) -> String {
    nativeview_style_live::recipe_variant_enum_name(recipe_name, axis_name)
}
