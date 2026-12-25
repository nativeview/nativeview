//! `nv add` — shadcn-class copy-in component, block, and open-registry installer.
//!
//! Reads optional `[ui]` and `[ui.registries]` configuration from `nativeview.toml`, resolves
//! built-in items, `@namespace/item` aliases, local directories/JSON files, and HTTP(S) registry
//! URLs, installs transitive `registry_dependencies` in topological order, supports `--diff`,
//! and maintains duplicate-free `mod.rs` (including `blocks/mod.rs`).

pub mod diff;
mod recipe_embed;
pub mod recipes;
pub mod registry;
mod rewrite;
mod transform;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;

use crate::manifest::{NvManifest, UiSection, DEFAULT_UI_PRIMITIVES};

use self::recipes::BUILTIN_RECIPES;
use self::registry::{
    format_unified_diff, resolve_items_topological, validate_registry_file_path, RegistryItemKind,
};

/// CLI arguments for `nv add`.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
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
}

/// CLI entrypoint for `nv add`.
pub fn cmd_add(args: AddArgs) {
    match run_add(&args) {
        Ok(report) => {
            if let Some(listing) = report.listing {
                print!("{listing}");
                return;
            }
            if let Some(diff) = report.diff_output {
                print!("{diff}");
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
        });
    }

    if args.components.is_empty() {
        return Err(
            "no component or block names specified; pass one or more names (for example `nv add button`) or run `nv add --list`"
                .to_owned(),
        );
    }

    // 1. Resolve all requested items and transitive `registry_dependencies`.
    let items = resolve_items_topological(&args.components, &ui_cfg.registries, project_root)?;

    // 2. Plan target files and collect crate dependencies.
    let mut targets: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    let mut seen_rel: BTreeSet<PathBuf> = BTreeSet::new();
    let mut existing_paths: Vec<PathBuf> = Vec::new();
    let mut crate_deps: BTreeSet<String> = BTreeSet::new();
    let mut ui_features: BTreeSet<String> = BTreeSet::new();

    let custom_primitives = ui_cfg.primitives != DEFAULT_UI_PRIMITIVES;
    for item in &items {
        for feat in &item.ui_features {
            ui_features.insert(feat.clone());
        }
        for dep in &item.crate_dependencies {
            if custom_primitives && dep == "nativeview-primitives" {
                let root = ui_cfg
                    .primitives
                    .trim_start_matches("::")
                    .split("::")
                    .next()
                    .unwrap_or_default();
                if !root.is_empty() && !matches!(root, "crate" | "self" | "super") {
                    crate_deps.insert(root.replace('_', "-"));
                }
            } else {
                crate_deps.insert(dep.clone());
            }
        }
        for file in &item.files {
            let rel = validate_registry_file_path(&file.path)?;
            if !seen_rel.insert(rel.clone()) {
                continue;
            }
            let full = target_dir.join(&rel);
            if full.exists() && !args.force && !args.diff {
                existing_paths.push(full.clone());
            }
            let rendered = apply_ui_config_to_source(&file.content, &ui_cfg);
            targets.push((rel, full, rendered));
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
    //    Subdirectories that ship their own `mod.rs` (such as multi-file `sheet/` or `slider/`)
    //    are registered in `target_dir/mod.rs` without generating or overwriting their `mod.rs`.
    let owned_mod_dirs: BTreeSet<PathBuf> = targets
        .iter()
        .filter_map(|(rel, _, _)| {
            (rel.file_name().and_then(|s| s.to_str()) == Some("mod.rs"))
                .then(|| rel.parent().map(|p| target_dir.join(p)))
                .flatten()
        })
        .collect();

    let mut dir_mods: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for (rel, _, _) in &targets {
        if rel.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let stem = rel
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        if stem.is_empty() {
            continue;
        }
        match rel.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                let sub_dir = target_dir.join(parent);
                if stem != "mod" && !owned_mod_dirs.contains(&sub_dir) {
                    dir_mods.entry(sub_dir).or_default().push(stem);
                }
                if let Some(top) = parent.components().next() {
                    dir_mods
                        .entry(target_dir.clone())
                        .or_default()
                        .push(top.as_os_str().to_string_lossy().into_owned());
                }
            }
            _ => {
                if stem != "mod" {
                    dir_mods.entry(target_dir.clone()).or_default().push(stem);
                }
            }
        }
    }

    let root_mod_path = target_dir.join("mod.rs");
    let root_mod_existed = root_mod_path.exists();
    let mut planned_mods: Vec<(PathBuf, String)> = Vec::new();
    for (dir_path, names) in &dir_mods {
        let mod_path = dir_path.join("mod.rs");
        let existing_mod = if mod_path.exists() {
            Some(
                fs::read_to_string(&mod_path)
                    .map_err(|e| format!("failed to read `{}`: {e}", mod_path.display()))?,
            )
        } else {
            None
        };
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut next_mod = update_mod_rs(existing_mod.as_deref(), &refs);
        if mod_path == root_mod_path {
            next_mod = upsert_ui_preset_const(&next_mod, &ui_cfg.preset);
        }
        if existing_mod.as_deref() != Some(next_mod.as_str()) {
            planned_mods.push((mod_path, next_mod));
        }
    }

    let root_mod_changed = planned_mods.iter().any(|(p, _)| p == &root_mod_path);

    if !args.dry_run {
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
    })
}

