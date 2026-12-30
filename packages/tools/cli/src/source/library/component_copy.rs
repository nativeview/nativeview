//! Level 3 library ownership: copying a `nativeview-ui` component into the app on first
//! structural/body edit or `AddVariant`, sharing the exact rendering pipeline of `nv add`,
//! rewriting app imports and qualified uses, recording `[ui.copied.*]` origin metadata, and
//! bundling every file creation/edit into one atomic `Project::apply_step`.

use std::path::PathBuf;

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Document, StepOp, enclosing_component};
use nativeview_engine::devtools::{SourceChange, SourceEdit, SourcePlace};
use nativeview_ui::source::{COMPONENT_SOURCES, ComponentSource, UI_CRATE_VERSION};

use crate::add::origin::{
    base_hash_hex, build_copied_origin_full, copied_key_for_item, upsert_copied_origin_in_toml,
};
use crate::add::render_for_app;
use crate::add::rewrite::local_component_exports;
use crate::add::transform::{DEFAULT_UI_CRATE, render_ui_component_file};
use crate::add::update_mod_rs;
use crate::manifest::CopiedItemKind;

use super::import_rewrite::rewrite_app_file_for_copied_symbols_with_root_alias;
use super::open_enum::open_copied_component_and_add_variant;
use super::provider_wire::{apply_ui_root_module_decls, find_existing_recipe_override};
use super::root_alias::is_primary_target_rust_file;
use super::{
    LibraryEditResult, detect_component_app_root, detect_ui_crate_path,
    diff_project_into_single_step, find_component_source_by_fn_name, find_recipe_slot,
    load_ui_config, non_copyable_extra_component, resolve_library_offset, stage_base_snapshot,
    stage_file_write, ui_mod_segments,
};
use crate::source::{Sources, change_of};

/// Copies a `nativeview-ui` component identified by a `SourcePlace` inside its library source
/// file and applies `edit` (either a body edit or `AddVariant`).
pub(super) fn copy_component_from_place(
    sources: &mut Sources,
    edit: &SourceEdit,
    origin_path: &str,
    lib_content: &str,
) -> Result<LibraryEditResult, String> {
    let lib_offset = resolve_library_offset(&edit.place, lib_content)?;
    let fn_name = enclosing_component_name(lib_content, lib_offset);
    let comp = resolve_component_source(origin_path, fn_name.as_deref())?;

    if let SourceChange::AddVariant { name } = &edit.change {
        return copy_component_and_apply(
            sources,
            comp,
            CopyAction::AddVariant {
                variant_name: name.clone(),
                call_site: None,
            },
        );
    }

    let (change, _) = change_of(&edit.change)
        .ok_or_else(|| "unsupported edit inside library component".to_owned())?;
    let code_snippet = super::super::text::code_at(&Document::new(lib_content), lib_offset)
        .ok_or_else(|| format!("nothing editable stands at {}", edit.place))?;

    let occurrence =
        count_code_occurrences_before(lib_content, fn_name.as_deref(), lib_offset, &code_snippet);
    copy_component_and_apply(
        sources,
        comp,
        CopyAction::BodyEdit {
            origin_path: origin_path.to_owned(),
            fn_name,
            code_snippet,
            occurrence,
            edit: change,
        },
    )
}

/// Copies a `nativeview-ui` component identified by `comp_place` (when `edit.place` is an app
/// call site and `edit.change` is `AddVariant`).
pub(super) fn copy_component_and_add_variant(
    sources: &mut Sources,
    edit: &SourceEdit,
    comp_place: &SourcePlace,
    origin_path: &str,
    lib_content: &str,
    variant_name: &str,
) -> Result<LibraryEditResult, String> {
    let comp_offset = resolve_library_offset(comp_place, lib_content)?;
    let fn_name = enclosing_component_name(lib_content, comp_offset);
    let comp = resolve_component_source(origin_path, fn_name.as_deref())?;
    let call_site = sources.find(&edit.place).ok().map(|f| (f.path, f.offset));
    copy_component_and_apply(
        sources,
        comp,
        CopyAction::AddVariant {
            variant_name: variant_name.to_owned(),
            call_site,
        },
    )
}

/// Copies a `nativeview-ui` component by its public function name (from a watched app call site
/// like `Button("Save")`) and runs `AddVariant`.
pub(super) fn copy_component_by_name_and_add_variant(
    sources: &mut Sources,
    fn_name: &str,
    call_site: Option<(PathBuf, usize)>,
    variant_name: &str,
) -> Result<LibraryEditResult, String> {
    let comp = match find_component_source_by_fn_name(fn_name) {
        Some(c) => c,
        None => {
            return Err(non_copyable_component_error(fn_name));
        }
    };
    copy_component_and_apply(
        sources,
        comp,
        CopyAction::AddVariant {
            variant_name: variant_name.to_owned(),
            call_site,
        },
    )
}

