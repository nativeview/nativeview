//! `cargo xtask docs sync [--check] [-p <pkg>]` — single-source crate `README.md` generator.
//!
//! Extracts each publishable crate's top-level `//!` rustdoc from `src/lib.rs` (or `src/main.rs`
//! for binary-only crates), strips rustdoc-only `# ` hidden lines inside Rust code blocks,
//! rewrites Rust intra-doc links to `docs.rs` / `doc.rust-lang.org`, expands themed docs SVGs
//! into dark + light `<picture>` image sets, and renders a clean `README.md` with badges.

mod markdown;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;

pub use markdown::transform_rustdoc_to_markdown_with_publish;

/// Marker line placed at the top of every synced crate `README.md`.
pub const GENERATED_HEADER: &str =
    "<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->";

/// Subcommands under `cargo xtask docs`.
#[derive(Subcommand, Debug, Clone)]
pub enum DocsAction {
    /// Sync publishable crate `README.md` files from crate-level `//!` rustdoc (`src/lib.rs`).
    Sync {
        /// Verify every migrated crate's `README.md` matches its `src/lib.rs` without writing.
        #[arg(long, default_value_t = false)]
        check: bool,
        /// Fail if any publishable crate still uses `include_str!("../README.md")`.
        #[arg(long, default_value_t = false)]
        require_all: bool,
        /// Limit sync/check to a single workspace package name (e.g. `-p nativeview`).
        #[arg(long, short = 'p')]
        package: Option<String>,
    },
}

/// Discovered metadata for a workspace crate participating in `docs sync`.
#[derive(Debug, Clone)]
pub struct CrateDocMeta {
    /// Cargo package name (e.g. `nativeview-store`).
    pub name: String,
    /// Library target identifier used in `docs.rs` URLs (e.g. `nv_runtime`).
    pub lib_name: String,
    /// Workspace-relative crate directory (e.g. `packages/core/store`).
    pub rel_dir: String,
    /// Workspace-relative entry source file (`src/lib.rs` or `src/main.rs`).
    pub entry_rel: String,
    /// Workspace-relative `README.md` path.
    pub readme_rel: String,
    /// Whether the crate is publishable to crates.io (`publish != false`).
    pub is_publishable: bool,
    /// Optional colocated `nativeview.org/docs/modules/<slug>` slug when `docs/index.mdx` exists.
    pub module_docs_slug: Option<String>,
}

