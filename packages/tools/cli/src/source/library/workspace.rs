//! Workspace / crate-root discovery and minimal `Project` staging helpers for Studio library
//! ownership (`Level 2` recipe copies and `Level 3` component copies).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Patch, Project, StepOp};

use crate::add::origin::base_snapshot_path;
use crate::add::transform::{DEFAULT_UI_CRATE, detect_ui_crate_from_cargo_toml};
use crate::manifest::{NvManifest, UiSection};

use super::{import_rewrite, is_app_rust_file};
use crate::source::Sources;

/// Finds the enclosing package root for `file` (directory containing `nativeview.toml` or
/// `Cargo.toml`).
pub(crate) fn crate_root_of_file(file: &Path) -> Option<PathBuf> {
    for anc in file.ancestors() {
        if anc.join("nativeview.toml").is_file() || anc.join("Cargo.toml").is_file() {
            return Some(canonicalize_preserving_missing(anc));
        }
    }
    file.parent().map(canonicalize_preserving_missing)
}

/// Returns `true` when any tracked `.rs` file in `crate_root` references a `UiProvider`,
/// `RecipeThemeProvider`, or `ThemeProvider`.
fn crate_has_provider(project: &Project, crate_root: &Path) -> bool {
    let canon = canonicalize_preserving_missing(crate_root);
    project.documents().any(|(path, doc)| {
        is_app_rust_file(path)
            && path.starts_with(&canon)
            && (doc.text().contains("UiProvider")
                || doc.text().contains("RecipeThemeProvider")
                || doc.text().contains("ThemeProvider"))
    })
}

/// Returns `true` when any tracked `.rs` file in `crate_root` genuinely imports or references any
/// symbol in `exported_syms` from `nativeview_ui` / `nativeview::ui` (a glob import like
/// `use nativeview::prelude::*;` counts ONLY when the symbol occurs in code outside `use`,
/// comments, and strings — H3).
pub(crate) fn crate_uses_any_symbol(
    project: &Project,
    crate_root: &Path,
    exported_syms: &[&str],
) -> bool {
    let canon = canonicalize_preserving_missing(crate_root);
    project.documents().any(|(path, doc)| {
        is_app_rust_file(path)
            && path.starts_with(&canon)
            && exported_syms
                .iter()
                .any(|&sym| import_rewrite::file_uses_ui_symbol(doc.text(), sym))
    })
}

/// Resolves the target crate root for a Level-2 recipe copy:
/// 1. Enclosing crate of `anchor_file` if it owns a provider.
/// 2. Explicit `sources.app_root` (`nv dev` manifest dir) if it owns a provider.
/// 3. Otherwise, the tracked workspace crate that ACTUALLY owns `UiProvider` /
///    `RecipeThemeProvider` / `ThemeProvider` (e.g. `apps/common` when `app_root` is a thin
///    `apps/web` `cdylib` shell).
/// 4. Fallback to [`detect_app_root_for`] so errors still report the active crate cleanly.
pub(crate) fn detect_provider_app_root(
    sources: &Sources,
    anchor_file: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(anchor) = anchor_file
        && let Some(root) = crate_root_of_file(anchor)
        && crate_has_provider(&sources.project, &root)
    {
        return Some(root);
    }
    if let Some(ref root) = sources.app_root
        && crate_has_provider(&sources.project, root)
    {
        return Some(root.clone());
    }
    let mut best: Option<(u8, PathBuf)> = None;
    for (path, _) in sources.project.documents() {
        if !is_app_rust_file(path) {
            continue;
        }
        let Some(root) = crate_root_of_file(path) else {
            continue;
        };
        if !crate_has_provider(&sources.project, &root) {
            continue;
        }
        let score = u8::from(root.join("nativeview.toml").is_file()) * 2
            + u8::from(root.join("src/main.rs").is_file());
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, root));
        }
    }
    best.map(|(_, r)| r)
        .or_else(|| detect_app_root_for(sources, anchor_file))
}

