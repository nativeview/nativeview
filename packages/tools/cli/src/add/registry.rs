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

use crate::manifest::RegistryTarget;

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
    /// Reactive hook or composable state helper (e.g. `use-debounce`, `use-media-query`).
    Hook,
    /// Shared utility module or library helper.
    Lib,
    /// Design token / preset theme pack (e.g. `theme-shadcn-zinc`, `theme-rose`).
    Theme,
    /// Standalone `recipe!` skin override.
    Recipe,
    /// Curated motion or visual-effect component (e.g. `number-ticker`, `marquee`).
    Effect,
}

impl RegistryItemKind {
    /// Canonical lowercase label for CLI listings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Block => "block",
            Self::Hook => "hook",
            Self::Lib => "lib",
            Self::Theme => "theme",
            Self::Recipe => "recipe",
            Self::Effect => "effect",
        }
    }

    /// Parses a catalog kind label (matching [`Self::as_str`]).
    #[must_use]
    pub fn from_label(label: &str) -> Self {
        match label {
            "block" => Self::Block,
            "hook" => Self::Hook,
            "lib" => Self::Lib,
            "theme" => Self::Theme,
            "recipe" => Self::Recipe,
            "effect" => Self::Effect,
            _ => Self::Component,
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
    /// Optional `nativeview-ui` Cargo features required beyond default features.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ui_features: Vec<String>,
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

/// A resolved [`RegistryItem`] paired with its originating CLI/registry spec and whether it came
/// from the built-in `nativeview-ui` / `nativeview-blocks` catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRegistryItem {
    /// Original spec that resolved this item (e.g. `"button"`, `"@acme/button"`, or `"./item.json"`).
    pub spec: String,
    /// `true` when loaded from the built-in catalog (`nativeview-ui` / `nativeview-blocks`).
    pub is_builtin: bool,
    /// Resolved item payload.
    pub item: RegistryItem,
}

/// Loads one [`RegistryItem`] from a built-in name, `@namespace/item`, local file/dir, or HTTP(S)
/// URL, returning `(item, is_builtin)`.
fn load_registry_item_with_origin(
    spec: &str,
    registries: &BTreeMap<String, RegistryTarget>,
    project_root: &Path,
) -> Result<(RegistryItem, bool), String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("empty component/registry spec".to_owned());
    }

    // 1. Direct HTTP(S) URL
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return fetch_remote_item(trimmed, &BTreeMap::new()).map(|it| (it, false));
    }

    // 2. Direct local `.json` file path
    if trimmed.ends_with(".json") && (trimmed.starts_with('.') || trimmed.starts_with('/')) {
        let p = resolve_local_path(trimmed, project_root);
        return parse_item_file(&p).map(|it| (it, false));
    }

    // 3. Named `@namespace/item` alias configured in `[ui.registries]`
    if let Some(rest) = trimmed.strip_prefix('@') {
        let Some((ns_name, item_name)) = rest.split_once('/') else {
            return Err(format!(
                "invalid namespaced spec '{trimmed}' (expected '@namespace/item')"
            ));
        };
        let ns_key = format!("@{ns_name}");
        let Some(target) = registries.get(&ns_key) else {
            return Err(format!(
                "unknown registry namespace '{ns_key}'; configure it under `[ui.registries]` in nativeview.toml"
            ));
        };
        return load_from_registry_target(target, item_name, project_root).map(|it| (it, false));
    }

    // 4. Built-in default registry
    if let Some(item) = find_builtin_item(trimmed) {
        return Ok((item, true));
    }

    let suggestion = suggest_item(trimmed)
        .map(|cand| format!(" Did you mean '{cand}'?"))
        .unwrap_or_default();
    Err(format!(
        "unknown component or block '{trimmed}'.{suggestion} Run `nv add --list` to see available items."
    ))
}

/// Loads one [`RegistryItem`] from a built-in name, `@namespace/item`, local file/dir, or HTTP(S)
/// URL.
pub fn load_registry_item(
    spec: &str,
    registries: &BTreeMap<String, RegistryTarget>,
    project_root: &Path,
) -> Result<RegistryItem, String> {
    load_registry_item_with_origin(spec, registries, project_root).map(|(item, _)| item)
}

