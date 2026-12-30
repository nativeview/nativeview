//! `nv add` — shadcn-class copy-in component, block, and open-registry installer.
//!
//! Reads optional `[ui]` and `[ui.registries]` configuration from `nativeview.toml`, resolves
//! built-in items, `@namespace/item` aliases, local directories/JSON files, and HTTP(S) registry
//! URLs, installs transitive `registry_dependencies` in topological order, supports `--diff`,
//! and maintains duplicate-free `mod.rs` (including `blocks/mod.rs`).

pub mod diff;
pub mod merge;
mod mod_rs;
pub mod origin;
#[doc(hidden)]
pub mod recipe_embed;
pub mod recipes;
pub mod registry;
#[doc(hidden)]
pub mod rewrite;
#[doc(hidden)]
pub mod transform;
pub mod update;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;

use crate::manifest::{NvManifest, UiSection, DEFAULT_UI_PRIMITIVES};

pub use self::mod_rs::update_mod_rs;
use self::mod_rs::{plan_dir_mod_entries, plan_mod_rs_writes};
use self::origin::{record_added_origins, resolve_origin_root, validate_manifest_writable};
use self::recipes::BUILTIN_RECIPES;
use self::registry::{
    format_unified_diff, resolve_items_topological_with_source, validate_registry_file_path,
    RegistryItemKind, ResolvedRegistryItem,
};
use self::transform::{
    detect_ui_crate_from_cargo_toml, rewrite_subcrates_for_ui_crate, DEFAULT_UI_CRATE,
};

/// One file with unresolved three-way merge conflicts produced by `nv add --update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateConflict {
    /// Path to the local file containing conflict markers.
    pub path: PathBuf,
    /// Exact number of conflicting hunks written to `path`.
    pub count: usize,
}

/// CLI arguments for `nv add`.
#[derive(Args, Debug, Clone, PartialEq, Eq, Default)]
pub struct AddArgs {
    /// Component/block names, `@namespace/item`, local `.json` paths, or HTTP(S) registry URLs.
    #[arg(value_name = "ITEM")]
    pub components: Vec<String>,
    /// List all built-in copy-in components and blocks with descriptions.
    #[arg(long, default_value_t = false)]
    pub list: bool,
    /// Target directory where files and `mod.rs` are written (defaults to `[ui].dir` or `src/ui`).
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Overwrite existing files if they already exist.
    #[arg(long, default_value_t = false)]
    pub force: bool,
    /// Show which files would be written or updated without modifying disk.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
    /// Show line diffs against existing local files without writing to disk.
    #[arg(long, default_value_t = false)]
    pub diff: bool,
    /// Three-way merge copied item(s) against the latest upstream library version using recorded
    /// `[ui.copied.*]` origin metadata in `nativeview.toml`.
    #[arg(long, default_value_t = false)]
    pub update: bool,
    /// Three-way merge every copied item recorded under `[ui.copied.*]` in `nativeview.toml`.
    #[arg(long, default_value_t = false)]
    pub update_all: bool,
}

/// Summary of a completed (or dry-run / diff) `nv add` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddReport {
    /// Output directory targeted by the command.
    pub dir: PathBuf,
    /// Files created or overwritten (or planned under `--dry-run` / `--diff`).
    pub component_files: Vec<PathBuf>,
    /// Path to the created or updated root `mod.rs` file (when changed or planned).
    pub mod_rs: Option<PathBuf>,
    /// Whether root `mod.rs` was newly created (`true`) vs updated (`false`).
    pub mod_rs_created: bool,
    /// Whether `--dry-run` or `--diff` prevented disk writes.
    pub dry_run: bool,
    /// Rendered `--list` table when `args.list` was set.
    pub listing: Option<String>,
    /// Rendered `--diff` output when `args.diff` was set.
    pub diff_output: Option<String>,
    /// Active validated `[ui].preset` from `nativeview.toml` (or default `"precision"`).
    pub preset: String,
    /// Deduplicated Rust crate dependencies imported by the installed items.
    pub crate_dependencies: Vec<String>,
    /// Deduplicated optional `nativeview-ui` Cargo features required beyond default features.
    pub ui_features: Vec<String>,
    /// Copied item keys updated cleanly during `--update` / `--update-all`.
    pub updated_items: Vec<String>,
    /// Files that emitted three-way merge conflict markers during `--update` / `--update-all`.
    pub conflicts: Vec<UpdateConflict>,
    /// Per-item errors collected during multi-item `--update` / `--update-all` (e.g. missing base
    /// snapshots) without aborting healthy sibling items.
    pub update_errors: Vec<String>,
    /// Informational notices from `--update` / `--update-all` (upstream-added/dropped files).
    pub update_notes: Vec<String>,
}