/// Resolves the target crate root for a Level-3 component copy:
/// 1. Enclosing crate of `anchor_file` (the edited call site).
/// 2. Explicit `sources.app_root` if files inside it actually import/use `exported_syms`.
/// 3. Any tracked workspace crate whose files import/use `exported_syms` (e.g. `apps/common`
///    when `sources.app_root` is a thin `apps/web` `cdylib` shell).
/// 4. Fallback to [`detect_app_root_for`].
pub(crate) fn detect_component_app_root(
    sources: &Sources,
    anchor_file: Option<&Path>,
    exported_syms: &[&str],
) -> Option<PathBuf> {
    if let Some(anchor) = anchor_file
        && let Some(root) = crate_root_of_file(anchor)
    {
        return Some(root);
    }
    if let Some(ref root) = sources.app_root
        && crate_uses_any_symbol(&sources.project, root, exported_syms)
    {
        return Some(root.clone());
    }
    let mut best: Option<(u8, PathBuf)> = None;
    for (path, doc) in sources.project.documents() {
        if !is_app_rust_file(path) {
            continue;
        }
        let text = doc.text();
        let uses_sym = exported_syms
            .iter()
            .any(|&sym| import_rewrite::file_uses_ui_symbol(text, sym));
        if !uses_sym {
            continue;
        }
        let Some(root) = crate_root_of_file(path) else {
            continue;
        };
        let has_ident = exported_syms
            .iter()
            .any(|&sym| import_rewrite::token_ident_occurs(text, sym));
        let score = u8::from(has_ident) * 4 + u8::from(root.join("nativeview.toml").is_file());
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, root));
        }
    }
    best.map(|(_, r)| r)
        .or_else(|| detect_app_root_for(sources, anchor_file))
}

/// Resolves the target app crate root for a library copy operation:
/// 1. Enclosing crate of `anchor_file` (edited call site, local component, or tracked file).
/// 2. Explicit `sources.app_root` recorded by `nv dev` (`AppContext::manifest_dir`).
/// 3. In multi-crate workspaces without an explicit anchor, the tracked crate containing a
///    `UiProvider` / `RecipeThemeProvider` / `ThemeProvider` (preferring one with
///    `nativeview.toml` or `src/main.rs`), never blindly the alphabetically first file.
pub(crate) fn detect_app_root_for(
    sources: &Sources,
    anchor_file: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(anchor) = anchor_file
        && let Some(root) = crate_root_of_file(anchor)
    {
        return Some(root);
    }
    if let Some(ref root) = sources.app_root {
        return Some(root.clone());
    }
    let mut best: Option<(u8, PathBuf)> = None;
    for (path, doc) in sources.project.documents() {
        if !is_app_rust_file(path) {
            continue;
        }
        let Some(root) = crate_root_of_file(path) else {
            continue;
        };
        let text = doc.text();
        let has_provider = text.contains("UiProvider")
            || text.contains("RecipeThemeProvider")
            || text.contains("ThemeProvider");
        let has_manifest = root.join("nativeview.toml").is_file();
        let has_main = root.join("src/main.rs").is_file();
        let score = u8::from(has_provider) * 4 + u8::from(has_manifest) * 2 + u8::from(has_main);
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, root));
        }
    }
    best.map(|(_, r)| r)
}

/// Loads the app's `[ui]` section from `nativeview.toml` (falling back to defaults).
pub(crate) fn load_ui_config(app_root: &Path) -> Result<UiSection, String> {
    let manifest = NvManifest::load_for_dir(app_root).map_err(|e| e.to_string())?;
    Ok(manifest.ui.unwrap_or_default())
}