enum CopyAction {
    BodyEdit {
        origin_path: String,
        fn_name: Option<String>,
        code_snippet: String,
        occurrence: usize,
        edit: nativeview_edit::Edit,
    },
    AddVariant {
        variant_name: String,
        call_site: Option<(PathBuf, usize)>,
    },
}

fn copy_component_and_apply(
    sources: &mut Sources,
    comp: &'static ComponentSource,
    action: CopyAction,
) -> Result<LibraryEditResult, String> {
    // 1. Enforce copyability policy (e.g. Sheet / Slider are refused cleanly).
    if let Some(reason) = comp.non_copyable_reason {
        return Err(reason.to_owned());
    }

    let (mod_name, exported_syms) = local_component_exports(comp.name);
    let anchor_path = match &action {
        CopyAction::AddVariant { call_site, .. } => call_site.as_ref().map(|(p, _)| p.as_path()),
        CopyAction::BodyEdit { .. } => None,
    };
    let app_root = detect_component_app_root(sources, anchor_path, exported_syms)
        .ok_or_else(|| "could not determine the app's root directory".to_owned())?;

    // Sync `nativeview.toml` from disk first so external `nv add` updates never trigger a false
    // `"changed on disk before commit"` on the next Studio copy.
    let manifest_path = canonicalize_preserving_missing(&app_root.join("nativeview.toml"));
    sources.sync_from_disk(&manifest_path)?;

    // 2. Refuse if an existing `with_*_recipe` or `extend_*` override exists in this crate.
    if let Some(recipe_name) = comp.recipe_name
        && let Some(slot) = find_recipe_slot(recipe_name)
        && let Some((override_path, line, method)) =
            find_existing_recipe_override(&sources.project, &app_root, slot)
    {
        return Err(format!(
            "cannot copy `{}` because `{}:{line}` already overrides `{recipe_name}` via `{method}`; remove or edit that recipe override first",
            comp.name,
            override_path.display()
        ));
    }

    let ui_cfg = load_ui_config(&app_root)?;
    let ui_crate = detect_ui_crate_path(&app_root, &sources.project);
    let ui_segs = ui_mod_segments(&ui_cfg.dir);
    let ui_dir = app_root.join(&ui_cfg.dir);

    // 3. Render every file using the exact shared `nv add` rendering pipeline.
    let mut rendered_files: Vec<(PathBuf, String, String, String)> = Vec::new();
    for sf in comp.files {
        let rendered = render_for_app(
            &render_ui_component_file(comp, sf),
            &ui_cfg,
            ui_crate,
            Some(CopiedItemKind::Component),
        );
        let full = canonicalize_preserving_missing(&ui_dir.join(sf.rel_path));
        if full.exists() || sources.project.contains(&full) {
            return Err(format!(
                "`{}` already exists in this app; edit the local copy directly",
                full.display()
            ));
        }
        let rel_from_root = format!("{}/{}", ui_cfg.dir.trim_end_matches('/'), sf.rel_path);
        rendered_files.push((full, rel_from_root, sf.origin_path.to_owned(), rendered));
    }

    let local_mod_path = format!("crate::{}::{mod_name}", ui_segs.join("::"));

    let mut scratch = sources.project.clone();
    let mut call_site_mapped: Option<(PathBuf, usize)> = match &action {
        CopyAction::AddVariant { call_site, .. } => call_site.clone(),
        CopyAction::BodyEdit { .. } => None,
    };

    // 4. Add `pub mod ui;` in `lib.rs` / `main.rs` first and track every offset shift (including
    //    sibling files updated when a crate-root `use ... as ui;` alias was displaced).
    let root_decls = apply_ui_root_module_decls(&mut scratch, &app_root, &ui_segs)?;
    for (edited_path, edit_patch) in &root_decls.edits {
        if let Some((ref cs_path, ref mut cs_off)) = call_site_mapped
            && cs_path == edited_path
            && let Some(mapped) = edit_patch.map(*cs_off)
        {
            *cs_off = mapped;
        }
    }

    // 5. Refuse if the selected call site lives in a sibling Cargo target (e.g. `src/main.rs`
    //    beside `src/lib.rs`, `src/bin/*`, `tests/*`), because `pub mod ui;` is declared only in
    //    the primary target root and rewriting that call site to `crate::ui::…` would not compile.
    if let Some((ref cs_path, _)) = call_site_mapped
        && !is_primary_target_rust_file(
            &scratch,
            &app_root,
            root_decls.entry_path.as_deref(),
            cs_path,
        )
    {
        return Err(format!(
            "cannot copy `{}` into `{}` for a call site in sibling target `{}` (move the component usage into the library crate or run `nv add {}` explicitly)",
            comp.name,
            app_root.display(),
            cs_path.display(),
            comp.name,
        ));
    }

    // Rewrite app imports & qualified component uses across every tracked `.rs` file belonging to
    // the same Cargo crate target as `root_decls.entry_path`.
    let app_rs_paths: Vec<PathBuf> = scratch
        .documents()
        .map(|(p, _)| p.clone())
        .filter(|p| {
            is_primary_target_rust_file(&scratch, &app_root, root_decls.entry_path.as_deref(), p)
        })
        .collect();
    let mut import_ops = Vec::new();
    for path in app_rs_paths {
        let orig = scratch.document(&path).expect("tracked").text().to_owned();
        let (rewritten, patch) = rewrite_app_file_for_copied_symbols_with_root_alias(
            &orig,
            exported_syms,
            &local_mod_path,
            root_decls.displaced_ui_alias.as_deref(),
        );
        if rewritten != orig {
            if let Some((ref cs_path, ref mut cs_off)) = call_site_mapped
                && cs_path == &path
                && let Some(mapped) = patch.map(*cs_off)
            {
                *cs_off = mapped;
            }
            import_ops.push(StepOp::Edited { path, patch });
        }
    }
    if import_ops.is_empty() {
        return Err(format!(
            "copied `{}` would not be wired into any file in `{}` (no matching `nativeview_ui` / `nativeview::ui` import, re-export, or qualified reference found); import it via `use nativeview_ui::...` or `nativeview::prelude::*` first",
            comp.name,
            app_root.display()
        ));
    }
    scratch.apply_step(import_ops).map_err(|e| e.to_string())?;

    // 6. Stage base snapshots, `src/ui/mod.rs`, and `nativeview.toml` `[ui.copied.<name>]`.
    let mut meta_ops: Vec<StepOp> = Vec::new();
    let base_pairs: Vec<(String, String)> = rendered_files
        .iter()
        .map(|(_, rel, _, content)| (rel.clone(), content.clone()))
        .collect();
    for (_, content) in &base_pairs {
        let h = base_hash_hex(content);
        stage_base_snapshot(&scratch, &mut meta_ops, &app_root, &h, content);
    }

    let ui_mod_path = canonicalize_preserving_missing(&ui_dir.join("mod.rs"));
    let existing_ui_mod = scratch
        .document(&ui_mod_path)
        .map(|d| d.text().to_owned())
        .or_else(|| std::fs::read_to_string(&ui_mod_path).ok());
    let next_ui_mod = update_mod_rs(existing_ui_mod.as_deref(), &[mod_name]);
    stage_file_write(&mut scratch, &mut meta_ops, ui_mod_path, next_ui_mod)?;

    let key = copied_key_for_item(CopiedItemKind::Component, comp.name);
    let pair_refs: Vec<(&str, &str)> = base_pairs
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    let recorded_ui_crate = (ui_crate != DEFAULT_UI_CRATE).then(|| ui_crate.to_owned());
    let origin = build_copied_origin_full(
        "nativeview-ui",
        UI_CRATE_VERSION,
        comp.name,
        CopiedItemKind::Component,
        &pair_refs,
        None,
        recorded_ui_crate,
    );
    let existing_toml = scratch
        .document(&manifest_path)
        .map(|d| d.text().to_owned())
        .or_else(|| std::fs::read_to_string(&manifest_path).ok())
        .unwrap_or_default();
    let next_toml = upsert_copied_origin_in_toml(&existing_toml, &key, &origin)?;
    stage_file_write(&mut scratch, &mut meta_ops, manifest_path, next_toml)?;

    // 7. Apply either the body edit or `AddVariant` (opening any closed library enum) into `scratch`.
    let mut shared_places = Vec::new();
    let label;

    match action {
        CopyAction::BodyEdit {
            origin_path,
            fn_name,
            code_snippet,
            occurrence,
            edit,
        } => {
            for (full, _, sf_origin, mut content) in rendered_files {
                if sf_origin == origin_path {
                    let mapped_off = find_matching_code_offset(
                        &content,
                        fn_name.as_deref(),
                        &code_snippet,
                        occurrence,
                    )
                    .ok_or_else(|| {
                        format!(
                            "could not locate `{code_snippet}` inside copied `{}`",
                            comp.name
                        )
                    })?;
                    let doc = Document::new(content.as_str());
                    let p = doc
                        .patch(mapped_off, &[], &edit)
                        .map_err(|e| e.to_string())?;
                    content = p.apply(&content);
                }
                meta_ops.push(StepOp::Created {
                    path: full,
                    text: content,
                });
            }
            scratch.apply_step(meta_ops).map_err(|e| e.to_string())?;
            label = format!("copied component `{}`", comp.name);
        }
        CopyAction::AddVariant { variant_name, .. } => {
            let primary_path = rendered_files[0].0.clone();
            let primary_rel = rendered_files[0].1.clone();
            for (full, _, _, content) in rendered_files {
                meta_ops.push(StepOp::Created {
                    path: full,
                    text: content,
                });
            }
            scratch.apply_step(meta_ops).map_err(|e| e.to_string())?;
            let (_ops, shared) = open_copied_component_and_add_variant(
                &mut scratch,
                &app_root,
                &primary_path,
                &primary_rel,
                comp,
                ui_crate,
                &local_mod_path,
                call_site_mapped.as_ref().map(|(p, o)| (p.as_path(), *o)),
                &variant_name,
            )?;
            shared_places = shared;
            label = format!("copied `{}` and added variant `{variant_name}`", comp.name);
        }
    }

    // 8. Fold EVERY file creation and edit from `scratch` into ONE atomic `Project::apply_step`!
    let mut next = sources.project.clone();
    let final_ops = diff_project_into_single_step(&mut next, &scratch)?;
    let (step_id, disk_ops) = next.apply_step(final_ops).map_err(|e| e.to_string())?;
    let step_id = step_id.ok_or_else(|| "component copy produced no changes".to_owned())?;
    let outcome = sources.commit_checked(&disk_ops)?;
    for (path, dirs) in outcome.created_dirs {
        sources.created_dirs.insert(path, dirs);
    }
    let paths = disk_ops
        .into_iter()
        .map(|op| op.path().to_path_buf())
        .collect();
    sources.project = next;

    Ok(LibraryEditResult {
        step_id,
        paths,
        shared: shared_places,
        label,
        customized: Some(format!(
            "Customized \u{00b7} nativeview-ui v{UI_CRATE_VERSION}"
        )),
    })
}

