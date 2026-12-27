//! Three-way update engine (`nv add --update` / `--update-all`) merging upstream `nativeview-ui` /
//! registry changes with local user edits using the base snapshot recorded in `.nativeview/bases/`
//! and `[ui.copied.*]` in `nativeview.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_ui::source::{COMPONENT_SOURCES, UI_CRATE_VERSION};

use crate::manifest::{CopiedItemKind, CopiedItemOrigin, NvManifest, UiSection};

use super::diff::format_unified_diff;
use super::merge::{has_conflict_markers, three_way_merge};
use super::mod_rs::plan_update_mod_rs_changes;
use super::origin::{
    build_copied_origin_full, copied_key_for_item, read_base_snapshot,
    upsert_copied_origin_in_toml, write_base_snapshot,
};
use super::recipe_embed::render_standalone_recipe_file;
use super::recipes::{find_recipe, RecipeSource};
use super::registry::resolve_items_topological_with_source;
use super::rewrite::rewrite_block_local_deps;
use super::transform::{
    detect_ui_crate_from_cargo_toml, render_ui_component_file_for_crate,
    rewrite_subcrates_for_ui_crate,
};
use super::{apply_ui_config_to_source, AddArgs, AddReport, UpdateConflict};

/// One upstream file rendered for a three-way update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamFile {
    /// Project-relative path matching `[ui.copied.<key>].files`.
    pub rel_path: String,
    /// Complete rendered upstream source text.
    pub content: String,
}

/// Executes `nv add --update` / `--update-all` in `project_root`.
pub(super) fn run_update_in(
    args: &AddArgs,
    project_root: &Path,
    ui_cfg: &UiSection,
    target_dir: PathBuf,
) -> Result<AddReport, String> {
    if ui_cfg.copied.is_empty() {
        return Err(
            "no copied items recorded under `[ui.copied.*]` in nativeview.toml; copy an item with `nv add <item>` first"
                .to_owned(),
        );
    }

    let keys: Vec<String> = if args.update_all || args.components.is_empty() {
        ui_cfg.copied.keys().cloned().collect()
    } else {
        let mut selected = Vec::new();
        for raw in &args.components {
            let key = find_copied_key(&ui_cfg.copied, raw).ok_or_else(|| {
                format!(
                    "copied item `{raw}` is not recorded under `[ui.copied.*]` in nativeview.toml"
                )
            })?;
            if !selected.contains(&key) {
                selected.push(key);
            }
        }
        selected
    };

    let mut report = AddReport {
        dir: target_dir,
        component_files: Vec::new(),
        mod_rs: None,
        mod_rs_created: false,
        dry_run: args.dry_run || args.diff,
        listing: None,
        diff_output: args.diff.then(String::new),
        preset: ui_cfg.preset.clone(),
        crate_dependencies: Vec::new(),
        ui_features: Vec::new(),
        updated_items: Vec::new(),
        conflicts: Vec::new(),
        update_errors: Vec::new(),
        update_notes: Vec::new(),
    };

    let multi_item = args.update_all || keys.len() > 1;
    for key in keys {
        let origin = ui_cfg
            .copied
            .get(&key)
            .expect("validated copied key")
            .clone();
        let step_result = render_upstream_for_origin(&origin, ui_cfg, project_root).and_then(
            |(upstream_version, upstream_files)| {
                update_copied_item_with_upstream(
                    project_root,
                    &key,
                    &origin,
                    &upstream_version,
                    &upstream_files,
                    args.dry_run,
                    args.diff,
                )
            },
        );
        match step_result {
            Ok(item_outcome) => {
                if let Some(ref mut buf) = report.diff_output {
                    buf.push_str(&item_outcome.diff_output);
                }
                report.component_files.extend(item_outcome.touched_files);
                report.conflicts.extend(item_outcome.conflicts);
                report.update_notes.extend(item_outcome.notes);
                if item_outcome.clean {
                    report.updated_items.push(key);
                }
            }
            Err(err) => {
                if !multi_item {
                    return Err(err);
                }
                report.update_errors.push(format!("[ui.copied.{key}]: {err}"));
            }
        }
    }

    Ok(report)
}

