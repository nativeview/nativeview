//! Pluggable `hosts/web-shell` WASM island bundle discovery and content-hashed staging for
//! `/examples/studio` and `/examples/kitchen-sink`.
//!
//! Reads `pkg/<slug>/manifest.json` (`{"js":"<hash>/nativeview_web_shell.js",...}`) and stages ONLY that
//! slug's `<hash>/` directory into `examples/_islands/<slug>/<hash>/` (zero duplicate copies, zero
//! `_runtime/` directory).

use std::collections::BTreeMap;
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
enum DiscoveredBundle {
    /// Content-hashed bundle from `hosts/web-shell/build.sh` (`<slug_dir>/manifest.json`).
    Manifest { slug_dir: PathBuf },
    /// Pre-staged unhashed per-app directory containing `nativeview_web_shell.js`.
    Direct { app_dir: PathBuf },
    Fallback,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ExamplesStageSummary {
    pub studio_mode: &'static str,
    pub kitchen_sink_mode: &'static str,
    /// Relative module URLs (`slug -> "examples/_islands/<slug>/<hash>/nativeview_web_shell.js"`).
    pub island_srcs: BTreeMap<String, String>,
}

/// Discovers and stages ONLY each slug's content-hashed island directory into
/// `<out_dir>/examples/_islands/<slug>/<hash>/` and returns the resolved module paths.
pub(crate) fn stage_example_apps(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
    web_shell_dist: Option<&Path>,
    with_examples: bool,
    skip_wasm: bool,
) -> Result<ExamplesStageSummary, String> {
    let mut resolved = resolve_all_bundles(repo_root, web_shell_dist, skip_wasm);
    let missing = |items: &[(ExampleAppSpec, DiscoveredBundle)]| -> Vec<&'static str> {
        items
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

    let islands_dir = out_dir.join("examples").join("_islands");
    let mut summary = ExamplesStageSummary::default();

    for (spec, bundle) in resolved {
        let island_out = islands_dir.join(spec.slug);
        if island_out.exists() {
            fs::remove_dir_all(&island_out)
                .map_err(|e| format!("failed to clean {}: {e}", island_out.display()))?;
        }
        let mode_label = match bundle {
            DiscoveredBundle::Manifest { slug_dir } => {
                let js_rel = parse_manifest_js(&slug_dir.join("manifest.json"))?;
                let (hash_dir, _) = js_rel.split_once('/').ok_or_else(|| {
                    format!(
                        "manifest {} js entry '{js_rel}' must be '<hash>/<entry>.js'",
                        slug_dir.join("manifest.json").display()
                    )
                })?;
                if hash_dir.is_empty() || hash_dir.contains("..") {
                    return Err(format!("invalid manifest hash dir '{hash_dir}'"));
                }
                let src_hash = slug_dir.join(hash_dir);
                if !src_hash.is_dir() {
                    return Err(format!(
                        "manifest {} points to missing dir {}",
                        slug_dir.join("manifest.json").display(),
                        src_hash.display()
                    ));
                }
                copy_dir_recursive(&src_hash, &island_out.join(hash_dir))?;
                summary
                    .island_srcs
                    .insert(spec.slug.to_string(), hash_dir.to_string());
                "hashed"
            }
            DiscoveredBundle::Direct { app_dir } => {
                copy_dir_recursive(&app_dir, &island_out)?;
                "direct"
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

fn parse_manifest_js(manifest_path: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid JSON in {}: {e}", manifest_path.display()))?;
    val.get("js")
        .and_then(serde_json::Value::as_str)
        .map(|s| s.trim_start_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("manifest {} missing string \"js\" field", manifest_path.display()))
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
        .map(|spec| (spec, discover_for_app(&candidates, spec.slug)))
        .collect()
}

fn discover_for_app(candidates: &[PathBuf], slug: &str) -> DiscoveredBundle {
    for dir in candidates {
        for slug_dir in [dir.join("pkg").join(slug), dir.join(slug)] {
            if slug_dir.join("manifest.json").is_file() {
                return DiscoveredBundle::Manifest { slug_dir };
            }
        }
    }
    for dir in candidates {
        let app_dir = dir.join(slug);
        if app_dir.join("nativeview_web_shell.js").is_file() {
            return DiscoveredBundle::Direct { app_dir };
        }
    }
    DiscoveredBundle::Fallback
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
