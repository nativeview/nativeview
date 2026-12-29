//! Adding further variants to an existing `recipe!`, and locating which variant arm a class
//! literal belongs to.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use nativeview_view_syntax::{ByteSpan, Lex, LexTables, SyntaxError};

use super::enum_match::find_exhaustive_match;
use super::enum_resolve::{insert_enum_variant_change, resolve_project_enum};
use super::props_wire::{resolve_component_axis_prop, update_props_usages_in_lex};
use super::recipe_parse::{parse_recipes, ParsedAxis, ParsedRecipe};
use super::{
    component_bound_names, declared_type_names, detect_newline, generated_enum_name,
    insert_variant_prop_change, line_indent, ComponentFn,
};
use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

pub(crate) struct FoundRecipe {
    pub(crate) path: PathBuf,
    pub(crate) recipe: ParsedRecipe,
}

pub(crate) struct ExtendRecipePlan {
    pub(crate) recipe: String,
    pub(crate) axis: String,
    /// Component parameter name wired to `axis` (may differ from `axis`, e.g. `kind` -> `variant`).
    pub(crate) prop_name: Option<String>,
    pub(crate) enum_name: String,
    pub(crate) file_changes: BTreeMap<PathBuf, Vec<Change>>,
}

/// Returns `true` when `path` is an editable app Rust source file (`.rs` extension and not inside
/// a `.nativeview/` metadata/base-snapshot directory).
pub(crate) fn is_app_rust_path(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("rs"))
        && !path
            .components()
            .any(|c| matches!(c, Component::Normal(s) if s == OsStr::new(".nativeview")))
}

/// Picks the primary non-boolean variant axis of `recipe` (`variant`, then `look`, then first
/// non-`skin`/non-`size` axis). `skin` is an internal theme-tuning axis and `size` is a dimension
/// axis, never a visual style variant axis.
pub(crate) fn choose_primary_enum_axis(recipe: &ParsedRecipe) -> Option<&ParsedAxis> {
    recipe.variants_section.as_ref().and_then(|vs| {
        vs.axes
            .iter()
            .find(|a| !a.is_bool && a.name == "variant")
            .or_else(|| vs.axes.iter().find(|a| !a.is_bool && a.name == "look"))
            .or_else(|| {
                vs.axes
                    .iter()
                    .find(|a| !a.is_bool && a.name != "skin" && a.name != "size")
            })
    })
}

/// If byte `offset` in `lex` points at a class literal inside a `recipe!` variant arm (or a
/// compound rule matching one non-bool variant), returns that variant's name (e.g. `"Compact"`).
/// Returns `None` for `base: { ... }` or non-recipe literals.
pub(crate) fn recipe_arm_at(lex: &Lex<'_>, offset: usize) -> Option<String> {
    for recipe in parse_recipes(lex) {
        if let Some(ref vs) = recipe.variants_section {
            for axis in &vs.axes {
                if axis.is_bool {
                    continue;
                }
                for arm in &axis.arms {
                    if offset >= arm.styles_brace_span.start && offset < arm.styles_brace_span.end {
                        return Some(arm.key.clone());
                    }
                }
            }
        }
        for entry in recipe.compound_variants.iter().chain(&recipe.compound_slots) {
            if offset >= entry.full_span.start && offset < entry.full_span.end {
                let non_bool: Vec<&str> = entry
                    .when
                    .iter()
                    .filter(|(_, k, _)| k != "true" && k != "false")
                    .map(|(_, k, _)| k.as_str())
                    .collect();
                if non_bool.len() == 1 {
                    return Some(non_bool[0].to_owned());
                }
            }
        }
    }
    None
}