/// CLI entrypoint for `nv add`.
pub fn cmd_add(args: AddArgs) {
    match run_add(&args) {
        Ok(report) => {
            if let Some(listing) = report.listing {
                print!("{listing}");
                return;
            }
            if let Some(ref diff) = report.diff_output {
                print!("{diff}");
                let has_issues = report_update_issues(&report);
                if has_issues {
                    std::process::exit(1);
                }
                return;
            }
            let prefix = if report.dry_run { "[dry-run] " } else { "" };
            let verb = if report.dry_run { "would write" } else { "wrote" };
            for path in &report.component_files {
                println!("{prefix}{verb} {}", path.display());
            }
            if let Some(mod_rs) = &report.mod_rs {
                let mod_verb = match (report.dry_run, report.mod_rs_created) {
                    (true, true) => "would create",
                    (true, false) => "would update",
                    (false, true) => "created",
                    (false, false) => "updated",
                };
                println!("{prefix}{mod_verb} {}", mod_rs.display());
            }
            for note in &report.update_notes {
                println!("{note}");
            }
            if !report.crate_dependencies.is_empty() {
                println!(
                    "\nEnsure these crates are in Cargo.toml: {}",
                    report.crate_dependencies.join(", ")
                );
            }
            if !report.ui_features.is_empty() {
                println!(
                    "Enable these nativeview-ui features: {}",
                    report.ui_features.join(", ")
                );
            }
            if report_update_issues(&report) {
                std::process::exit(1);
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

/// Formats the built-in component, hook, theme, block, and effect catalog for `nv add --list`.
pub fn format_recipe_list() -> String {
    let width = BUILTIN_RECIPES
        .iter()
        .map(|r| r.name.len())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    let sections = [
        ("Available built-in components:", RegistryItemKind::Component),
        ("Available hooks:", RegistryItemKind::Hook),
        ("Available theme packs:", RegistryItemKind::Theme),
        ("Available starter blocks:", RegistryItemKind::Block),
        ("Available motion & visual effects:", RegistryItemKind::Effect),
    ];
    for (idx, (header, kind)) in sections.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(header);
        out.push_str("\n\n");
        for recipe in BUILTIN_RECIPES.iter().filter(|r| r.kind == *kind) {
            out.push_str(&format!(
                "  {:<width$}  {}\n",
                recipe.name,
                recipe.description,
                width = width
            ));
        }
    }
    out.push_str(
        "\nUsage: nv add <item|@namespace/item|url...> [--dir src/ui] [--force] [--dry-run] [--diff]\n",
    );
    out
}

/// Executes `nv add` relative to the current working directory.
pub fn run_add(args: &AddArgs) -> Result<AddReport, String> {
    let cwd = std::env::current_dir()
        .map_err(|e| format!("failed to resolve current directory: {e}"))?;
    run_add_in(args, &cwd)
}

/// Executes `nv add` rooted at `project_root` (loading `nativeview.toml` `[ui]` if present).
pub fn run_add_in(args: &AddArgs, project_root: &Path) -> Result<AddReport, String> {
    let manifest = NvManifest::load_for_dir(project_root).map_err(|e| e.to_string())?;
    let ui_cfg = manifest.ui.unwrap_or_else(UiSection::default);
    let target_dir = args
        .dir
        .clone()
        .unwrap_or_else(|| project_root.join(&ui_cfg.dir));

    if args.list {
        return Ok(AddReport {
            dir: target_dir,
            component_files: Vec::new(),
            mod_rs: None,
            mod_rs_created: false,
            dry_run: args.dry_run || args.diff,
            listing: Some(format_recipe_list()),
            diff_output: None,
            preset: ui_cfg.preset,
            crate_dependencies: Vec::new(),
            ui_features: Vec::new(),
            updated_items: Vec::new(),
            conflicts: Vec::new(),
            update_errors: Vec::new(),
            update_notes: Vec::new(),
        });
    }

    if args.update || args.update_all {
        return update::run_update_in(args, project_root, &ui_cfg, target_dir);
    }

    if args.components.is_empty() {
        return Err(
            "no component or block names specified; pass one or more names (for example `nv add button`) or run `nv add --list`"
                .to_owned(),
        );
    }

    // 1. Resolve all requested items and transitive `registry_dependencies`, keeping exact source.
    let resolved_items =
        resolve_items_topological_with_source(&args.components, &ui_cfg.registries, project_root)?;
    let ui_crate = detect_ui_crate_from_cargo_toml(project_root);

    // 2. Plan target files and collect crate dependencies.
    let mut targets: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    let mut item_rendered_files: Vec<(&ResolvedRegistryItem, Vec<(PathBuf, String)>)> = Vec::new();
    let mut seen_rel: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut existing_paths: Vec<PathBuf> = Vec::new();
    let mut crate_deps: BTreeSet<String> = BTreeSet::new();
    let mut ui_features: BTreeSet<String> = BTreeSet::new();

    let primitives_crate = rewrite::external_root(&ui_cfg.primitives);
    for resolved in &resolved_items {
        let item = &resolved.item;
        let builtin = resolved.is_builtin.then_some(item.kind);
        ui_features.extend(item.ui_features.iter().cloned());
        // External registries can declare dependencies that do not appear in the source.
        if !resolved.is_builtin {
            for dep in &item.crate_dependencies {
                if dep == "nativeview-primitives" {
                    if let Some(root) = primitives_crate {
                        crate_deps.insert(root.replace('_', "-"));
                    }
                } else {
                    crate_deps.insert(dep.clone());
                }
            }
        }
        let mut this_item_files = Vec::new();
        for file in &item.files {
            let rel = validate_registry_file_path(&file.path)?;
            if let Some(prev_spec) = seen_rel.get(&rel) {
                if prev_spec != &resolved.spec {
                    return Err(format!(
                        "conflicting items `{prev_spec}` and `{}` both write to `{}`; install one at a time or choose a different `--dir`",
                        resolved.spec,
                        rel.display()
                    ));
                }
                continue;
            }
            seen_rel.insert(rel.clone(), resolved.spec.clone());
            let full = target_dir.join(&rel);
            if full.exists() && !args.force && !args.diff {
                existing_paths.push(full.clone());
            }
            let rendered = render_for_app(&file.content, &ui_cfg, ui_crate, builtin);
            if resolved.is_builtin {
                rewrite::collect_nativeview_crates(&rendered, primitives_crate, &mut crate_deps);
            }
            this_item_files.push((full.clone(), rendered.clone()));
            targets.push((rel, full, rendered));
        }
        if !this_item_files.is_empty() {
            item_rendered_files.push((resolved, this_item_files));
        }
    }

    if args.diff {
        let mut diff_buf = String::new();
        for (_rel, full, content) in &targets {
            let existing = if full.exists() {
                fs::read_to_string(full).unwrap_or_default()
            } else {
                String::new()
            };
            diff_buf.push_str(&format_unified_diff(full, &existing, content));
        }
        return Ok(AddReport {
            dir: target_dir,
            component_files: targets.into_iter().map(|(_, p, _)| p).collect(),
            mod_rs: None,
            mod_rs_created: false,
            dry_run: true,
            listing: None,
            diff_output: Some(diff_buf),
            preset: ui_cfg.preset,
            crate_dependencies: crate_deps.into_iter().collect(),
            ui_features: ui_features.into_iter().collect(),
            updated_items: Vec::new(),
            conflicts: Vec::new(),
            update_errors: Vec::new(),
            update_notes: Vec::new(),
        });
    }

    if !existing_paths.is_empty() {
        let joined = existing_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "refusing to overwrite existing file(s): {joined}. Pass `--force` to overwrite or `--diff` to inspect changes."
        ));
    }

    // 3. Plan `mod.rs` updates for root dir and any subdirectories (e.g. `blocks/mod.rs`).
    let rel_paths: Vec<PathBuf> = targets.iter().map(|(rel, _, _)| rel.clone()).collect();
    let dir_mods = plan_dir_mod_entries(&target_dir, &rel_paths);
    let root_mod_path = target_dir.join("mod.rs");
    let root_mod_existed = root_mod_path.exists();
    let planned_mods = plan_mod_rs_writes(&dir_mods, &root_mod_path, &ui_cfg.preset)?;

    let root_mod_changed = planned_mods.iter().any(|(p, _)| p == &root_mod_path);

    if !args.dry_run {
        let origin_root = resolve_origin_root(project_root, &target_dir);
        if let Some(ref root) = origin_root {
            let manifest_path = root.join("nativeview.toml");
            if manifest_path.is_file() {
                let raw = fs::read_to_string(&manifest_path).map_err(|e| {
                    format!("failed to read `{}`: {e}", manifest_path.display())
                })?;
                validate_manifest_writable(&raw)?;
            }
        }
        for (_, full, content) in &targets {
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create directory `{}`: {e}", parent.display())
                })?;
            }
            write_file_checked(full, content)?;
        }
        for (mod_path, content) in &planned_mods {
            if let Some(parent) = mod_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create directory `{}`: {e}", parent.display())
                })?;
            }
            write_file_checked(mod_path, content)?;
        }
        if let Some(ref root) = origin_root {
            record_added_origins(root, ui_crate, &item_rendered_files)?;
        }
    }

    Ok(AddReport {
        dir: target_dir,
        component_files: targets.into_iter().map(|(_, p, _)| p).collect(),
        mod_rs: root_mod_changed.then_some(root_mod_path),
        mod_rs_created: !root_mod_existed,
        dry_run: args.dry_run,
        listing: None,
        diff_output: None,
        preset: ui_cfg.preset,
        crate_dependencies: crate_deps.into_iter().collect(),
        ui_features: ui_features.into_iter().collect(),
        updated_items: Vec::new(),
        conflicts: Vec::new(),
        update_errors: Vec::new(),
        update_notes: Vec::new(),
    })
}