fn load_from_registry_target(
    target: &RegistryTarget,
    item_name: &str,
    project_root: &Path,
) -> Result<RegistryItem, String> {
    let url_tpl = target.url.as_str();
    if url_tpl.contains("{name}") {
        let expanded = url_tpl.replace("{name}", item_name);
        if expanded.starts_with("http://") || expanded.starts_with("https://") {
            return fetch_remote_item(&expanded, &target.headers);
        }
        return parse_item_file(&resolve_local_path(&expanded, project_root));
    }

    if url_tpl.starts_with("http://") || url_tpl.starts_with("https://") {
        let base = url_tpl.trim_end_matches('/');
        let url = format!("{base}/{item_name}.json");
        return fetch_remote_item(&url, &target.headers);
    }

    let base_dir = resolve_local_path(url_tpl, project_root);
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

/// Expands `${ENV_VAR}` placeholders in a registry header value.
pub fn expand_env_vars(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            return Err(format!("unclosed environment variable placeholder in '{raw}'"));
        };
        let var_name = after[..end].trim();
        if var_name.is_empty() {
            return Err(format!("empty environment variable placeholder in '{raw}'"));
        }
        let val = std::env::var(var_name).map_err(|_| {
            format!(
                "environment variable '{var_name}' required by registry header is not set"
            )
        })?;
        out.push_str(&val);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn fetch_remote_item(
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<RegistryItem, String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--max-time", "15"]);
    for (k, v) in headers {
        let expanded = expand_env_vars(v)?;
        cmd.arg("-H").arg(format!("{k}: {expanded}"));
    }
    let output = cmd
        .arg(url)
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
/// dependency-first order, preserving each item's originating spec and built-in flag.
pub fn resolve_items_topological_with_source(
    specs: &[String],
    registries: &BTreeMap<String, RegistryTarget>,
    project_root: &Path,
) -> Result<Vec<ResolvedRegistryItem>, String> {
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut visiting: Vec<String> = Vec::new();
    let mut out: Vec<ResolvedRegistryItem> = Vec::new();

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

/// Resolves a list of requested specs plus all transitive `registry_dependencies` in topological
/// dependency-first order, detecting cycles and deduplicating repeated items.
pub fn resolve_items_topological(
    specs: &[String],
    registries: &BTreeMap<String, RegistryTarget>,
    project_root: &Path,
) -> Result<Vec<RegistryItem>, String> {
    resolve_items_topological_with_source(specs, registries, project_root)
        .map(|items| items.into_iter().map(|r| r.item).collect())
}

/// Case-insensitive identity of a registry item name or spec (`visited` / `visiting` key).
fn registry_key(name: &str) -> String {
    let mut key = name.to_owned();
    key.make_ascii_lowercase();
    key
}

fn visit_spec(
    spec: &str,
    registries: &BTreeMap<String, RegistryTarget>,
    project_root: &Path,
    visited: &mut BTreeSet<String>,
    visiting: &mut Vec<String>,
    out: &mut Vec<ResolvedRegistryItem>,
) -> Result<(), String> {
    let trimmed = spec.trim();
    let key = registry_key(trimmed);
    if visited.contains(&key) {
        return Ok(());
    }
    if visiting.contains(&key) {
        return Err(format!("cyclic registry dependency detected involving '{spec}'"));
    }
    visiting.push(key.clone());
    let (item, is_builtin) = load_registry_item_with_origin(trimmed, registries, project_root)?;
    for dep in &item.registry_dependencies {
        visit_spec(dep, registries, project_root, visited, visiting, out)?;
    }
    visiting.pop();
    // Deduplicate built-ins by canonical item name, and third-party items by their full spec so
    // `@acme/button` never collides with built-in `button`.
    let dedup_key = if is_builtin {
        format!("builtin:{}", registry_key(&item.name))
    } else {
        format!("ext:{key}")
    };
    if visited.insert(dedup_key) {
        visited.insert(key);
        out.push(ResolvedRegistryItem {
            spec: trimmed.to_owned(),
            is_builtin,
            item,
        });
    }
    Ok(())
}

pub use super::diff::format_unified_diff;
