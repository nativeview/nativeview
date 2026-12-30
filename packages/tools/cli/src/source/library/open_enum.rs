//! Opening closed library enums (e.g. `ButtonVariant`, `BadgeVariant`, `CardVariant`,
//! `ToolbarVariant`) when `AddVariant` runs on a copied component whose embedded `recipe!` uses
//! `for <ui_crate>::recipes::<R>`.
//!
//! Converts the embedded `for` recipe to a standalone `recipe!` via [`super::enum_codegen`],
//! preserves `<R>Slots` compatibility, generates `From` + `IntoProp` interop impls for opened
//! enums (and qualifies switched call sites when sibling consumers like `IconButton` coexist),
//! and folds every edit into minimal [`Patch::between`] ops in one atomic `Project::apply_step`.

use std::path::{Path, PathBuf};

use nativeview_edit::{Patch, Project, StepOp, enclosing_component, params};
use nativeview_engine::devtools::{SourceEdit, SourcePlace};
use nativeview_ui::source::{COMPONENT_SOURCES, ComponentSource};
use nativeview_view_syntax::LexTables;

use super::enum_codegen::{convert_for_recipe_and_open_enum, qualify_call_site_enum_variant};
use super::import_rewrite::{rewrite_app_file_for_copied_symbols, token_ident_occurs};
use super::root_alias::is_primary_target_rust_file;
use super::{LibraryEditResult, detect_app_root_for, detect_ui_crate_path, is_app_rust_file};
use crate::source::{Sources, component_name_at_call};

/// Other `nativeview-ui` components that also accept `nativeview_ui::ButtonVariant`; if any file
/// in the app crate uses one alongside `Button`, we keep `nativeview_ui::ButtonVariant` imported
/// (relying on the generated `IntoProp` impl for `Button`) and qualify the switched call site.
const OTHER_BUTTON_VARIANT_CONSUMERS: &[&str] = &["IconButton", "NativeButton", "FormSubmitButton"];

fn primary_export(comp: &ComponentSource) -> Option<&'static str> {
    let (_, exports) = crate::add::rewrite::local_component_exports(comp.name);
    exports.first().copied()
}

/// Checks whether `edit` (`AddVariant`) targets an ALREADY-copied component in `sources.project`
/// whose embedded `recipe!` still uses `for <ui_crate>::recipes::<R>`, and if so opens its closed
/// enum + adds `variant_name` in one atomic `Project::apply_step`.
pub(super) fn try_open_existing_copied_component(
    sources: &mut Sources,
    edit: &SourceEdit,
    variant_name: &str,
) -> Option<Result<LibraryEditResult, String>> {
    let (def_path, call_site) = resolve_local_def_target(sources, edit)?;
    let def_text = sources.project.document(&def_path)?.text().to_owned();
    let (recipe_name, target_crate) = find_for_library_recipe(&def_text)?;
    // A recipe can style several components. Only its local definition can identify the copy.
    let comp = COMPONENT_SOURCES
        .iter()
        .filter(|c| c.recipe_name == Some(recipe_name.as_str()))
        .find(|c| {
            primary_export(c).is_some_and(|name| nativeview_edit::component(&def_text, name).is_some())
        })?;

    let app_root = detect_app_root_for(sources, Some(&def_path))?;
    let ui_crate = if target_crate.is_empty() {
        detect_ui_crate_path(&app_root, &sources.project)
    } else if target_crate == "nativeview::ui" {
        "nativeview::ui"
    } else {
        "nativeview_ui"
    };
    let local_mod_path = crate_mod_path_for_file(&def_path)?;
    let def_label = def_path
        .strip_prefix(&app_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| def_path.display().to_string());

    let mut next = sources.project.clone();
    let mut scratch = next.clone();
    let (ops, shared) = match open_copied_component_and_add_variant(
        &mut scratch,
        &app_root,
        &def_path,
        &def_label,
        comp,
        ui_crate,
        &local_mod_path,
        call_site.as_ref().map(|(p, o)| (p.as_path(), *o)),
        variant_name,
    ) {
        Ok(res) => res,
        Err(err) => return Some(Err(err)),
    };

    let (step_id, disk_ops) = match next.apply_step(ops) {
        Ok((Some(id), ops)) => (id, ops),
        Ok((None, _)) => return Some(Err("variant edit produced no changes".to_owned())),
        Err(e) => return Some(Err(e.to_string())),
    };
    let outcome = match sources.commit_checked(&disk_ops) {
        Ok(o) => o,
        Err(e) => return Some(Err(e)),
    };
    for (path, dirs) in outcome.created_dirs {
        sources.created_dirs.insert(path, dirs);
    }
    let paths = disk_ops
        .into_iter()
        .map(|op| op.path().to_path_buf())
        .collect();
    sources.project = next;

    Some(Ok(LibraryEditResult {
        step_id,
        paths,
        shared,
        label: format!(
            "opened `{}` enum and added variant `{variant_name}`",
            comp.name
        ),
        customized: None,
    }))
}