fn report_update_issues(report: &AddReport) -> bool {
    let mut failed = false;
    if !report.conflicts.is_empty() {
        let total: usize = report.conflicts.iter().map(|c| c.count).sum();
        eprintln!(
            "merge conflicts detected ({total} conflict(s) across {} file(s)):",
            report.conflicts.len()
        );
        for c in &report.conflicts {
            eprintln!("  {} ({} conflict(s))", c.path.display(), c.count);
        }
        eprintln!("Resolve the `<<<<<<< local` / `>>>>>>> upstream` markers manually.");
        failed = true;
    }
    if !report.update_errors.is_empty() {
        eprintln!("update errors ({}):", report.update_errors.len());
        for err in &report.update_errors {
            eprintln!("  {err}");
        }
        failed = true;
    }
    failed
}

/// Built-in components already depend on the UI crate, which re-exports its exact
/// primitives version. Blocks and external registries keep their own dependencies.
fn primitives_path<'a>(
    ui: &'a UiSection,
    ui_crate: &str,
    builtin: Option<RegistryItemKind>,
) -> &'a str {
    if builtin == Some(RegistryItemKind::Component) && ui.primitives == DEFAULT_UI_PRIMITIVES {
        match ui_crate {
            DEFAULT_UI_CRATE => "nativeview_ui::primitives",
            _ => "nativeview::primitives",
        }
    } else {
        &ui.primitives
    }
}

/// Apply the same app configuration to installs, Studio copies and three-way update bases.
/// Resolve custom primitives before rewriting subcrates for the umbrella crate.
#[doc(hidden)]
pub fn render_for_app(
    source: &str,
    ui: &UiSection,
    ui_crate: &str,
    builtin: Option<RegistryItemKind>,
) -> String {
    let primitives = primitives_path(ui, ui_crate, builtin);
    let mut out = if primitives != DEFAULT_UI_PRIMITIVES && source.contains(DEFAULT_UI_PRIMITIVES) {
        rewrite::rewrite_ident_path(source, DEFAULT_UI_PRIMITIVES, primitives)
    } else {
        source.to_owned()
    };
    if out.contains("{{UI_PRESET}}") {
        out = out.replace("{{UI_PRESET}}", &ui.preset);
    }
    if builtin.is_some() && ui_crate != DEFAULT_UI_CRATE {
        out = rewrite_subcrates_for_ui_crate(&out, ui_crate);
    }
    out
}

fn write_file_checked(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("failed to write `{}`: {e}", path.display()))
}