/// Outcome of merging one copied item against an upstream version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemUpdateOutcome {
    /// Files modified, added, or removed (or planned under `--dry-run` / `--diff`).
    pub touched_files: Vec<PathBuf>,
    /// Conflicting files with exact conflict hunk counts.
    pub conflicts: Vec<UpdateConflict>,
    /// Unified diff output (populated when `diff_only == true`).
    pub diff_output: String,
    /// Informational notes (e.g. files added or dropped upstream).
    pub notes: Vec<String>,
    /// `true` when zero conflicts occurred.
    pub clean: bool,
}

/// Performs a genuine three-way merge `(base, local, upstream)` for one copied item `key`,
/// reading `base` from `.nativeview/bases/<hash>.rs`, handling upstream-added files (empty base
/// so existing local content merges without silent clobber) and upstream-dropped files (removing
/// unchanged files and warning on locally modified ones), writing standard conflict markers on
/// conflict, and advancing `[ui.copied.<key>]` in `nativeview.toml`.
pub fn update_copied_item_with_upstream(
    project_root: &Path,
    key: &str,
    origin: &CopiedItemOrigin,
    upstream_version: &str,
    upstream_files: &[UpstreamFile],
    dry_run: bool,
    diff_only: bool,
) -> Result<ItemUpdateOutcome, String> {
    let mut touched_files = Vec::new();
    let mut conflicts = Vec::new();
    let mut diff_output = String::new();
    let mut notes = Vec::new();
    let mut planned_writes: Vec<(PathBuf, String)> = Vec::new();
    let mut planned_deletes: Vec<PathBuf> = Vec::new();

    // Load current manifest once so we know (a) every file path currently owned by OTHER
    // `[ui.copied.*]` entries (preventing H2 ownership-transfer clobber) and (b) `[ui].dir` for
    // keeping `mod.rs` synchronized on upstream-added / upstream-dropped files (H1).
    let current_ui_cfg = NvManifest::load_for_dir(project_root)
        .ok()
        .and_then(|m| m.ui)
        .unwrap_or_default();
    let other_owners: BTreeMap<String, String> = current_ui_cfg
        .copied
        .iter()
        .filter(|(other_key, _)| other_key.as_str() != key)
        .flat_map(|(other_key, other_origin)| {
            other_origin
                .files
                .iter()
                .map(move |f| (f.replace('\\', "/"), other_key.clone()))
        })
        .collect();

    let mut active_upstream: Vec<&UpstreamFile> = Vec::with_capacity(upstream_files.len());
    let mut added_rs_files: Vec<PathBuf> = Vec::new();
    let mut deleted_rs_files: Vec<PathBuf> = Vec::new();

    for up in upstream_files {
        let norm_rel = up.rel_path.replace('\\', "/");
        if origin.hash_for_file(&up.rel_path).is_none()
            && let Some(owner_key) = other_owners.get(&norm_rel)
        {
            notes.push(format!(
                "[ui.copied.{key}]: skipped `{}` because ownership was transferred to `[ui.copied.{owner_key}]`",
                up.rel_path
            ));
            continue;
        }
        active_upstream.push(up);

        let full = project_root.join(&up.rel_path);
        let existed_before = full.is_file();
        let (base, local, is_new_upstream) = match origin.hash_for_file(&up.rel_path) {
            Some(base_hash) => {
                let base = read_base_snapshot(project_root, base_hash)?;
                let local = fs::read_to_string(&full)
                    .map_err(|e| format!("failed to read local file `{}`: {e}", full.display()))?;
                (base, local, false)
            }
            None => {
                let local = if existed_before {
                    fs::read_to_string(&full).map_err(|e| {
                        format!("failed to read existing local file `{}`: {e}", full.display())
                    })?
                } else {
                    String::new()
                };
                (String::new(), local, true)
            }
        };

        if has_conflict_markers(&local) {
            return Err(format!(
                "`{}` still contains unresolved conflict markers (`<<<<<<<` / `=======` / `>>>>>>>`); resolve them before running `nv add --update` again",
                full.display()
            ));
        }

        let merged = three_way_merge(&base, &local, &up.content);
        if is_new_upstream {
            added_rs_files.push(full.clone());
            if merged.conflicts > 0 {
                notes.push(format!(
                    "[ui.copied.{key}]: upstream added `{}` which already existed locally; emitted merge conflict markers",
                    up.rel_path
                ));
            } else if !existed_before {
                notes.push(format!(
                    "[ui.copied.{key}]: upstream added new file `{}`",
                    up.rel_path
                ));
            }
        }
        if diff_only {
            diff_output.push_str(&format_unified_diff(&full, &local, &merged.text));
        }
        if merged.conflicts > 0 {
            conflicts.push(UpdateConflict {
                path: full.clone(),
                count: merged.conflicts,
            });
        }
        if !existed_before || merged.text != local || merged.conflicts > 0 {
            touched_files.push(full.clone());
            planned_writes.push((full, merged.text));
        }
    }

    // Detect files previously tracked in `origin.files` that were dropped upstream.
    let upstream_rels: Vec<String> = upstream_files
        .iter()
        .map(|u| u.rel_path.replace('\\', "/"))
        .collect();
    for tracked_rel in &origin.files {
        let norm = tracked_rel.replace('\\', "/");
        if upstream_rels.contains(&norm) || other_owners.contains_key(&norm) {
            continue;
        }
        let full = project_root.join(tracked_rel);
        if !full.is_file() {
            deleted_rs_files.push(full);
            notes.push(format!(
                "[ui.copied.{key}]: `{tracked_rel}` was dropped upstream (already absent locally)"
            ));
            continue;
        }
        let local = fs::read_to_string(&full)
            .map_err(|e| format!("failed to read dropped file `{}`: {e}", full.display()))?;
        let unchanged = origin
            .hash_for_file(tracked_rel)
            .and_then(|h| read_base_snapshot(project_root, h).ok())
            .is_some_and(|base| base == local);
        if unchanged {
            if diff_only {
                diff_output.push_str(&format_unified_diff(&full, &local, ""));
            }
            touched_files.push(full.clone());
            deleted_rs_files.push(full.clone());
            planned_deletes.push(full);
            notes.push(format!(
                "[ui.copied.{key}]: removed `{tracked_rel}` (dropped upstream; unchanged locally)"
            ));
        } else {
            notes.push(format!(
                "[ui.copied.{key}]: kept `{tracked_rel}` (dropped upstream, but locally modified; review and delete manually if no longer needed)"
            ));
        }
    }

    // Synchronize `mod.rs` for any upstream-added or upstream-dropped `.rs` modules (H1),
    // skipping any `mod.rs` owned/shipped by the item itself so we never clobber its merge (B1).
    let owned_mod_paths: BTreeSet<PathBuf> = active_upstream
        .iter()
        .map(|up| project_root.join(&up.rel_path))
        .chain(planned_writes.iter().map(|(p, _)| p.clone()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("mod.rs"))
        .collect();
    let ui_dir = project_root.join(&current_ui_cfg.dir);
    let mod_updates = plan_update_mod_rs_changes(
        &ui_dir,
        &added_rs_files,
        &deleted_rs_files,
        &planned_deletes,
        &owned_mod_paths,
    )?;
    for (mod_path, existing_text, next_text) in mod_updates {
        if diff_only {
            diff_output.push_str(&format_unified_diff(&mod_path, &existing_text, &next_text));
        }
        touched_files.push(mod_path.clone());
        planned_writes.push((mod_path, next_text));
    }

    let clean = conflicts.is_empty();
    if !dry_run && !diff_only {
        for (path, text) in &planned_writes {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create directory `{}`: {e}", parent.display())
                })?;
            }
            fs::write(path, text)
                .map_err(|e| format!("failed to write merged `{}`: {e}", path.display()))?;
        }
        for path in &planned_deletes {
            fs::remove_file(path)
                .map_err(|e| format!("failed to remove dropped file `{}`: {e}", path.display()))?;
        }
        // Advance the recorded base snapshot & version to `active_upstream` (never reclaiming
        // files whose ownership transferred to another `[ui.copied.*]` entry!).
        let pairs: Vec<(&str, &str)> = active_upstream
            .iter()
            .map(|f| (f.rel_path.as_str(), f.content.as_str()))
            .collect();
        for &(_, content) in &pairs {
            write_base_snapshot(project_root, content)?;
        }
        let next_origin = build_copied_origin_full(
            &origin.crate_name,
            upstream_version,
            &origin.item,
            origin.kind,
            &pairs,
            origin.source.clone(),
            origin.ui_crate.clone(),
        );
        if next_origin.base_hash != origin.base_hash
            || next_origin.version != origin.version
            || next_origin.files != origin.files
            || next_origin.file_hashes != origin.file_hashes
        {
            let manifest_path = project_root.join("nativeview.toml");
            let existing_toml = if manifest_path.is_file() {
                fs::read_to_string(&manifest_path)
                    .map_err(|e| format!("failed to read `{}`: {e}", manifest_path.display()))?
            } else {
                String::new()
            };
            let next_toml = upsert_copied_origin_in_toml(&existing_toml, key, &next_origin)?;
            fs::write(&manifest_path, next_toml)
                .map_err(|e| format!("failed to write `{}`: {e}", manifest_path.display()))?;
        }
    }

    Ok(ItemUpdateOutcome {
        touched_files,
        conflicts,
        diff_output,
        notes,
        clean,
    })
}

