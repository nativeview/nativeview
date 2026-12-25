//! Adding further variants to an existing `recipe!`, and locating which variant arm a class
//! literal belongs to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nativeview_view_syntax::{ByteSpan, Lex, LexTables, SyntaxError};

use super::enum_match::{find_exhaustive_match, find_project_enum, insert_enum_variant_change};
use super::recipe_parse::{parse_recipes, ParsedAxis, ParsedRecipe};
use super::{
    component_bound_names, detect_newline, generated_enum_name, insert_variant_prop_change,
    line_indent, ComponentFn,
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
    pub(crate) enum_name: String,
    pub(crate) file_changes: BTreeMap<PathBuf, Vec<Change>>,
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

/// Finds a `recipe!` used inside `comp`'s body (checking `def_path` first, then other tracked
/// project files).
pub(crate) fn find_component_recipe(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
) -> Option<FoundRecipe> {
    let body_idents: BTreeSet<&str> = (comp.body_open + 1..comp.body_close)
        .filter_map(|t| def_lex.ident(t))
        .collect();

    for recipe in parse_recipes(def_lex) {
        if body_idents.contains(recipe.name.as_str()) {
            return Some(FoundRecipe { path: def_path.to_path_buf(), recipe });
        }
    }

    for (path, doc) in project.documents() {
        if path == def_path {
            continue;
        }
        let Ok(tables) = LexTables::tokenize(doc.text()) else { continue };
        let lex = tables.lex(doc.text());
        for recipe in parse_recipes(&lex) {
            if body_idents.contains(recipe.name.as_str()) {
                return Some(FoundRecipe { path: path.clone(), recipe });
            }
        }
    }
    None
}

/// Plans all file changes needed to add `variant_name` to an existing `recipe!`.
pub(crate) fn plan_extend_recipe(
    project: &Project,
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    found: FoundRecipe,
    variant_name: &str,
    active_at_call: Option<&str>,
) -> Result<ExtendRecipePlan, EditError> {
    let recipe = &found.recipe;
    if let Some(ref base_path) = recipe.extends {
        return Err(EditError::Variant(format!(
            "cannot add a variant to `{}` because it extends `{base_path}`; edit or copy the base recipe first",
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

    let chosen_axis = recipe.variants_section.as_ref().and_then(|vs| {
        vs.axes
            .iter()
            .find(|a| !a.is_bool && a.name == "variant")
            .or_else(|| vs.axes.iter().find(|a| !a.is_bool && a.name == "look"))
            .or_else(|| vs.axes.iter().find(|a| !a.is_bool))
    });

    if let Some(axis) = chosen_axis {
        extend_existing_axis(
            project,
            &found.path,
            &recipe_lex,
            recipe,
            axis,
            variant_name,
            active_at_call,
        )
    } else {
        add_first_enum_axis_to_recipe(def_path, def_lex, comp, &found.path, &recipe_lex, recipe, variant_name)
    }
}

/// Case B1 & B3: recipe already has an enum axis (generated or app-defined).
fn extend_existing_axis(
    project: &Project,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    recipe: &ParsedRecipe,
    axis: &ParsedAxis,
    variant_name: &str,
    active_at_call: Option<&str>,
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
        let enum_loc = find_project_enum(project, &simple_name).ok_or_else(|| {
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
        generated_enum_name(&recipe.name, &axis.name)
    };

    let src = recipe_lex.src;
    let nl = detect_newline(src);
    let arm_indent = line_indent(src, source_arm.full_span.start);
    let body_slice = source_arm.styles_brace_span.slice(src);

    let last_arm = axis.arms.last().unwrap();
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
        enum_name,
        file_changes,
    })
}

/// Case B2: existing `recipe!` has no enum variant axis yet (empty `variants` or only `bool` axes).
/// Adds `variant` (or `look`) as the FIRST axis, moves `base` into its arms so layer order is
/// preserved, adds the prop to the component, and updates `<Recipe>Props { ... }` literals.
#[allow(clippy::too_many_arguments)]
fn add_first_enum_axis_to_recipe(
    def_path: &Path,
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    recipe_path: &Path,
    recipe_lex: &Lex<'_>,
    recipe: &ParsedRecipe,
    variant_name: &str,
) -> Result<ExtendRecipePlan, EditError> {
    let mut existing_names: BTreeSet<String> = component_bound_names(def_lex, comp).into_iter().collect();
    if let Some(ref vs) = recipe.variants_section {
        for a in &vs.axes {
            existing_names.insert(a.name.clone());
        }
    }
    let axis = if !existing_names.contains("variant") {
        "variant".to_owned()
    } else if !existing_names.contains("look") {
        "look".to_owned()
    } else {
        "style_variant".to_owned()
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

    let body_indent = line_indent(src, recipe_lex.tokens[recipe.body_open].start);
    let sec_indent = format!("{body_indent}    ");
    let axis_indent = format!("{sec_indent}    ");
    let arm_indent = format!("{axis_indent}    ");
    let slot_indent = format!("{arm_indent}    ");

    let format_arm = |arm_name: &str| -> String {
        if base_entries.is_empty() {
            format!("{arm_indent}{arm_name} => {{}},{nl}")
        } else {
            let mut s = format!("{arm_indent}{arm_name} => {{{nl}");
            for (slot, raw_lit) in &base_entries {
                s.push_str(&format!("{slot_indent}{slot}: {raw_lit},{nl}"));
            }
            s.push_str(&format!("{arm_indent}}},{nl}"));
            s
        }
    };
    let new_axis_block = format!(
        "{axis_indent}{axis}: {{{nl}{}{}{axis_indent}}},",
        format_arm("Default"),
        format_arm(variant_name),
    );

    if let Some(ref vs) = recipe.variants_section {
        let pos = recipe_lex.tokens[vs.open_brace].end;
        recipe_ch.push(Change::new(pos..pos, format!("{nl}{new_axis_block}")));
    } else {
        let pos = recipe_lex.tokens[recipe.body_close].start;
        recipe_ch.push(Change::new(
            pos..pos,
            format!("{sec_indent}variants: {{{nl}{new_axis_block}{nl}{sec_indent}}},{nl}"),
        ));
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
        recipe_ch.push(Change::new(
            pos..pos,
            format!("{sec_indent}default_variants: {{ {axis}: Default }},{nl}"),
        ));
    }

    let props_struct_name = format!("{}Props", recipe.name);
    let comp_body_range =
        def_lex.tokens[comp.body_open].start..def_lex.tokens[comp.body_close].end;
    let def_ch = file_changes.entry(def_path.to_path_buf()).or_default();
    def_ch.push(insert_variant_prop_change(def_lex, comp, &axis, &enum_name));

    let mut i = 0usize;
    while i + 1 < def_lex.len() {
        if def_lex.is_ident(i, &props_struct_name) && def_lex.is_punct(i + 1, b'{') {
            let preceded_by_arrow =
                i >= 2 && def_lex.is_punct(i - 2, b'-') && def_lex.is_punct(i - 1, b'>');
            let preceded_by_type_kw = i > 0
                && matches!(
                    def_lex.ident(i - 1),
                    Some("struct" | "impl" | "trait" | "for" | "where")
                );
            if preceded_by_arrow || preceded_by_type_kw {
                i += 1;
                continue;
            }
            let open = i + 1;
            let close = def_lex.close(open);
            let inside_text = &def_lex.src[def_lex.tokens[open].end..def_lex.tokens[close].start];
            let in_comp = comp_body_range.contains(&def_lex.tokens[i].start);
            if in_comp {
                if !inside_text.contains(&axis) {
                    let pos = def_lex.tokens[open].end;
                    if inside_text.trim().is_empty() {
                        def_ch.push(Change::new(pos..pos, format!(" {axis} ")));
                    } else {
                        def_ch.push(Change::new(pos..pos, format!(" {axis},")));
                    }
                }
            } else if !inside_text.contains("..") && !inside_text.contains(&axis) {
                let close_start = def_lex.tokens[close].start;
                if inside_text.trim().is_empty() {
                    def_ch.push(Change::new(
                        close_start..close_start,
                        " ..Default::default() ",
                    ));
                } else {
                    let prev_tok = close - 1;
                    let has_comma = def_lex.is_punct(prev_tok, b',');
                    let insert = if has_comma {
                        " ..Default::default()"
                    } else {
                        ", ..Default::default()"
                    };
                    def_ch.push(Change::new(def_lex.tokens[prev_tok].end..def_lex.tokens[prev_tok].end, insert));
                }
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }

    Ok(ExtendRecipePlan {
        recipe: recipe.name.clone(),
        axis,
        enum_name,
        file_changes,
    })
}
