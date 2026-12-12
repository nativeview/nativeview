//! Open, versioned registry protocol (`schema_version = 1`) for `nv add`.
//!
//! Supports:
//! - Built-in registry items (components and multi-file blocks)
//! - Local directory / JSON file registries (`./path/to/registry` or `./item.json`)
//! - Named `@namespace/item` registries configured under `[ui.registries]` in `nativeview.toml`
//!   (supporting `{name}` URL templates like shadcn v3 registries)
//! - Direct HTTP/HTTPS item URLs (`https://.../item.json`)
//! - Topological resolution of transitive `registry_dependencies` with cycle detection

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::recipes::{find_builtin_item, suggest_item};

/// Current registry item schema version.
pub const REGISTRY_SCHEMA_VERSION: u32 = 1;

/// Category of an installable registry item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum RegistryItemKind {
    /// Single UI control or compound component.
    #[default]
    Component,
    /// Multi-component page or layout block (e.g. `auth-card`, `sidebar-shell`).
    Block,
    /// Design token / CSS theme pack.
    Theme,
    /// Standalone `recipe!` skin override.
    Recipe,
}

impl RegistryItemKind {
    /// Canonical lowercase label for CLI listings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Block => "block",
            Self::Theme => "theme",
            Self::Recipe => "recipe",
        }
    }
}

/// One generated file inside a [`RegistryItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryFile {
    /// Path relative to the target UI directory (e.g. `"button.rs"` or `"blocks/auth_card.rs"`).
    pub path: String,
    /// Complete Rust (or CSS) source contents.
    pub content: String,
}

/// Versioned registry item manifest (`schema_version = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryItem {
    /// Schema version (defaults to [`REGISTRY_SCHEMA_VERSION`]).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Canonical lowercase item name (e.g. `"dialog"`, `"auth-card"`).
    pub name: String,
    /// Item category (`component`, `block`, `theme`, `recipe`).
    #[serde(default)]
    pub kind: RegistryItemKind,
    /// Concise one-line description shown by `nv add --list`.
    #[serde(default)]
    pub description: String,
    /// Other registry item specs required by this item (installed first in topological order).
    #[serde(default)]
    pub registry_dependencies: Vec<String>,
    /// Cargo crate names this item imports (surfaced as hints after installation).
    #[serde(default)]
    pub crate_dependencies: Vec<String>,
    /// Files written into the target UI directory.
    pub files: Vec<RegistryFile>,
}

const fn default_schema_version() -> u32 {
    REGISTRY_SCHEMA_VERSION
}

/// Optional multi-item registry index (`registry.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryIndex {
    /// Schema version.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Registry display name.
    #[serde(default)]
    pub name: String,
    /// Items provided by this registry.
    pub items: Vec<RegistryItem>,
}

/// Validates that a registry file's relative path stays strictly inside the target UI directory.
pub fn validate_registry_file_path(rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(format!("invalid registry file path '{rel}': must be relative"));
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        match comp {
            std::path::Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "invalid registry file path '{rel}': parent traversal and prefixes are forbidden"
                ));
            }
        }
    }
    Ok(path)
}

/// Loads one [`RegistryItem`] from a built-in name, `@namespace/item`, local file/dir, or HTTP(S)
/// URL.
pub fn load_registry_item(
    spec: &str,
    registries: &BTreeMap<String, String>,
    project_root: &Path,
) -> Result<RegistryItem, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("empty component/registry spec".to_owned());
    }

    // 1. Direct HTTP(S) URL
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return fetch_remote_item(trimmed);
    }

    // 2. Direct local `.json` file path
    if trimmed.ends_with(".json") && (trimmed.starts_with('.') || trimmed.starts_with('/')) {
        let p = resolve_local_path(trimmed, project_root);
        return parse_item_file(&p);
    }

    // 3. Named `@namespace/item` alias configured in `[ui.registries]`
    if let Some(rest) = trimmed.strip_prefix('@') {
        let Some((ns_name, item_name)) = rest.split_once('/') else {
            return Err(format!(
                "invalid namespaced spec '{trimmed}' (expected '@namespace/item')"
            ));
        };
        let ns_key = format!("@{ns_name}");
        let Some(template) = registries.get(&ns_key) else {
            return Err(format!(
                "unknown registry namespace '{ns_key}'; configure it under `[ui.registries]` in nativeview.toml"
            ));
        };
        return load_from_registry_target(template, item_name, project_root);
    }

    // 4. Built-in default registry
    if let Some(item) = find_builtin_item(trimmed) {
        return Ok(item);
    }

    let suggestion = suggest_item(trimmed)
        .map(|cand| format!(" Did you mean '{cand}'?"))
        .unwrap_or_default();
    Err(format!(
        "unknown component or block '{trimmed}'.{suggestion} Run `nv add --list` to see available items."
    ))
}