fn find_copied_key(copied: &BTreeMap<String, CopiedItemOrigin>, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if copied.contains_key(trimmed) {
        return Some(trimmed.to_owned());
    }
    let norm = copied_key_for_item(CopiedItemKind::Component, trimmed);
    if copied.contains_key(&norm) {
        return Some(norm);
    }
    let recipe_norm = copied_key_for_item(CopiedItemKind::Recipe, trimmed);
    if copied.contains_key(&recipe_norm) {
        return Some(recipe_norm);
    }
    if let Some((k, _)) = copied
        .iter()
        .find(|(_, v)| v.source.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(trimmed)))
    {
        return Some(k.clone());
    }
    copied
        .iter()
        .find(|(_, v)| v.item.eq_ignore_ascii_case(trimmed))
        .map(|(k, _)| k.clone())
}

fn resolve_ui_crate_for_origin<'a>(
    origin: &'a CopiedItemOrigin,
    project_root: &Path,
) -> &'a str {
    if let Some(ref recorded) = origin.ui_crate {
        return recorded.as_str();
    }
    // Fall back to inspecting the first local file so pre-existing umbrella-crate copies stay
    // on `nativeview::ui` even if `ui_crate` was omitted from `nativeview.toml`.
    if let Some(first) = origin.files.first()
        && let Ok(local_src) = fs::read_to_string(project_root.join(first))
        && local_src.contains("nativeview::ui::")
        && !local_src.contains("nativeview_ui::")
    {
        return "nativeview::ui";
    }
    detect_ui_crate_from_cargo_toml(project_root)
}

