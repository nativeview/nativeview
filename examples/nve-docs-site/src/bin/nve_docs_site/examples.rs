//! Pluggable `hosts/web-shell` WASM example bundle discovery, dynamic `cdylib` Frame-0 SSG
//! prerendering, and NVE Portal Bar wrapper emission for `/examples/studio/` and
//! `/examples/kitchen-sink/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;


#[derive(Debug, Clone, Copy)]
pub(crate) struct ExampleAppSpec {
    pub slug: &'static str,
}

pub(crate) const EXAMPLE_APPS: [ExampleAppSpec; 2] = [
    ExampleAppSpec { slug: "studio" },
    ExampleAppSpec { slug: "kitchen-sink" },
];

#[derive(Debug, Clone)]
pub(crate) enum DiscoveredBundle {
    PerApp { app_dir: PathBuf, shared_root: PathBuf },
    Unified { root_dir: PathBuf },
    Fallback,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ExamplesStageSummary {
    pub studio_mode: &'static str,
    pub kitchen_sink_mode: &'static str,
    pub pages_emitted: usize,
}

/// Discover, stage, and wrap `/examples/studio/` and `/examples/kitchen-sink/` in the NVE Portal Bar.
pub(crate) fn stage_example_apps(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
    base_path: &str,
    web_shell_dist: Option<&Path>,
    with_examples: bool,
    skip_wasm: bool,
) -> Result<ExamplesStageSummary, String> {
    let mut resolved = resolve_all_bundles(repo_root, web_shell_dist, skip_wasm);
    let missing = |resolved: &[(ExampleAppSpec, DiscoveredBundle)]| -> Vec<&'static str> {
        resolved
            .iter()
            .filter(|(_, b)| matches!(b, DiscoveredBundle::Fallback))
            .map(|(s, _)| s.slug)
            .collect()
    };

    if with_examples && !missing(&resolved).is_empty() {
        run_web_shell_build(repo_root, target_dir)?;
        resolved = resolve_all_bundles(repo_root, web_shell_dist, false);
    }
    let unbuilt = missing(&resolved);
    if let Some(dist) = web_shell_dist.filter(|_| !unbuilt.is_empty()) {
        return Err(format!(
            "--web-shell-dist {} has no WASM bundle for {unbuilt:?}; run `./hosts/web-shell/build.sh --dev {}` first",
            dist.display(),
            unbuilt.join(" ")
        ));
    }

    let mut staged_unified = false;
    let runtime_dir = out_dir.join("examples").join("_runtime");
    let islands_dir = out_dir.join("examples").join("_islands");
    let mut summary = ExamplesStageSummary::default();
    let _ = base_path;

    for (spec, bundle) in resolved {
        let island_out = islands_dir.join(spec.slug);
        let mode_label = match bundle {
            DiscoveredBundle::PerApp {
                app_dir,
                shared_root,
            } => {
                copy_dir_recursive(&app_dir, &island_out)?;
                copy_top_level_shared_assets(&shared_root, &island_out)?;
                "per-app"
            }
            DiscoveredBundle::Unified { root_dir } => {
                if !staged_unified {
                    stage_unified_runtime(&root_dir, &runtime_dir)?;
                    staged_unified = true;
                }
                let pkg_src = root_dir.join("pkg");
                if pkg_src.is_dir() {
                    copy_dir_recursive(&pkg_src, &island_out)?;
                } else {
                    copy_dir_recursive(&root_dir, &island_out)?;
                }
                "unified"
            }
            DiscoveredBundle::Fallback => "fallback",
        };

        if spec.slug == "studio" {
            summary.studio_mode = mode_label;
        } else if spec.slug == "kitchen-sink" {
            summary.kitchen_sink_mode = mode_label;
        }
    }

    Ok(summary)
}

fn resolve_all_bundles(
    repo_root: &Path,
    web_shell_dist: Option<&Path>,
    skip_wasm: bool,
) -> Vec<(ExampleAppSpec, DiscoveredBundle)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(explicit) = web_shell_dist {
        let abs = if explicit.is_absolute() {
            explicit.to_path_buf()
        } else {
            repo_root.join(explicit)
        };
        candidates.push(abs.clone());
        if let Some(parent) = abs.parent()
            && abs.file_name().and_then(|n| n.to_str()) == Some("dist")
        {
            candidates.push(parent.to_path_buf());
        }
    } else if !skip_wasm {
        candidates.push(repo_root.join("hosts/web-shell/dist"));
        candidates.push(repo_root.join("hosts/web-shell"));
    }

    EXAMPLE_APPS
        .into_iter()
        .map(|spec| {
            let bundle = discover_for_app(&candidates, spec.slug);
            (spec, bundle)
        })
        .collect()
}

fn discover_for_app(candidates: &[PathBuf], slug: &str) -> DiscoveredBundle {
    for dir in candidates {
        let per_app = dir.join(slug);
        if is_per_app_bundle_dir(&per_app) {
            return DiscoveredBundle::PerApp {
                app_dir: per_app,
                shared_root: dir.clone(),
            };
        }
    }
    for dir in candidates {
        if is_unified_bundle_dir(dir, slug) {
            return DiscoveredBundle::Unified {
                root_dir: dir.clone(),
            };
        }
    }
    DiscoveredBundle::Fallback
}

fn is_per_app_bundle_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let has_index = dir.join("index.html").is_file();
    let has_pkg = dir.join("pkg").is_dir() && dir_has_wasm_or_js(&dir.join("pkg"));
    let has_direct_wasm = dir_has_wasm_or_js(dir);
    has_index && (has_pkg || has_direct_wasm)
}