/// Applies `[ui].primitives` crate-path rewriting and optional `{{UI_PRESET}}` substitution to
/// generated Rust source.
fn apply_ui_config_to_source(source: &str, ui_cfg: &UiSection) -> String {
    let mut out = if ui_cfg.primitives != DEFAULT_UI_PRIMITIVES {
        rewrite_primitives_path(source, &ui_cfg.primitives)
    } else {
        source.to_owned()
    };
    if out.contains("{{UI_PRESET}}") {
        out = out.replace("{{UI_PRESET}}", &ui_cfg.preset);
    }
    out
}

/// Rewrites `nativeview_primitives::` module paths to `<custom_path>::` using `proc_macro2` token
/// spans (preserving string literals, comments, and nested paths).
fn rewrite_primitives_path(source: &str, custom_path: &str) -> String {
    rewrite::rewrite_ident_path(source, "nativeview_primitives", custom_path)
}

/// Inserts or updates `pub const UI_PRESET: &str = "<preset>";` in the root UI `mod.rs` without
/// duplicating the constant across repeated `nv add` runs.
fn upsert_ui_preset_const(mod_src: &str, preset: &str) -> String {
    let escaped = preset.replace('\\', "\\\\").replace('"', "\\\"");
    let target_line = format!("pub const UI_PRESET: &str = \"{escaped}\";");
    let mut replaced = false;
    let mut lines: Vec<String> = Vec::new();
    for line in mod_src.lines() {
        if line.trim_start().starts_with("pub const UI_PRESET:") {
            lines.push(target_line.clone());
            replaced = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    if replaced {
        let mut out = lines.join("\n");
        out.push('\n');
        return out;
    }
    // Insert right after leading `//!` doc comments and blank lines.
    let mut insert_at = 0usize;
    while insert_at < lines.len()
        && (lines[insert_at].trim_start().starts_with("//!") || lines[insert_at].trim().is_empty())
    {
        insert_at += 1;
    }
    lines.insert(
        insert_at,
        "/// Active design-system preset configured in `nativeview.toml` (`[ui].preset`).".to_owned(),
    );
    lines.insert(insert_at + 1, target_line);
    lines.insert(insert_at + 2, String::new());
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn write_file_checked(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("failed to write `{}`: {e}", path.display()))
}

/// Inserts `pub mod <name>;` declarations into `mod.rs` without duplicating existing module lines.
pub fn update_mod_rs(existing: Option<&str>, added: &[&str]) -> String {
    let mut existing_mods: BTreeSet<String> = BTreeSet::new();
    let mut out = match existing {
        Some(src) => {
            for line in src.lines() {
                if let Some(name) = extract_mod_decl_name(line) {
                    existing_mods.insert(name.to_owned());
                }
            }
            let mut s = src.to_owned();
            if !s.is_empty() && !s.ends_with('\n') {
                s.push('\n');
            }
            s
        }
        None => String::from("//! Local UI component recipes generated by `nv add`.\n\n"),
    };

    let mut missing: Vec<&str> = added
        .iter()
        .copied()
        .filter(|name| !existing_mods.contains(*name))
        .collect();
    missing.sort_unstable();
    missing.dedup();

    for name in missing {
        out.push_str(&format!("pub mod {name};\n"));
    }

    out
}

/// Extracts `<name>` from a module declaration line such as `pub mod button;` or `mod button;`.
fn extract_mod_decl_name(line: &str) -> Option<&str> {
    let without_comment = line.split("//").next().unwrap_or("").trim();
    let rest = without_comment.strip_suffix(';')?.trim();
    let after_mod = if let Some(r) = rest.strip_prefix("pub ") {
        let r = r.trim_start();
        if let Some(after_paren) = r.strip_prefix('(') {
            let close = after_paren.find(')')?;
            after_paren[close + 1..].trim_start().strip_prefix("mod ")?
        } else {
            r.strip_prefix("mod ")?
        }
    } else if let Some(after_pub_paren) = rest.strip_prefix("pub(") {
        let close = after_pub_paren.find(')')?;
        after_pub_paren[close + 1..]
            .trim_start()
            .strip_prefix("mod ")?
    } else {
        rest.strip_prefix("mod ")?
    };
    let ident = after_mod.trim();
    if !ident.is_empty() && ident.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Some(ident)
    } else {
        None
    }
}