fn resolve_component_source(
    origin_path: &str,
    fn_name: Option<&str>,
) -> Result<&'static ComponentSource, String> {
    let matches: Vec<&'static ComponentSource> = COMPONENT_SOURCES
        .iter()
        .filter(|c| c.files.iter().any(|f| f.origin_path == origin_path))
        .collect();
    match matches.as_slice() {
        [only] => Ok(*only),
        many if !many.is_empty() => {
            if let Some(name) = fn_name
                && let Some(found) = many.iter().find(|c| {
                    c.item_filter == Some(name) || local_component_exports(c.name).1.contains(&name)
                })
            {
                return Ok(*found);
            }
            Ok(many[0])
        }
        _ => Err(non_copyable_component_error(fn_name.unwrap_or(origin_path))),
    }
}

fn non_copyable_component_error(name: &str) -> String {
    if let Some(Some(recipe)) = non_copyable_extra_component(name)
        && let Some(slot) = find_recipe_slot(recipe)
    {
        return format!(
            "`{name}` is not a copyable component in `nativeview-ui`; recipe-level class overrides still work via `RecipeTheme::{}` (`{recipe}`)",
            slot.with_method
        );
    }
    format!(
        "`{name}` is not a copyable component in `nativeview-ui`; keep using it from the library or wrap it in an app component"
    )
}

