//! `nv add` — shadcn-style copy-in component recipe generator.
//!
//! Copies self-contained Rust source files combining `nativeview_style::recipe!`, `tw!(...)`,
//! and thin wrappers over `nativeview_ui` / `nativeview_view` into a project directory (default
//! `src/ui`) while maintaining a duplicate-free `mod.rs`.

pub mod recipes;
mod templates_core;
mod templates_overlay;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;

use self::recipes::{find_recipe, suggest_recipe, ComponentRecipe, BUILTIN_RECIPES};

/// CLI arguments for `nv add`.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
pub struct AddArgs {
    /// Component recipe names to copy into the target directory (for example `button card`).
    #[arg(value_name = "COMPONENT")]
    pub components: Vec<String>,
    /// List all built-in copy-in component recipes with descriptions.
    #[arg(long, default_value_t = false)]
    pub list: bool,
    /// Target directory where component files and `mod.rs` are written.
    #[arg(long, default_value = "src/ui")]
    pub dir: PathBuf,
    /// Overwrite existing component files if they already exist.
    #[arg(long, default_value_t = false)]
    pub force: bool,
    /// Show which files would be written or updated without modifying disk.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
}

/// Summary of a completed (or dry-run) `nv add` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddReport {
    /// Output directory targeted by the command.
    pub dir: PathBuf,
    /// Component files created or overwritten (or planned under `--dry-run`).
    pub component_files: Vec<PathBuf>,
    /// Path to the created or updated `mod.rs` file (when changed or planned).
    pub mod_rs: Option<PathBuf>,
    /// Whether `mod.rs` was newly created (`true`) vs updated (`false`).
    pub mod_rs_created: bool,
    /// Whether `--dry-run` prevented disk writes.
    pub dry_run: bool,
    /// Rendered `--list` table when `args.list` was set.
    pub listing: Option<String>,
}

/// CLI entrypoint for `nv add`.
pub fn cmd_add(args: AddArgs) {
    match run_add(&args) {
        Ok(report) => {
            if let Some(listing) = report.listing {
                print!("{listing}");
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
        }
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

/// Formats the built-in component recipe catalog for `nv add --list`.
pub fn format_recipe_list() -> String {
    let width = BUILTIN_RECIPES
        .iter()
        .map(|r| r.name.len())
        .max()
        .unwrap_or(0);
    let mut out = String::from("Available component recipes:\n\n");
    for recipe in BUILTIN_RECIPES {
        out.push_str(&format!(
            "  {:<width$}  {}\n",
            recipe.name,
            recipe.description,
            width = width
        ));
    }
    out.push_str("\nUsage: nv add <component...> [--dir src/ui] [--force] [--dry-run]\n");
    out
}

/// Executes `nv add` without exiting the process, returning a structured [`AddReport`].
pub fn run_add(args: &AddArgs) -> Result<AddReport, String> {
    if args.list {
        return Ok(AddReport {
            dir: args.dir.clone(),
            component_files: Vec::new(),
            mod_rs: None,
            mod_rs_created: false,
            dry_run: args.dry_run,
            listing: Some(format_recipe_list()),
        });
    }

    if args.components.is_empty() {
        return Err(
            "no component names specified; pass one or more names (for example `nv add button`) or run `nv add --list`"
                .to_owned(),
        );
    }

    // 1. Validate and deduplicate requested recipes before touching disk.
    let mut selected: Vec<&'static ComponentRecipe> = Vec::new();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    for raw in &args.components {
        let trimmed = raw.trim();
        let Some(recipe) = find_recipe(trimmed) else {
            let suggestion = suggest_recipe(trimmed)
                .map(|cand| format!(" Did you mean '{cand}'?"))
                .unwrap_or_default();
            return Err(format!(
                "unknown component '{raw}'.{suggestion} Run `nv add --list` to see available recipes."
            ));
        };
        if seen.insert(recipe.name) {
            selected.push(recipe);
        }
    }

    // 2. Check overwrite safety before writing any files.
    let mut targets: Vec<(PathBuf, &'static ComponentRecipe)> = Vec::with_capacity(selected.len());
    let mut existing_paths: Vec<PathBuf> = Vec::new();
    for recipe in &selected {
        let path = args.dir.join(format!("{}.rs", recipe.name));
        if path.exists() && !args.force {
            existing_paths.push(path.clone());
        }
        targets.push((path, *recipe));
    }

    if !existing_paths.is_empty() {
        let joined = existing_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "refusing to overwrite existing file(s): {joined}. Pass `--force` to overwrite."
        ));
    }

    // 3. Plan `mod.rs` creation or update without duplicating existing `pub mod` lines.
    let mod_rs_path = args.dir.join("mod.rs");
    let existing_mod = if mod_rs_path.exists() {
        Some(
            fs::read_to_string(&mod_rs_path)
                .map_err(|e| format!("failed to read `{}`: {e}", mod_rs_path.display()))?,
        )
    } else {
        None
    };
    let added_names: Vec<&str> = selected.iter().map(|r| r.name).collect();
    let next_mod = update_mod_rs(existing_mod.as_deref(), &added_names);
    let mod_changed = existing_mod.as_deref() != Some(next_mod.as_str());

    if !args.dry_run {
        fs::create_dir_all(&args.dir)
            .map_err(|e| format!("failed to create directory `{}`: {e}", args.dir.display()))?;
        for (path, recipe) in &targets {
            write_file_checked(path, recipe.source)?;
        }
        if mod_changed {
            write_file_checked(&mod_rs_path, &next_mod)?;
        }
    }

    Ok(AddReport {
        dir: args.dir.clone(),
        component_files: targets.into_iter().map(|(p, _)| p).collect(),
        mod_rs: mod_changed.then_some(mod_rs_path),
        mod_rs_created: existing_mod.is_none(),
        dry_run: args.dry_run,
        listing: None,
    })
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