/// Finds the `recipe!` owned/applied by `comp`'s body, scoring exact `<Comp>Recipe` name
/// matches, direct `<Recipe>.<slot>(...)` / `<Recipe>Props` construction, parameter-axis overlap,
/// and same-file locality over incidental child recipe mentions.
pub(crate) fn find_component_recipe(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
) -> Option<FoundRecipe> {
    let body_idents: BTreeSet<&str> = (comp.body_open + 1..comp.body_close)
        .filter_map(|t| def_lex.ident(t))
        .collect();
    let param_names: BTreeSet<String> = crate::signature::params(def_lex.src, comp.name_span.start)
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.name)
        .collect();
    let expected_name = format!("{}Recipe", comp.name);

    let score_recipe = |recipe: &ParsedRecipe, same_file: bool| -> Option<u32> {
        let props_name = format!("{}Props", recipe.name);
        let mentions_recipe = body_idents.contains(recipe.name.as_str());
        let mentions_props = body_idents.contains(props_name.as_str());
        if !mentions_recipe && !mentions_props {
            return None;
        }
        let direct_call = has_recipe_dot_call(def_lex, comp.body_open + 1, comp.body_close, &recipe.name);
        let mut score = 1u32;
        if recipe.name == expected_name {
            score += 100;
        }
        if direct_call {
            score += 60;
        }
        if mentions_props {
            score += 40;
        }
        if let Some(ref vs) = recipe.variants_section {
            for ax in &vs.axes {
                if param_names.contains(&ax.name) {
                    score += 20;
                }
            }
        }
        if same_file {
            score += 10;
        }
        Some(score)
    };

    let mut best: Option<(u32, FoundRecipe)> = None;
    let mut consider = |path: PathBuf, recipe: ParsedRecipe, same_file: bool| {
        if let Some(score) = score_recipe(&recipe, same_file)
            && best.as_ref().is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, FoundRecipe { path, recipe }));
        }
    };

    for recipe in parse_recipes(def_lex) {
        consider(def_path.to_path_buf(), recipe, true);
    }

    for (path, doc) in project.documents() {
        if path == def_path || !is_app_rust_path(path) {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        for recipe in parse_recipes(&lex) {
            consider(path.clone(), recipe, false);
        }
    }
    best.map(|(_, found)| found)
}

