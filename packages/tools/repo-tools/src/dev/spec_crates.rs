//! Enumerates workspace `#[nativeview_hybrid_spec]` crates (and optionally all SDK module crates)
//! from `cargo metadata --no-deps --format-version 1` for shell scripts (`scripts/module-sdk-tests.sh`,
//! `scripts/host-runtimes.sh`, `scripts/worktree-setup.sh`), replacing directory globs.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use crate::util::{fail, Res};

/// One enumerated workspace crate entry printed as `<pkg_name>\t<crate_rel>\t<slug>\t<is_spec>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecCrateEntry {
    pub package_name: String,
    pub crate_rel: String,
    pub slug: String,
    pub is_spec: bool,
}

/// Runs `cargo metadata --no-deps --format-version 1` in `repo_root` and returns all workspace
/// spec crates (`all_sdk == false`) or all workspace crates carrying `[package.metadata.nativeview]`
/// or living under `packages/modules/<cap>` (`all_sdk == true`, with `is_spec` distinguishing spec
/// crates whose `build.rs` emits language bindings).
pub fn list_workspace_crates(repo_root: &Path, all_sdk: bool) -> Res<Vec<SpecCrateEntry>> {
    let manifest = repo_root.join("Cargo.toml");
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path"])
        .arg(&manifest)
        .output()
        .or_else(|e| fail(format!("spawn cargo metadata: {e}")))?;
    if !out.status.success() {
        return fail(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let json = String::from_utf8(out.stdout)
        .or_else(|e| fail(format!("cargo metadata output not UTF-8: {e}")))?;
    parse_metadata_json(&json, all_sdk)
}

/// Parses `cargo metadata --no-deps --format-version 1` JSON into sorted [`SpecCrateEntry`] rows.
pub fn parse_metadata_json(json: &str, all_sdk: bool) -> Res<Vec<SpecCrateEntry>> {
    let v: serde_json::Value =
        serde_json::from_str(json).or_else(|e| fail(format!("parse cargo metadata JSON: {e}")))?;
    let ws_root = v
        .get("workspace_root")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| crate::util::Fail {
            code: 1,
            msg: "cargo metadata missing workspace_root".into(),
        })?;
    let ws_root_path = Path::new(ws_root);
    let members: BTreeSet<&str> = v
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();

    let mut entries = Vec::new();
    for pkg in v
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = pkg.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !members.contains(id) {
            continue;
        }
        let Some(name) = pkg.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(manifest_str) = pkg.get("manifest_path").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(crate_dir) = Path::new(manifest_str).parent() else {
            continue;
        };
        let Ok(rel_path) = crate_dir.strip_prefix(ws_root_path) else {
            continue;
        };
        let crate_rel = rel_path.to_string_lossy().replace('\\', "/");
        if crate_rel.is_empty() {
            continue;
        }
        let nv_meta = pkg.pointer("/metadata/nativeview");
        let is_spec = nv_meta
            .and_then(|nv| nv.get("spec"))
            .and_then(serde_json::Value::as_str)
            .is_some();
        let is_primary_module = {
            let mut parts = crate_rel.split('/');
            matches!(
                (parts.next(), parts.next(), parts.next(), parts.next()),
                (Some("packages"), Some("modules"), Some(cap), None) if !cap.is_empty()
            )
        };
        if !is_spec && !(all_sdk && (nv_meta.is_some() || is_primary_module)) {
            continue;
        }
        let slug = crate_rel.rsplit('/').next().unwrap_or(name).to_owned();
        entries.push(SpecCrateEntry {
            package_name: name.to_owned(),
            crate_rel,
            slug,
            is_spec,
        });
    }
    entries.sort_by(|a, b| a.slug.cmp(&b.slug).then_with(|| a.crate_rel.cmp(&b.crate_rel)));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_spec_and_sdk_crates_from_cargo_metadata_json() {
        let sample = r#"{
          "workspace_root": "/repo",
          "workspace_members": ["p1", "p2", "p3", "p4"],
          "packages": [
            {
              "id": "p1",
              "name": "nativeview-clipboard",
              "manifest_path": "/repo/packages/modules/clipboard/Cargo.toml",
              "metadata": { "nativeview": { "spec": "src/spec.rs" } }
            },
            {
              "id": "p2",
              "name": "nativeview-math",
              "manifest_path": "/repo/packages/framework/math/Cargo.toml",
              "metadata": { "nativeview": { "spec": "src/spec.rs" } }
            },
            {
              "id": "p3",
              "name": "nativeview-canvas",
              "manifest_path": "/repo/packages/modules/canvas/Cargo.toml",
              "metadata": { "nativeview": { "tables": ["Canvas"] } }
            },
            {
              "id": "p4",
              "name": "nativeview-core",
              "manifest_path": "/repo/packages/core/core/Cargo.toml",
              "metadata": null
            }
          ]
        }"#;

        let specs = parse_metadata_json(sample, false).expect("spec only");
        assert_eq!(
            specs.iter().map(|e| e.slug.as_str()).collect::<Vec<_>>(),
            vec!["clipboard", "math"]
        );
        assert!(specs.iter().all(|e| e.is_spec));

        let all = parse_metadata_json(sample, true).expect("all sdk");
        assert_eq!(
            all.iter().map(|e| (e.slug.as_str(), e.is_spec)).collect::<Vec<_>>(),
            vec![("canvas", false), ("clipboard", true), ("math", true)]
        );
    }
}