/// Opens any closed library enum on the copied component at `def_path` inside `scratch`, then
/// delegates to `Project::add_variant` and returns minimal [`Patch::between`] `StepOp`s relative
/// to `scratch`'s pre-call state.
#[allow(clippy::too_many_arguments)]
pub(super) fn open_copied_component_and_add_variant(
    scratch: &mut Project,
    app_root: &Path,
    def_path: &Path,
    def_file_label: &str,
    comp: &'static ComponentSource,
    ui_crate: &str,
    local_mod_path: &str,
    mut call_site: Option<(&Path, usize)>,
    variant_name: &str,
) -> Result<(Vec<StepOp>, Vec<SourcePlace>), String> {
    let pre_texts: Vec<(PathBuf, String)> = scratch
        .documents()
        .map(|(p, d)| (p.clone(), d.text().to_owned()))
        .collect();

    let def_text = scratch
        .document(def_path)
        .ok_or_else(|| format!("missing copied component `{}`", def_path.display()))?
        .text()
        .to_owned();

    let recipe_name = comp.recipe_name.ok_or_else(|| {
        format!(
            "component `{}` has no associated recipe to extend",
            comp.name
        )
    })?;
    if !def_text.contains(recipe_name) {
        return Err(format!(
            "component `{}` delegates styling to `{recipe_name}` and has no local recipe to extend",
            comp.name
        ));
    }

    // 1. Replace embedded `for` recipe with standalone `recipe! { pub struct <R> { ... } }`,
    //    preserving `<R>Slots` compatibility and opening its primary closed library enum if any.
    let (opened_def, opened_enum) =
        convert_for_recipe_and_open_enum(&def_text, recipe_name, ui_crate)?;

    let mut prep_ops = Vec::new();
    let def_patch = Patch::between(&def_text, &opened_def);
    if !def_patch.is_empty() {
        prep_ops.push(StepOp::Edited {
            path: def_path.to_path_buf(),
            patch: def_patch,
        });
    }

    // 2. Rewrite app files inside `app_root` importing the opened enum to point at
    //    `<local_mod_path>::<EnumName>`, UNLESS sibling consumers of `nativeview_ui::ButtonVariant`
    //    (e.g. `IconButton`, `NativeButton`, `FormSubmitButton`) coexist in the crate — in that
    //    case we keep `nativeview_ui::ButtonVariant` imported everywhere (so shared helpers and
    //    sibling controls compile cleanly via our generated `IntoProp` impl) and qualify the
    //    switched call site below.
    let mut mapped_call_site: Option<(PathBuf, usize)> =
        call_site.take().map(|(p, o)| (p.to_path_buf(), o));
    if let Some((ref cs_path, _)) = mapped_call_site
        && !is_primary_target_rust_file(scratch, app_root, None, cs_path)
    {
        return Err(format!(
            "cannot open `{}` enum for a call site in sibling target `{}` (move the usage into the primary crate target first)",
            comp.name,
            cs_path.display(),
        ));
    }
    let mut qualify_switched_call_site = false;

    if let Some(ref enum_name) = opened_enum {
        let app_paths: Vec<PathBuf> = scratch
            .documents()
            .map(|(p, _)| p.clone())
            .filter(|p| {
                p.as_path() != def_path && is_primary_target_rust_file(scratch, app_root, None, p)
            })
            .collect();
        let has_sibling_consumer_in_crate = enum_name == "ButtonVariant"
            && app_paths.iter().any(|p| {
                let text = scratch.document(p).expect("tracked").text();
                OTHER_BUTTON_VARIANT_CONSUMERS
                    .iter()
                    .any(|other| token_ident_occurs(text, other))
            });
        if has_sibling_consumer_in_crate {
            qualify_switched_call_site = true;
        } else {
            for path in app_paths {
                let orig = scratch.document(&path).expect("tracked").text().to_owned();
                let (rewritten, patch) = rewrite_app_file_for_copied_symbols(
                    &orig,
                    &[enum_name.as_str()],
                    local_mod_path,
                );
                if rewritten != orig {
                    if let Some((ref cs_path, ref mut cs_off)) = mapped_call_site
                        && cs_path == &path
                        && let Some(m) = patch.map(*cs_off)
                    {
                        *cs_off = m;
                    }
                    prep_ops.push(StepOp::Edited { path, patch });
                }
            }
        }
    }

    if !prep_ops.is_empty() {
        scratch.apply_step(prep_ops).map_err(|e| e.to_string())?;
    }

    // 3. Locate the `#[component]` definition offset in the updated component file and run
    //    `Project::add_variant`.
    let updated_def = scratch
        .document(def_path)
        .expect("tracked def")
        .text()
        .to_owned();
    let comp_fn_name = primary_export(comp).ok_or_else(|| {
        format!(
            "cannot determine component function name for `{}`",
            comp.name
        )
    })?;
    let def_offset = nativeview_edit::component(&updated_def, comp_fn_name).ok_or_else(|| {
        format!("could not locate `#[component] fn {comp_fn_name}` in copied component")
    })?;

    let added = scratch
        .add_variant(
            def_path,
            def_offset,
            mapped_call_site.as_ref().map(|(p, o)| (p.as_path(), *o)),
            variant_name,
        )
        .map_err(|e| e.to_string())?;

    // 3b. When the call-site file kept `nativeview_ui::<EnumName>` (or does not import the new
    //     generated enum `<Recipe>Variant` / `<Recipe>Look` locally), qualify the newly inserted
    //     enum variant at the switched call site with `<local_mod_path>::`.
    if let Some((ref cs_path, cs_off)) = mapped_call_site
        && cs_path != def_path
    {
        let cs_text = scratch
            .document(cs_path)
            .expect("tracked")
            .text()
            .to_owned();
        let target_enum = opened_enum.as_deref().unwrap_or(&added.enum_name);
        let needs_qual = qualify_switched_call_site
            || !cs_text.contains(&format!("{local_mod_path}::{target_enum}"))
                && !cs_text.contains(&format!("{local_mod_path}::*"));
        if needs_qual
            && let Some(qualified) = qualify_call_site_enum_variant(
                &cs_text,
                cs_off,
                target_enum,
                variant_name,
                local_mod_path,
            )
            && qualified != cs_text
        {
            let qpatch = Patch::between(&cs_text, &qualified);
            scratch
                .apply_step(vec![StepOp::Edited {
                    path: cs_path.clone(),
                    patch: qpatch,
                }])
                .map_err(|e| e.to_string())?;
        }
    }

    // 4. Compute minimal `Patch::between` ops from `pre_texts` -> final `scratch` state.
    let mut final_ops = Vec::new();
    for (path, before) in pre_texts {
        if let Some(doc) = scratch.document(&path)
            && doc.text() != before
        {
            final_ops.push(StepOp::Edited {
                path,
                patch: Patch::between(&before, doc.text()),
            });
        }
    }
    let shared = added
        .shared
        .into_iter()
        .map(|s| SourcePlace {
            file: def_file_label.to_owned(),
            line: s.line,
            col: s.col,
            code: Some(s.code),
            now: None,
            value: None,
        })
        .collect();
    Ok((final_ops, shared))
}