fn load_from_registry_target(
    target: &str,
    item_name: &str,
    project_root: &Path,
) -> Result<RegistryItem, String> {
    if target.contains("{name}") {
        let expanded = target.replace("{name}", item_name);
        if expanded.starts_with("http://") || expanded.starts_with("https://") {
            return fetch_remote_item(&expanded);
        }
        return parse_item_file(&resolve_local_path(&expanded, project_root));
    }

    if target.starts_with("http://") || target.starts_with("https://") {
        let base = target.trim_end_matches('/');
        let url = format!("{base}/{item_name}.json");
        return fetch_remote_item(&url);
    }

    let base_dir = resolve_local_path(target, project_root);
    let direct_file = base_dir.join(format!("{item_name}.json"));
    if direct_file.is_file() {
        return parse_item_file(&direct_file);
    }
    let index_file = base_dir.join("registry.json");
    if index_file.is_file() {
        let raw = fs::read_to_string(&index_file)
            .map_err(|e| format!("failed to read {}: {e}", index_file.display()))?;
        let index: RegistryIndex = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid registry index {}: {e}", index_file.display()))?;
        return index
            .items
            .into_iter()
            .find(|it| it.name.eq_ignore_ascii_case(item_name))
            .ok_or_else(|| {
                format!(
                    "item '{item_name}' not found in registry index {}",
                    index_file.display()
                )
            });
    }
    Err(format!(
        "item '{item_name}' not found under local registry '{}'",
        base_dir.display()
    ))
}

fn resolve_local_path(raw: &str, project_root: &Path) -> PathBuf {
    let stripped = raw.strip_prefix("file://").unwrap_or(raw);
    let p = PathBuf::from(stripped);
    if p.is_absolute() {
        p
    } else {
        project_root.join(p)
    }
}

fn parse_item_file(path: &Path) -> Result<RegistryItem, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read registry item {}: {e}", path.display()))?;
    parse_item_json(&raw, &path.display().to_string())
}

fn fetch_remote_item(url: &str) -> Result<RegistryItem, String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "15", url])
        .output()
        .map_err(|e| format!("failed to invoke curl for {url}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("failed to fetch registry item {url}: {}", stderr.trim()));
    }
    let raw = String::from_utf8(output.stdout)
        .map_err(|e| format!("non-UTF-8 registry response from {url}: {e}"))?;
    parse_item_json(&raw, url)
}

/// Parses and validates a single [`RegistryItem`] JSON payload.
pub fn parse_item_json(raw: &str, source: &str) -> Result<RegistryItem, String> {
    let item: RegistryItem =
        serde_json::from_str(raw).map_err(|e| format!("invalid registry item {source}: {e}"))?;
    if item.schema_version != REGISTRY_SCHEMA_VERSION {
        return Err(format!(
            "unsupported registry schema_version {} in {source} (expected {REGISTRY_SCHEMA_VERSION})",
            item.schema_version
        ));
    }
    if item.name.trim().is_empty() {
        return Err(format!("registry item {source} has an empty name"));
    }
    if item.files.is_empty() {
        return Err(format!("registry item '{}' ({source}) contains no files", item.name));
    }
    for f in &item.files {
        validate_registry_file_path(&f.path)?;
    }
    Ok(item)
}

/// Resolves a list of requested specs plus all transitive `registry_dependencies` in topological
/// dependency-first order, detecting cycles and deduplicating repeated items.
pub fn resolve_items_topological(
    specs: &[String],
    registries: &BTreeMap<String, String>,
    project_root: &Path,
) -> Result<Vec<RegistryItem>, String> {
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut visiting: Vec<String> = Vec::new();
    let mut out: Vec<RegistryItem> = Vec::new();

    for spec in specs {
        visit_spec(
            spec,
            registries,
            project_root,
            &mut visited,
            &mut visiting,
            &mut out,
        )?;
    }
    Ok(out)
}

fn visit_spec(
    spec: &str,
    registries: &BTreeMap<String, String>,
    project_root: &Path,
    visited: &mut BTreeSet<String>,
    visiting: &mut Vec<String>,
    out: &mut Vec<RegistryItem>,
) -> Result<(), String> {
    let key = spec.trim().to_ascii_lowercase();
    if visited.contains(&key) {
        return Ok(());
    }
    if visiting.contains(&key) {
        return Err(format!("cyclic registry dependency detected involving '{spec}'"));
    }
    visiting.push(key.clone());
    let item = load_registry_item(spec, registries, project_root)?;
    for dep in &item.registry_dependencies {
        visit_spec(dep, registries, project_root, visited, visiting, out)?;
    }
    visiting.pop();
    if visited.insert(item.name.to_ascii_lowercase()) {
        visited.insert(key);
        out.push(item);
    }
    Ok(())
}

/// Formats a compact line-by-line unified diff between `existing` and `incoming` for `nv add --diff`.
pub fn format_simple_diff(path: &Path, existing: &str, incoming: &str) -> String {
    if existing == incoming {
        return format!("--- {}\n(unchanged)\n", path.display());
    }
    let mut out = format!("--- {} (local)\n+++ {} (registry)\n", path.display(), path.display());
    let old_lines: Vec<&str> = existing.lines().collect();
    let new_lines: Vec<&str> = incoming.lines().collect();
    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                out.push_str(&format!("-L{}: {a}\n+L{}: {b}\n", i + 1, i + 1));
            }
            (Some(a), None) => out.push_str(&format!("-L{}: {a}\n", i + 1)),
            (None, Some(b)) => out.push_str(&format!("+L{}: {b}\n", i + 1)),
            (None, None) => {}
        }
    }
    out
}