fn has_recipe_dot_call(lex: &Lex<'_>, start: usize, end: usize, recipe_name: &str) -> bool {
    let mut i = start;
    while i + 2 < end {
        if lex.ident(i) == Some(recipe_name)
            && lex.is_punct(i + 1, b'.')
            && lex.ident(i + 2).is_some()
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Plans all file changes needed to add `variant_name` to an existing `recipe!`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_extend_recipe(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    found: FoundRecipe,
    variant_name: &str,
    active_at_call: Option<&str>,
    call_site_present: bool,
) -> Result<ExtendRecipePlan, EditError> {
    let recipe = &found.recipe;
    if let Some(ref base_path) = recipe.extends {
        return Err(EditError::Variant(format!(
            "cannot add a variant to `{}` because it extends `{base_path}`; edit or copy the base recipe first",
            recipe.name
        )));
    }
    if let Some(ref target_path) = recipe.override_for {
        return Err(EditError::Variant(format!(
            "cannot add a variant to `{}` because it overrides `{target_path}` via `for`; edit or copy the target recipe first",
            recipe.name
        )));
    }

    let recipe_text = project
        .document(&found.path)
        .ok_or_else(|| EditError::MissingFile(found.path.clone()))?
        .text()
        .to_owned();
    let recipe_tables =
        LexTables::tokenize(&recipe_text).map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let recipe_lex = recipe_tables.lex(&recipe_text);

    if let Some(axis) = choose_primary_enum_axis(recipe) {
        // When the recipe's only non-bool axis uses an external library enum that the component
        // does NOT accept as a prop (e.g. `ToastRecipe`'s `variant: ToastVariant` coming from
        // `ToastItem` rather than a `ToastViewport` prop), add a fresh component-owned enum axis
        // (such as `look`) instead of refusing on the external data enum.
        let non_prop_external_axis = if let Some(ref explicit_ty) = axis.explicit_ty {
            let simple_name = explicit_ty.rsplit("::").next().unwrap_or(explicit_ty).trim();
            let required_arms: Vec<&str> = axis.arms.iter().map(|arm| arm.key.as_str()).collect();
            resolve_project_enum(project, &found.path, &recipe_lex, explicit_ty, &required_arms)?
                .is_none()
                && resolve_component_axis_prop(def_lex, comp, recipe, axis, simple_name).is_none()
        } else {
            false
        };
        if !non_prop_external_axis {
            return extend_existing_axis(
                project,
                def_lex,
                comp,
                &found.path,
                &recipe_lex,
                recipe,
                axis,
                variant_name,
                active_at_call,
                call_site_present,
            );
        }
    }
    add_first_enum_axis_to_recipe(
        project,
        def_path,
        def_lex,
        comp,
        &found.path,
        &recipe_lex,
        recipe,
        variant_name,
    )
}

/// Case B1 & B3: recipe already has an enum axis (generated or app-defined).
#[allow(clippy::too_many_arguments)]
fn extend_existing_axis(
    project: &Project,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    recipe: &ParsedRecipe,
    axis: &ParsedAxis,
    variant_name: &str,
    active_at_call: Option<&str>,
    call_site_present: bool,
) -> Result<ExtendRecipePlan, EditError> {
    if axis.arms.iter().any(|arm| arm.key == variant_name) {
        return Err(EditError::Variant(format!(
            "variant `{variant_name}` already exists on `{}`",
            recipe.name
        )));
    }
    let default_arm_key = recipe
        .default_variants
        .as_ref()
        .and_then(|dv| dv.pairs.iter().find(|(a, _)| a == &axis.name).map(|(_, k)| k.as_str()));
    let source_arm = active_at_call
        .and_then(|active| axis.arms.iter().find(|a| a.key == active))
        .or_else(|| default_arm_key.and_then(|def| axis.arms.iter().find(|a| a.key == def)))
        .or_else(|| axis.arms.first())
        .ok_or_else(|| {
            EditError::Variant(format!("axis `{}` on `{}` has no arms to copy", axis.name, recipe.name))
        })?;

    let mut file_changes: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
    let enum_name = if let Some(ref explicit_ty) = axis.explicit_ty {
        let simple_name = explicit_ty.rsplit("::").next().unwrap_or(explicit_ty).trim().to_owned();
        let required_arms: Vec<&str> = axis.arms.iter().map(|arm| arm.key.as_str()).collect();
        let enum_loc =
            resolve_project_enum(project, recipe_path, recipe_lex, explicit_ty, &required_arms)?
            .ok_or_else(|| {
                EditError::Variant(format!(
                    "variant axis `{}` uses external enum `{explicit_ty}` from a library; copy the component into the app to add variants",
                    axis.name
                ))
            })?;
        if enum_loc.variants.iter().any(|v| v == variant_name) {
            return Err(EditError::Variant(format!(
                "enum `{simple_name}` already has a variant `{variant_name}`"
            )));
        }
        if let Some((match_path, match_line)) =
            find_exhaustive_match(project, &simple_name, &enum_loc.variants)
        {
            return Err(EditError::Variant(format!(
                "cannot add `{variant_name}` to `{simple_name}` because an exhaustive `match` exists at {}:{match_line}",
                match_path.display()
            )));
        }
        let enum_change = insert_enum_variant_change(&enum_loc, variant_name);
        file_changes.entry(enum_loc.path).or_default().push(enum_change);
        simple_name
    } else {
        let gen_name = generated_enum_name(&recipe.name, &axis.name);
        let existing_variants: Vec<String> = axis.arms.iter().map(|a| a.key.clone()).collect();
        if let Some((match_path, match_line)) =
            find_exhaustive_match(project, &gen_name, &existing_variants)
        {
            return Err(EditError::Variant(format!(
                "cannot add `{variant_name}` to `{gen_name}` because an exhaustive `match` exists at {}:{match_line}",
                match_path.display()
            )));
        }
        gen_name
    };

    let prop_name = resolve_component_axis_prop(def_lex, comp, recipe, axis, &enum_name);
    if call_site_present && prop_name.is_none() {
        return Err(EditError::Variant(format!(
            "cannot switch call site because no parameter on `{}` maps to recipe axis `{}`",
            comp.name, axis.name
        )));
    }

    let src = recipe_lex.src;
    let nl = detect_newline(src);
    let arm_indent = line_indent(src, source_arm.full_span.start);
    let body_slice = source_arm.styles_brace_span.slice(src);

    let Some(last_arm) = axis.arms.last() else {
        return Err(EditError::Variant(format!(
            "recipe axis `{}` on `{}` has no arms to extend",
            axis.name, comp.name
        )));
    };
    let insert_after = last_arm.full_span.end;
    let after_last_tok = recipe_lex.tokens.partition_point(|t| t.start < insert_after);
    let has_comma = recipe_lex.is_punct(after_last_tok, b',');
    let recipe_ch = file_changes.entry(recipe_path.to_path_buf()).or_default();
    if has_comma {
        let pos = recipe_lex.tokens[after_last_tok].end;
        recipe_ch.push(Change::new(pos..pos, format!("{nl}{arm_indent}{variant_name} => {body_slice},")));
    } else {
        recipe_ch.push(Change::new(
            insert_after..insert_after,
            format!(",{nl}{arm_indent}{variant_name} => {body_slice},"),
        ));
    }

    for entry in recipe.compound_variants.iter().chain(&recipe.compound_slots) {
        let matching: Vec<&(String, String, ByteSpan)> = entry
            .when
            .iter()
            .filter(|(a, k, _)| a == &axis.name && k == &source_arm.key)
            .collect();
        if matching.is_empty() {
            continue;
        }
        let raw_entry = entry.full_span.slice(src);
        let mut copied = String::with_capacity(raw_entry.len() + variant_name.len());
        let mut cursor = 0usize;
        for (_, _, kspan) in matching {
            let rel_start = kspan.start - entry.full_span.start;
            let rel_end = kspan.end - entry.full_span.start;
            copied.push_str(&raw_entry[cursor..rel_start]);
            copied.push_str(variant_name);
            cursor = rel_end;
        }
        copied.push_str(&raw_entry[cursor..]);

        let entry_indent = line_indent(src, entry.full_span.start);
        let entry_end = entry.full_span.end;
        let next_tok = recipe_lex.tokens.partition_point(|t| t.start < entry_end);
        let entry_has_comma = recipe_lex.is_punct(next_tok, b',');
        if entry_has_comma {
            let pos = recipe_lex.tokens[next_tok].end;
            recipe_ch.push(Change::new(pos..pos, format!("{nl}{entry_indent}{copied},")));
        } else {
            recipe_ch.push(Change::new(
                entry_end..entry_end,
                format!(",{nl}{entry_indent}{copied},"),
            ));
        }
    }

    Ok(ExtendRecipePlan {
        recipe: recipe.name.clone(),
        axis: axis.name.clone(),
        prop_name,
        enum_name,
        file_changes,
    })
}

/// Case B2: existing `recipe!` has no enum variant axis yet (empty `variants` or only `bool` axes).
/// Adds `variant` (or `look`) as the FIRST axis, moves `base` into its arms so layer order is
/// preserved, adds the prop to the component, wires `<Recipe>Props { ... }` or
/// `<Recipe>Props::default()...` inside `comp`, and adds `..Default::default()` to external
/// `<Recipe>Props { ... }` literals across all tracked project files.
#[allow(clippy::too_many_arguments)]
fn add_first_enum_axis_to_recipe(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    recipe: &ParsedRecipe,
    variant_name: &str,
) -> Result<ExtendRecipePlan, EditError> {
    if variant_name == "Default" {
        return Err(EditError::Variant(
            "`Default` is already used as the baseline variant; choose another name".into(),
        ));
    }

    let mut existing_names = component_bound_names(def_lex, comp);
    if let Some(ref vs) = recipe.variants_section {
        for a in &vs.axes {
            existing_names.insert(a.name.clone());
        }
    }
    let existing_types = declared_type_names(recipe_lex);
    let is_axis_free = |cand: &str| {
        !existing_names.contains(cand)
            && !existing_types.contains(&generated_enum_name(&recipe.name, cand))
    };
    let axis = if is_axis_free("variant") {
        "variant".to_owned()
    } else if is_axis_free("look") {
        "look".to_owned()
    } else {
        let mut idx = 2usize;
        loop {
            let cand = format!("style_variant_{idx}");
            if is_axis_free(&cand) {
                break cand;
            }
            idx += 1;
        }
    };
    let enum_name = generated_enum_name(&recipe.name, &axis);
    let src = recipe_lex.src;
    let nl = detect_newline(src);

    let mut file_changes: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
    let recipe_ch = file_changes.entry(recipe_path.to_path_buf()).or_default();

    let base_entries = if let Some(ref base) = recipe.base_section {
        recipe_ch.push(Change::new(base.full_span.start..base.full_span.end, ""));
        base.entries.clone()
    } else {
        Vec::new()
    };
    if base_entries.is_empty() && recipe.variants_section.as_ref().is_none_or(|vs| vs.axes.is_empty()) {
        return Err(EditError::Variant(format!(
            "recipe `{}` has no base or variant classes to copy",
            recipe.name
        )));
    }

    let is_single_line_recipe =
        !src[recipe_lex.tokens[recipe.body_open].start..recipe_lex.tokens[recipe.body_close].end]
            .contains('\n');
    let body_indent = line_indent(src, recipe_lex.tokens[recipe.body_open].start);
    let sec_indent = format!("{body_indent}    ");
    let axis_indent = format!("{sec_indent}    ");
    let arm_indent = format!("{axis_indent}    ");
    let slot_indent = format!("{arm_indent}    ");

    let format_arm = |arm_name: &str| -> String {
        if base_entries.is_empty() {
            if is_single_line_recipe {
                format!("{arm_name} => {{}}, ")
            } else {
                format!("{arm_indent}{arm_name} => {{}},{nl}")
            }
        } else if is_single_line_recipe {
            let pairs: Vec<String> = base_entries.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            format!("{arm_name} => {{ {} }}, ", pairs.join(", "))
        } else {
            let mut s = format!("{arm_indent}{arm_name} => {{{nl}");
            for (slot, raw_lit) in &base_entries {
                s.push_str(&format!("{slot_indent}{slot}: {raw_lit},{nl}"));
            }
            s.push_str(&format!("{arm_indent}}},{nl}"));
            s
        }
    };
    let new_axis_block = if is_single_line_recipe {
        format!(
            " {axis}: {{ {}{} }},",
            format_arm("Default"),
            format_arm(variant_name),
        )
    } else {
        format!(
            "{axis_indent}{axis}: {{{nl}{}{}{axis_indent}}},",
            format_arm("Default"),
            format_arm(variant_name),
        )
    };

    if let Some(ref vs) = recipe.variants_section {
        let pos = recipe_lex.tokens[vs.open_brace].end;
        if is_single_line_recipe {
            recipe_ch.push(Change::new(pos..pos, new_axis_block));
        } else {
            recipe_ch.push(Change::new(pos..pos, format!("{nl}{new_axis_block}")));
        }
    } else {
        let pos = recipe_lex.tokens[recipe.body_close].start;
        if is_single_line_recipe {
            recipe_ch.push(Change::new(pos..pos, format!(" variants: {{{new_axis_block} }},")));
        } else {
            recipe_ch.push(Change::new(
                pos..pos,
                format!("{sec_indent}variants: {{{nl}{new_axis_block}{nl}{sec_indent}}},{nl}"),
            ));
        }
    }

    if let Some(ref dv) = recipe.default_variants {
        let pos = recipe_lex.tokens[dv.open_brace].end;
        if dv.pairs.is_empty() {
            recipe_ch.push(Change::new(pos..pos, format!(" {axis}: Default ")));
        } else {
            recipe_ch.push(Change::new(pos..pos, format!(" {axis}: Default,")));
        }
    } else {
        let pos = recipe_lex.tokens[recipe.body_close].start;
        if is_single_line_recipe {
            recipe_ch.push(Change::new(
                pos..pos,
                format!(" default_variants: {{ {axis}: Default }}, "),
            ));
        } else {
            recipe_ch.push(Change::new(
                pos..pos,
                format!("{sec_indent}default_variants: {{ {axis}: Default }},{nl}"),
            ));
        }
    }

    let props_struct_name = format!("{}Props", recipe.name);
    let comp_body_range =
        def_lex.tokens[comp.body_open].start..def_lex.tokens[comp.body_close].end;
    let def_ch = file_changes.entry(def_path.to_path_buf()).or_default();
    def_ch.push(insert_variant_prop_change(def_lex, comp, &axis, &enum_name));

    let wired_in_comp = update_props_usages_in_lex(
        def_lex,
        &props_struct_name,
        &axis,
        Some(comp_body_range),
        def_ch,
    );
    if !wired_in_comp {
        return Err(EditError::Variant(format!(
            "cannot wire new variant axis `{axis}` into `{}` because it does not construct `{props_struct_name}` directly",
            comp.name
        )));
    }

    // Also update `<Recipe>Props { ... }` struct literals in every OTHER tracked project file.
    for (other_path, other_doc) in project.documents() {
        if other_path == def_path
            || !is_app_rust_path(other_path)
            || !other_doc.text().contains(&props_struct_name)
        {
            continue;
        }
        let Ok(other_tables) = LexTables::tokenize(other_doc.text()) else { continue };
        let other_lex = other_tables.lex(other_doc.text());
        let mut other_ch = Vec::new();
        update_props_usages_in_lex(&other_lex, &props_struct_name, &axis, None, &mut other_ch);
        if !other_ch.is_empty() {
            file_changes.entry(other_path.clone()).or_default().extend(other_ch);
        }
    }

    Ok(ExtendRecipePlan {
        recipe: recipe.name.clone(),
        axis: axis.clone(),
        prop_name: Some(axis),
        enum_name,
        file_changes,
    })
}