fn enclosing_component_name(src: &str, offset: usize) -> Option<String> {
    let fn_off = enclosing_component(src, offset)?;
    let tables = nativeview_view_syntax::LexTables::tokenize(src).ok()?;
    let lex = tables.lex(src);
    let tok = lex.tokens.binary_search_by_key(&fn_off, |t| t.start).ok()?;
    lex.ident(tok).map(str::to_owned)
}

pub(super) fn count_code_occurrences_before(
    src: &str,
    fn_name: Option<&str>,
    offset: usize,
    snippet: &str,
) -> usize {
    if snippet.is_empty() {
        return 0;
    }
    let search_start = fn_name
        .and_then(|name| nativeview_edit::component(src, name))
        .unwrap_or(0)
        .min(offset);
    let end = offset.min(src.len());
    if end <= search_start {
        return 0;
    }
    src[search_start..end].matches(snippet).count()
}

pub(super) fn find_matching_code_offset(
    src: &str,
    fn_name: Option<&str>,
    snippet: &str,
    occurrence: usize,
) -> Option<usize> {
    if snippet.is_empty() {
        return None;
    }
    let search_start = fn_name
        .and_then(|name| nativeview_edit::component(src, name))
        .unwrap_or(0);
    let matches: Vec<usize> = src[search_start..]
        .match_indices(snippet)
        .map(|(rel, _)| search_start + rel)
        .collect();
    matches.get(occurrence).copied()
}
