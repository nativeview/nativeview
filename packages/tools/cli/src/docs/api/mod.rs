//! `cargo nv docs api` — extracts Rust public API metadata from `rustdoc --output-format json`
//! into a cached binary `api.nv-api` index consumed by `nativeview-docs` and `nativeview-docs-site`.

mod format_sig;
mod rustdoc_json;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_mdx::{API_INDEX_FILE_NAME, ApiCrate, ApiIndex};

use crate::cargo_env;

/// Curated default crates indexed when running `cargo nv docs api` without `-p` or `--all`.
const DEFAULT_API_PACKAGES: &[&str] = &[
    "nativeview-abi",
    "nativeview-view",
    "nativeview-app",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-ui",
    "nativeview-store",
    "nativeview-camera",
];

/// Companion crates whose rustdoc JSON is generated to resolve cross-crate `pub use` re-exports
/// (e.g. `nativeview_view::view!` from `nativeview-view-macros`, `LatestFrameSlot` from
/// `nativeview-resources`).
const REEXPORT_SOURCE_PACKAGES: &[&str] = &["nativeview-view-macros", "nativeview-resources"];

/// Configuration for `cargo nv docs api`.
#[derive(Debug, Clone)]
pub(crate) struct ApiBuildOptions {
    pub packages: Vec<String>,
    pub all: bool,
    pub out: Option<PathBuf>,
}

/// Default cached location for `api.nv-api` under the workspace target directory.
pub(crate) fn default_api_index_path(target_dir: &Path) -> PathBuf {
    target_dir.join("nv-docs-api").join(API_INDEX_FILE_NAME)
}

/// Execute `cargo nv docs api`: run `cargo doc` with rustdoc JSON and write `api.nv-api`.
pub(crate) fn run_api(opts: &ApiBuildOptions) -> Result<PathBuf, String> {
    let meta = cargo_env::load_cargo_metadata(None)?;
    let selected = select_packages(&meta, opts)?;
    if selected.is_empty() {
        return Err("no matching workspace library crates selected for `nv docs api`".to_owned());
    }

    let doc_dir = meta.target_directory.join("doc");
    let mut doc_pkg_names: BTreeSet<String> =
        selected.iter().map(|p| p.name.clone()).collect();
    for companion in REEXPORT_SOURCE_PACKAGES {
        if meta.packages.iter().any(|p| p.name == *companion) {
            doc_pkg_names.insert((*companion).to_owned());
        }
    }

    let mut cmd = Command::new("cargo");
    cmd.arg("doc")
        .arg("--locked")
        .arg("--no-deps")
        .env("RUSTC_BOOTSTRAP", "1")
        .env("RUSTDOCFLAGS", "-Z unstable-options --output-format json");
    for name in &doc_pkg_names {
        cmd.arg("-p").arg(name);
    }

    println!(
        "==> Generating rustdoc JSON for {} crate(s): {}",
        selected.len(),
        selected
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let status = cmd
        .status()
        .map_err(|e| format!("failed to spawn `cargo doc`: {e}"))?;
    if !status.success() {
        return Err(format!("`cargo doc` exited with status {status}"));
    }

    // Load parsed JSON for all generated crates (selected + companion re-export sources).
    let mut parsed_docs: HashMap<String, serde_json::Value> = HashMap::new();
    for name in &doc_pkg_names {
        let Some(pkg) = meta.packages.iter().find(|p| p.name == *name) else {
            continue;
        };
        let (lib_name, _) = read_manifest_lib_and_publish(&pkg.manifest_path, &pkg.name);
        let json_path = doc_dir.join(format!("{lib_name}.json"));
        if !json_path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&json_path)
            .map_err(|e| format!("read {}: {e}", json_path.display()))?;
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", json_path.display()))?;
        parsed_docs.insert(lib_name, parsed);
    }

    let mut index = ApiIndex::default();
    let mut total_members = 0usize;

    for pkg in &selected {
        let (lib_name, published) = read_manifest_lib_and_publish(&pkg.manifest_path, &pkg.name);
        let Some(parsed) = parsed_docs.get(&lib_name) else {
            let json_path = doc_dir.join(format!("{lib_name}.json"));
            eprintln!(
                "  [skip] {} (expected rustdoc JSON at {})",
                pkg.name,
                json_path.display()
            );
            continue;
        };

        let crate_idx = u16::try_from(index.crates.len())
            .map_err(|_| "too many crates for u16 crate_idx".to_owned())?;
        let extracted = rustdoc_json::extract_crate(
            parsed,
            &parsed_docs,
            crate_idx,
            &pkg.name,
            &lib_name,
            &pkg.version,
            published,
        )?;
        let item_count = extracted.items.len();
        let member_count: usize = extracted.items.iter().map(|i| i.members.len()).sum();
        total_members += member_count;
        println!(
            "  + {} ({} items, {} members)",
            extracted.krate.name, item_count, member_count
        );
        index.crates.push(extracted.krate);
        index.items.extend(extracted.items);
    }

    let out_path = opts
        .out
        .clone()
        .unwrap_or_else(|| default_api_index_path(&meta.target_directory));
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let bytes = index
        .encode()
        .map_err(|e| format!("encode {API_INDEX_FILE_NAME}: {e}"))?;
    fs::write(&out_path, &bytes)
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;

    println!(
        "✓ wrote {} ({:.1} KiB: {} crates, {} items, {} members)",
        out_path.display(),
        bytes.len() as f64 / 1024.0,
        index.crates.len(),
        index.items.len(),
        total_members
    );
    Ok(out_path)
}