/// Detects `recipe! { pub struct <Name> for <crate>::recipes::<Name> { ... } }` inside `src`.
fn find_for_library_recipe(src: &str) -> Option<(String, String)> {
    let tables = LexTables::tokenize(src).ok()?;
    let lex = tables.lex(src);
    for i in 0..lex.len().saturating_sub(4) {
        if lex.is_ident(i, "recipe") && lex.is_punct(i + 1, b'!') && lex.is_punct(i + 2, b'{') {
            let close = lex.close(i + 2);
            let mut k = i + 3;
            while k + 3 < close {
                if lex.is_ident(k, "struct")
                    && let Some(name) = lex.ident(k + 1)
                    && lex.is_ident(k + 2, "for")
                {
                    let mut p = k + 3;
                    while p < close && !lex.is_punct(p, b'{') {
                        p += 1;
                    }
                    let target = src[lex.tokens[k + 3].start..lex.tokens[p].start].trim();
                    if let Some((prefix, _)) = target.split_once("::recipes::") {
                        return Some((name.to_owned(), prefix.trim().to_owned()));
                    }
                }
                k += 1;
            }
        }
    }
    None
}

fn resolve_local_def_target(
    sources: &Sources,
    edit: &SourceEdit,
) -> Option<(PathBuf, Option<(PathBuf, usize)>)> {
    if let Some(comp_place) = &edit.component {
        let def_found = sources.find(comp_place).ok()?;
        let call_site = if edit.place.file != comp_place.file
            || edit.place.line != comp_place.line
            || edit.place.col != comp_place.col
            || edit.place.now != comp_place.now
        {
            sources.find(&edit.place).ok().map(|f| (f.path, f.offset))
        } else {
            None
        };
        return Some((def_found.path, call_site));
    }
    let found = sources.find(&edit.place).ok()?;
    let doc = sources.project.document(&found.path)?;
    let text = doc.text();
    if params(text, found.offset).is_some()
        && enclosing_component(text, found.offset) == Some(found.offset)
    {
        return Some((found.path, None));
    }
    if let Some(comp_name) = component_name_at_call(text, found.offset) {
        let matches: Vec<PathBuf> = sources
            .project
            .documents()
            .filter(|(p, _)| is_app_rust_file(p))
            .filter_map(|(p, d)| {
                nativeview_edit::component(d.text(), &comp_name).map(|_| p.clone())
            })
            .collect();
        if matches.len() == 1 {
            return Some((matches[0].clone(), Some((found.path, found.offset))));
        }
    }
    enclosing_component(text, found.offset)?;
    Some((found.path, None))
}

fn crate_mod_path_for_file(path: &Path) -> Option<String> {
    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => os.to_str(),
            _ => None,
        })
        .collect();
    let src_idx = comps.iter().rposition(|&c| c == "src")?;
    let mut segs: Vec<String> = comps[src_idx + 1..]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    if let Some(last) = segs.last_mut()
        && let Some(stem) = last.strip_suffix(".rs")
    {
        *last = stem.to_owned();
    }
    if matches!(
        segs.last().map(String::as_str),
        Some("mod" | "lib" | "main")
    ) {
        segs.pop();
    }
    if segs.is_empty() {
        Some("crate".to_owned())
    } else {
        Some(format!("crate::{}", segs.join("::")))
    }
}