/// Entrypoint for `cargo xtask docs`.
pub fn cmd_docs(action: DocsAction) {
    let result = match action {
        DocsAction::Sync {
            check,
            require_all,
            package,
        } => run_docs_sync(Path::new("."), check, require_all, package.as_deref()),
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

/// Runs `docs sync` or `docs sync --check` across publishable workspace crates.
pub fn run_docs_sync(
    workspace_root: &Path,
    check: bool,
    require_all: bool,
    only_package: Option<&str>,
) -> Result<(), String> {
    let crates = discover_publishable_crates(workspace_root)?;
    let siblings: HashMap<&str, (&str, &str)> = crates
        .iter()
        .filter(|c| c.is_publishable)
        .map(|c| (c.lib_name.as_str(), (c.name.as_str(), c.lib_name.as_str())))
        .collect();
    let mut synced = 0usize;
    let mut skipped_legacy = Vec::new();
    let mut drifted = Vec::new();
    let mut matched = false;

    for meta in &crates {
        if let Some(filter) = only_package {
            if meta.name != filter {
                continue;
            }
            matched = true;
        }

        let entry_path = workspace_root.join(&meta.entry_rel);
        let src = fs::read_to_string(&entry_path)
            .map_err(|e| format!("read {}: {e}", entry_path.display()))?;

        if has_legacy_readme_include(&src) {
            if meta.is_publishable {
                skipped_legacy.push(meta.name.clone());
            }
            continue;
        }
        if !meta.is_publishable && meta.module_docs_slug.is_none() {
            continue;
        }

        let raw_doc = extract_crate_inner_doc(&src);
        if raw_doc.trim().is_empty() {
            return Err(format!(
                "{} ({}) has empty crate-level `//!` docs",
                meta.name, meta.entry_rel
            ));
        }

        let expected = render_readme(meta, &raw_doc, &siblings);
        let readme_path = workspace_root.join(&meta.readme_rel);
        let current = fs::read_to_string(&readme_path).unwrap_or_default();

        if current != expected {
            if check {
                drifted.push(meta.readme_rel.clone());
            } else {
                fs::write(&readme_path, &expected)
                    .map_err(|e| format!("write {}: {e}", readme_path.display()))?;
            }
        }
        synced += 1;
    }

    if let Some(filter) = only_package {
        if !matched {
            return Err(format!("publishable crate `{filter}` not found in workspace"));
        }
    }

    if require_all && !skipped_legacy.is_empty() {
        return Err(format!(
            "{} publishable crate(s) still use `include_str!(\"../README.md\")`: {}",
            skipped_legacy.len(),
            skipped_legacy.join(", ")
        ));
    }

    if !drifted.is_empty() {
        return Err(format!(
            "{} crate README(s) out of sync with `src/lib.rs` (run `cargo xtask docs sync`):\n  - {}",
            drifted.len(),
            drifted.join("\n  - ")
        ));
    }

    let mode = if check { "checked" } else { "synced" };
    println!(
        "docs sync: {mode} {synced} publishable crate(s); {} unmigrated remaining.",
        skipped_legacy.len()
    );
    Ok(())
}

/// Discovers every workspace crate without `publish = false`.
pub fn discover_publishable_crates(workspace_root: &Path) -> Result<Vec<CrateDocMeta>, String> {
    let root_toml_path = workspace_root.join("Cargo.toml");
    let root_text = fs::read_to_string(&root_toml_path)
        .map_err(|e| format!("read {}: {e}", root_toml_path.display()))?;
    let root_val: toml::Value = toml::from_str(&root_text)
        .map_err(|e| format!("parse {}: {e}", root_toml_path.display()))?;

    let members = root_val
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "missing [workspace].members in Cargo.toml".to_owned())?;

    let mut out = Vec::new();
    for m in members {
        let Some(rel_dir) = m.as_str() else {
            continue;
        };
        let manifest_path = workspace_root.join(rel_dir).join("Cargo.toml");
        let Ok(manifest_text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(val) = toml::from_str::<toml::Value>(&manifest_text) else {
            continue;
        };
        let Some(pkg) = val.get("package").and_then(toml::Value::as_table) else {
            continue;
        };
        let is_publishable = pkg.get("publish").and_then(toml::Value::as_bool) != Some(false);
        let module_docs_slug = rel_dir
            .strip_prefix("packages/modules/")
            .filter(|rest| !rest.contains('/'))
            .filter(|_| workspace_root.join(rel_dir).join("docs/index.mdx").exists())
            .map(str::to_owned);
        if !is_publishable && module_docs_slug.is_none() {
            continue;
        }
        let Some(name) = pkg.get("name").and_then(toml::Value::as_str) else {
            continue;
        };
        let lib_name = val
            .get("lib")
            .and_then(|l| l.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| name.replace('-', "_"));
        let lib_path = val
            .get("lib")
            .and_then(|l| l.get("path"))
            .and_then(toml::Value::as_str);

        let entry_rel = if let Some(lp) = lib_path {
            format!("{rel_dir}/{lp}")
        } else if workspace_root.join(rel_dir).join("src/lib.rs").exists() {
            format!("{rel_dir}/src/lib.rs")
        } else {
            format!("{rel_dir}/src/main.rs")
        };

        let readme_file = pkg
            .get("readme")
            .and_then(toml::Value::as_str)
            .unwrap_or("README.md");
        let readme_rel = PathBuf::from(rel_dir)
            .join(readme_file)
            .to_string_lossy()
            .replace('\\', "/");

        out.push(CrateDocMeta {
            name: name.to_owned(),
            lib_name,
            rel_dir: rel_dir.to_owned(),
            entry_rel,
            readme_rel,
            is_publishable,
            module_docs_slug,
        });
    }
    Ok(out)
}

/// Returns `true` if `src` still embeds `README.md` via `include_str!("../README.md")`.
pub fn has_legacy_readme_include(src: &str) -> bool {
    src.contains("include_str!(\"../README.md\")")
}

/// Extracts the leading crate-level `//!` doc comment block from a Rust entry file.
pub fn extract_crate_inner_doc(src: &str) -> String {
    let mut lines = Vec::new();
    let mut started = false;
    for raw_line in src.lines() {
        let trimmed = raw_line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("//!") {
            started = true;
            let content = rest.strip_prefix(' ').unwrap_or(rest);
            lines.push(content.trim_end());
        } else if !started && (trimmed.is_empty() || trimmed.starts_with("#![")) {
            continue;
        } else if started && trimmed.is_empty() {
            break;
        } else {
            break;
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Renders a complete crates.io / GitHub `README.md` from a crate's metadata and `//!` rustdoc,
/// resolving cross-crate intra-doc links against workspace `siblings`.
pub fn render_readme(
    meta: &CrateDocMeta,
    raw_doc: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let transformed = markdown::transform_rustdoc_to_markdown_with_publish(
        raw_doc,
        &meta.name,
        &meta.lib_name,
        meta.is_publishable,
        siblings,
    );
    let mut out = String::with_capacity(transformed.len() + 512);
    out.push_str(GENERATED_HEADER);
    out.push_str("\n\n");
    out.push_str(&format!("# `{}`\n\n", meta.name));
    if meta.is_publishable {
        out.push_str(&format!(
            "[![crates.io](https://img.shields.io/crates/v/{name}.svg)](https://crates.io/crates/{name})\n\
             [![docs.rs](https://docs.rs/{name}/badge.svg)](https://docs.rs/{name})\n\
             [![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)\n\n",
            name = meta.name,
        ));
    } else {
        out.push_str(
            "[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)\n\
             [![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)\n\n",
        );
    }

    let docs_url = match meta.module_docs_slug.as_deref() {
        Some(slug) => format!("https://nativeview.org/docs/modules/{slug}"),
        None => "https://nativeview.org/docs".to_owned(),
    };

    if meta.name == "nativeview" {
        out.push_str(
            "[Website](https://nativeview.org) · [Documentation](https://nativeview.org/docs) · [Live Examples](https://nativeview.org/examples) · [API Reference](https://docs.rs/nativeview)\n\n",
        );
    } else if meta.is_publishable {
        out.push_str(&format!(
            "Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.\n\n\
             [Docs]({docs_url}) · [API Reference](https://docs.rs/{name}) · [Repository](https://github.com/nativeview/nativeview/tree/main/{dir})\n\n",
            name = meta.name,
            dir = meta.rel_dir,
        ));
    } else {
        out.push_str(&format!(
            "Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.\n\n\
             [Module Docs]({docs_url}) · [Repository](https://github.com/nativeview/nativeview/tree/main/{dir})\n\n",
            dir = meta.rel_dir,
        ));
    }

    out.push_str(transformed.trim());
    out.push_str("\n\n## License\n\nLicensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_leading_inner_doc_and_skips_leading_attrs() {
        let src = "#![allow(dead_code)]\n//! Title line\n//!\n//! Body with [`Foo`].\n\npub struct Foo;\n";
        assert_eq!(extract_crate_inner_doc(src), "Title line\n\nBody with [`Foo`].");
    }
}