fn is_unified_bundle_dir(dir: &Path, slug: &str) -> bool {
    dir.join("index.html").is_file() && dir.join("pkg").join(slug).join("manifest.json").is_file()
}

fn dir_has_wasm_or_js(dir: &Path) -> bool {
    dir_has_wasm_or_js_depth(dir, 2)
}

fn dir_has_wasm_or_js_depth(dir: &Path, max_depth: usize) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let p = entry.path();
        if p.is_file() {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("wasm" | "js" | "mjs")
            )
        } else if p.is_dir() && max_depth > 1 {
            dir_has_wasm_or_js_depth(&p, max_depth - 1)
        } else {
            false
        }
    })
}

fn run_web_shell_build(repo_root: &Path, target_dir: &Path) -> Result<(), String> {
    let script = repo_root.join("hosts/web-shell/build.sh");
    if !script.is_file() {
        return Err(format!(
            "--with-examples requested, but {} does not exist",
            script.display()
        ));
    }
    println!(
        "==> Building hosts/web-shell WASM example bundles ({} studio kitchen-sink)...",
        script.display()
    );
    let status = Command::new("bash")
        .current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .arg(&script)
        .args(["studio", "kitchen-sink"])
        .status()
        .map_err(|e| {
            format!(
                "failed to execute {} with `bash` ({e}); build hosts/web-shell bundles first and pass --web-shell-dist hosts/web-shell",
                script.display()
            )
        })?;
    if !status.success() {
        return Err(format!("hosts/web-shell/build.sh failed with status {status}"));
    }
    Ok(())
}

fn stage_unified_runtime(root_dir: &Path, runtime_dir: &Path) -> Result<(), String> {
    if runtime_dir.exists() {
        fs::remove_dir_all(runtime_dir)
            .map_err(|e| format!("failed to clean {}: {e}", runtime_dir.display()))?;
    }
    fs::create_dir_all(runtime_dir)
        .map_err(|e| format!("failed to create {}: {e}", runtime_dir.display()))?;

    let src_index = root_dir.join("index.html");
    let dst_index = runtime_dir.join("index.html");
    fs::copy(&src_index, &dst_index).map_err(|e| {
        format!(
            "failed to copy {} -> {}: {e}",
            src_index.display(),
            dst_index.display()
        )
    })?;

    let src_pkg = root_dir.join("pkg");
    if src_pkg.is_dir() {
        copy_pkg_runtime_dir(&src_pkg, &runtime_dir.join("pkg"))?;
    }
    copy_top_level_shared_assets(root_dir, runtime_dir)?;
    Ok(())
}

fn copy_pkg_runtime_dir(src_pkg: &Path, dst_pkg: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_pkg)
        .map_err(|e| format!("failed to create {}: {e}", dst_pkg.display()))?;
    let entries = fs::read_dir(src_pkg)
        .map_err(|e| format!("failed to read {}: {e}", src_pkg.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate {}: {e}", src_pkg.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() && name == "dev" {
            continue;
        }
        let target = dst_pkg.join(&name);
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", path.display(), target.display())
            })?;
        }
    }
    Ok(())
}

fn copy_top_level_shared_assets(src_dir: &Path, dst_dir: &Path) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(src_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if matches!(ext, "js" | "mjs" | "css" | "wasm") {
            let dest = dst_dir.join(entry.file_name());
            fs::copy(&path, &dest).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", path.display(), dest.display())
            })?;
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("failed to read {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate {}: {e}", src.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        let target = dst.join(&name);
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", path.display(), target.display())
            })?;
        }
    }
    Ok(())
}

pub(crate) fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    lib_name: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    let normalized = lib_name.replace('-', "_");
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        let matches_target = msg
            .pointer("/target/name")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|n| n.replace('-', "_") == normalized);
        if !matches_target {
            continue;
        }
        let is_cdylib = msg
            .pointer("/target/crate_types")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")))
            || msg
                .pointer("/target/kind")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")));
        if !is_cdylib {
            continue;
        }
        if let Some(files) = msg.get("filenames").and_then(serde_json::Value::as_array) {
            for f in files.iter().filter_map(serde_json::Value::as_str) {
                if f.ends_with(suffix) {
                    found = Some(PathBuf::from(f));
                }
            }
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `cdylib` artifact ending with '{suffix}' for '{lib_name}'")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cdylib_artifact_from_json_handles_custom_target_and_windows_import_libs() {
        let json = br#"
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nve_studio_workspace"},"filenames":["/t/aarch64-apple-darwin/debug/libnve_studio_workspace.dylib"]}
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nve_example_kitchen_sink"},"filenames":["C:\\t\\x86_64-pc-windows-msvc\\debug\\nve_example_kitchen_sink.dll.lib","C:\\t\\x86_64-pc-windows-msvc\\debug\\nve_example_kitchen_sink.dll"]}
"#;
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nve-studio-workspace", ".dylib").unwrap(),
            PathBuf::from("/t/aarch64-apple-darwin/debug/libnve_studio_workspace.dylib")
        );
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nve_example_kitchen_sink", ".dll").unwrap(),
            PathBuf::from(r"C:\t\x86_64-pc-windows-msvc\debug\nve_example_kitchen_sink.dll")
        );
        assert!(parse_cdylib_artifact_from_json(json, "missing", ".dylib").is_err());
    }
}