/// Detects whether the crate at `app_root` imports `nativeview::ui` (umbrella crate) or
/// `nativeview_ui` directly.
pub(crate) fn detect_ui_crate_path(app_root: &Path, project: &Project) -> &'static str {
    let canon_root = canonicalize_preserving_missing(app_root);
    for (path, doc) in project.documents() {
        if !is_app_rust_file(path) || !path.starts_with(&canon_root) {
            continue;
        }
        if doc.text().contains("nativeview_ui::") {
            return DEFAULT_UI_CRATE;
        }
        if doc.text().contains("nativeview::ui::") || doc.text().contains("nativeview::prelude::") {
            return "nativeview::ui";
        }
    }
    detect_ui_crate_from_cargo_toml(app_root)
}

/// Computes the Rust module path segments under `src/` for `[ui].dir` (e.g. `"src/ui"` -> `["ui"]`).
pub(crate) fn ui_mod_segments(ui_dir_rel: &str) -> Vec<String> {
    let trimmed = ui_dir_rel.trim().replace('\\', "/");
    let stripped = trimmed
        .strip_prefix("src/")
        .or_else(|| trimmed.strip_prefix("./src/"))
        .unwrap_or(&trimmed);
    stripped
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .map(str::to_owned)
        .collect()
}

/// Stages a create-or-edit [`StepOp`] on `project` using minimal [`Patch::between`] diffs,
/// loading an existing untracked on-disk file into `project` first when needed so undo restores
/// its exact bytes without breaking commutation with concurrent editor saves.
pub(crate) fn stage_file_write(
    project: &mut Project,
    ops: &mut Vec<StepOp>,
    path: PathBuf,
    next_text: String,
) -> Result<(), String> {
    let canon = canonicalize_preserving_missing(&path);
    if let Some(doc) = project.document(&canon) {
        let patch = Patch::between(doc.text(), &next_text);
        if !patch.is_empty() {
            ops.push(StepOp::Edited { path: canon, patch });
        }
        return Ok(());
    }
    if canon.is_file() {
        let existing = fs::read_to_string(&canon)
            .map_err(|e| format!("cannot read `{}`: {e}", canon.display()))?;
        project.insert(canon.clone(), existing.as_str());
        let patch = Patch::between(&existing, &next_text);
        if !patch.is_empty() {
            ops.push(StepOp::Edited { path: canon, patch });
        }
    } else {
        ops.push(StepOp::Created {
            path: canon,
            text: next_text,
        });
    }
    Ok(())
}

/// Computes minimal single-step [`StepOp`]s via [`Patch::between`] turning `target` (plus any
/// pre-existing on-disk files first touched in `scratch`) into `scratch`, preserving `Project`
/// commutation for concurrent saves, undo, rollback, and `Patch::map` place tracking.
pub(crate) fn diff_project_into_single_step(
    target: &mut Project,
    scratch: &Project,
) -> Result<Vec<StepOp>, String> {
    let mut ops = Vec::new();
    for (path, scratch_doc) in scratch.documents() {
        let after = scratch_doc.text();
        if let Some(orig_doc) = target.document(path) {
            if orig_doc.text() != after {
                ops.push(StepOp::Edited {
                    path: path.clone(),
                    patch: Patch::between(orig_doc.text(), after),
                });
            }
        } else if path.is_file() {
            let on_disk = fs::read_to_string(path)
                .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
            target.insert(path.clone(), on_disk.as_str());
            if on_disk != after {
                ops.push(StepOp::Edited {
                    path: path.clone(),
                    patch: Patch::between(&on_disk, after),
                });
            }
        } else {
            ops.push(StepOp::Created {
                path: path.clone(),
                text: after.to_owned(),
            });
        }
    }
    Ok(ops)
}

/// Stages a `.nativeview/bases/<hash>.rs` snapshot file creation inside `ops` so a single undo
/// deletes it cleanly along with all other created files.
pub(crate) fn stage_base_snapshot(
    project: &Project,
    ops: &mut Vec<StepOp>,
    app_root: &Path,
    hash: &str,
    content: &str,
) {
    let path = canonicalize_preserving_missing(&base_snapshot_path(app_root, hash));
    if !path.is_file() && !project.contains(&path) {
        ops.push(StepOp::Created {
            path,
            text: content.to_owned(),
        });
    }
}