struct SelectedPkg {
    name: String,
    version: String,
    manifest_path: PathBuf,
}

fn select_packages(
    meta: &cargo_env::CargoMetadata,
    opts: &ApiBuildOptions,
) -> Result<Vec<SelectedPkg>, String> {
    let mut out = Vec::new();
    let ws_members: BTreeSet<&str> = meta.workspace_members.iter().map(String::as_str).collect();

    if opts.all {
        for pkg in &meta.packages {
            if !ws_members.contains(pkg.id.as_str()) {
                continue;
            }
            if !has_lib_target(&pkg.manifest_path) {
                continue;
            }
            let rel = pkg
                .manifest_path
                .strip_prefix(&meta.workspace_root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if !rel.starts_with("packages/") {
                continue;
            }
            out.push(SelectedPkg {
                name: pkg.name.clone(),
                version: pkg.version.clone(),
                manifest_path: pkg.manifest_path.clone(),
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(out);
    }

    let requested: Vec<&str> = if opts.packages.is_empty() {
        DEFAULT_API_PACKAGES.to_vec()
    } else {
        opts.packages.iter().map(String::as_str).collect()
    };

    for name in requested {
        let Some(pkg) = meta.packages.iter().find(|p| p.name == name) else {
            return Err(format!("workspace package `{name}` not found"));
        };
        out.push(SelectedPkg {
            name: pkg.name.clone(),
            version: pkg.version.clone(),
            manifest_path: pkg.manifest_path.clone(),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn has_lib_target(manifest_path: &Path) -> bool {
    let Some(dir) = manifest_path.parent() else {
        return false;
    };
    if dir.join("src/lib.rs").is_file() {
        return true;
    }
    fs::read_to_string(manifest_path)
        .ok()
        .and_then(|s| toml::from_str::<toml::Value>(&s).ok())
        .and_then(|v| v.get("lib").cloned())
        .is_some()
}

fn read_manifest_lib_and_publish(manifest_path: &Path, pkg_name: &str) -> (String, bool) {
    let default_lib = pkg_name.replace('-', "_");
    let Ok(text) = fs::read_to_string(manifest_path) else {
        return (default_lib, true);
    };
    let Ok(val) = toml::from_str::<toml::Value>(&text) else {
        return (default_lib, true);
    };
    let lib_name = val
        .get("lib")
        .and_then(|l| l.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .unwrap_or(default_lib);
    let published = val
        .get("package")
        .and_then(|p| p.get("publish"))
        .and_then(toml::Value::as_bool)
        != Some(false);
    (lib_name, published)
}

pub(super) struct ExtractedCrate {
    pub krate: ApiCrate,
    pub items: Vec<nativeview_mdx::ApiItem>,
}