fn match_recorded_rel_path(origin: &CopiedItemOrigin, ui_cfg: &UiSection, file_rel: &str) -> String {
    origin
        .files
        .iter()
        .find(|recorded| {
            let norm = recorded.replace('\\', "/");
            norm == file_rel || norm.ends_with(&format!("/{file_rel}"))
        })
        .cloned()
        .unwrap_or_else(|| {
            let dir = ui_cfg.dir.trim_end_matches('/');
            format!("{dir}/{file_rel}")
        })
}

fn render_upstream_for_origin(
    origin: &CopiedItemOrigin,
    ui_cfg: &UiSection,
    project_root: &Path,
) -> Result<(String, Vec<UpstreamFile>), String> {
    let ui_crate = resolve_ui_crate_for_origin(origin, project_root);

    if origin.kind == CopiedItemKind::Recipe {
        let content = render_standalone_recipe_file(&origin.item, ui_crate).ok_or_else(|| {
            format!("upstream recipe `{}` not found in `nativeview-ui`", origin.item)
        })?;
        let rel_path = origin
            .files
            .first()
            .cloned()
            .ok_or_else(|| format!("copied recipe `{}` has no recorded file", origin.item))?;
        return Ok((
            UI_CRATE_VERSION.to_owned(),
            vec![UpstreamFile { rel_path, content }],
        ));
    }

    // 1. Third-party registry item (`source` recorded, e.g. `@acme/button`, local `.json`, URL).
    let third_party_spec = origin.source.clone().or_else(|| {
        origin
            .crate_name
            .starts_with('@')
            .then(|| format!("{}/{}", origin.crate_name, origin.item))
    });
    if let Some(spec) = third_party_spec {
        let items =
            resolve_items_topological_with_source(std::slice::from_ref(&spec), &ui_cfg.registries, project_root)?;
        let target_item = items
            .into_iter()
            .find(|it| !it.is_builtin && it.spec.eq_ignore_ascii_case(&spec))
            .map(|r| r.item)
            .ok_or_else(|| format!("upstream registry item `{spec}` could not be resolved"))?;
        let out = target_item
            .files
            .iter()
            .map(|file| UpstreamFile {
                rel_path: match_recorded_rel_path(origin, ui_cfg, &file.path),
                content: apply_ui_config_to_source(&file.content, ui_cfg),
            })
            .collect();
        return Ok((target_item.schema_version.to_string(), out));
    }

    // 2. Built-in `nativeview-ui` component (renders directly with recorded/detected `ui_crate`
    //    so `nativeview::ui` umbrella apps never regress to `nativeview_ui`).
    if origin.crate_name == "nativeview-ui"
        && let Some(comp) = COMPONENT_SOURCES
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&origin.item))
    {
        let out = comp
            .files
            .iter()
            .map(|sf| {
                let raw = render_ui_component_file_for_crate(comp, sf, ui_crate);
                UpstreamFile {
                    rel_path: match_recorded_rel_path(origin, ui_cfg, sf.rel_path),
                    content: apply_ui_config_to_source(&raw, ui_cfg),
                }
            })
            .collect();
        return Ok((UI_CRATE_VERSION.to_owned(), out));
    }

    // 3. Built-in `nativeview-blocks` item (block / hook / theme / effect).
    if let Some(recipe) = find_recipe(&origin.item) {
        let out = match recipe.source {
            RecipeSource::Ui(comp) => comp
                .files
                .iter()
                .map(|sf| {
                    let raw = render_ui_component_file_for_crate(comp, sf, ui_crate);
                    UpstreamFile {
                        rel_path: match_recorded_rel_path(origin, ui_cfg, sf.rel_path),
                        content: apply_ui_config_to_source(&raw, ui_cfg),
                    }
                })
                .collect(),
            RecipeSource::Block(block) => {
                let mut rendered =
                    rewrite_block_local_deps(block.content, block.rel_path, block.registry_deps);
                rendered = rewrite_subcrates_for_ui_crate(&rendered, ui_crate);
                vec![UpstreamFile {
                    rel_path: match_recorded_rel_path(origin, ui_cfg, block.rel_path),
                    content: apply_ui_config_to_source(&rendered, ui_cfg),
                }]
            }
        };
        return Ok((UI_CRATE_VERSION.to_owned(), out));
    }

    Err(format!(
        "upstream item `{}` (from `{}`) could not be resolved; verify `[ui.registries]` or `source` in nativeview.toml",
        origin.item, origin.crate_name
    ))
}
