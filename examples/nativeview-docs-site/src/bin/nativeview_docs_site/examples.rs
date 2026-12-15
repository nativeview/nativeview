//! Pluggable `hosts/web-shell` WASM island bundle discovery and content-hashed staging for
//! `/examples/studio` and `/examples/kitchen-sink`.
//!
//! Reads `pkg/<slug>/manifest.json` (`{"js":"dist/nativeview_web_shell.<hash>.js",...}` or legacy
//! `{"js":"<hash>/nativeview_web_shell.js",...}`) and stages ONLY that slug's asset directory into
//! `examples/_islands/<slug>/<dir>/` (zero duplicate copies, zero `_runtime/` directory).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[cfg(feature = "island-frame0")]
use nativeview_abi::{EventBatchBuf, FrameId, ROOT_NODE_ID, SurfaceId, TimestampUs};
#[cfg(feature = "island-frame0")]
use nativeview_backend_web::{ReplayScope, WebBackend, pre_hydration_replay_script_tag};
#[cfg(feature = "island-frame0")]
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_island_web::IslandFrame0;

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
    /// Relative module URLs (`slug -> "examples/_islands/<slug>/<js_rel>"`).
    pub island_srcs: BTreeMap<String, String>,
    /// Relative WASM URLs (`slug -> "examples/_islands/<slug>/<wasm_rel>"`).
    pub island_wasms: BTreeMap<String, String>,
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
                let (js_rel, wasm_rel) = parse_manifest_entries(&slug_dir)?;
                let (hash_dir, _) = js_rel.split_once('/').ok_or_else(|| {
                    format!(
                        "manifest {} js entry '{js_rel}' must be '<dir>/<entry>.js'",
                        slug_dir.join("manifest.json").display()
                    )
                })?;
                if hash_dir.is_empty()
                    || js_rel.contains('\\')
                    || js_rel
                        .split('/')
                        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
                {
                    return Err(format!("invalid manifest js path '{js_rel}'"));
                }
                let src_hash = slug_dir.join(hash_dir);
                if !src_hash.is_dir() {
                    return Err(format!(
                        "manifest {} points to missing dir {}",
                        slug_dir.join("manifest.json").display(),
                        src_hash.display()
                    ));
                }
                let src_entry = slug_dir.join(&js_rel);
                if !src_entry.is_file() {
                    return Err(format!(
                        "manifest {} points to missing entry {}",
                        slug_dir.join("manifest.json").display(),
                        src_entry.display()
                    ));
                }
                copy_dir_recursive(&src_hash, &island_out.join(hash_dir))?;
                stage_slug_assets(&slug_dir.join("assets"), &out_dir.join("examples").join(spec.slug).join("assets"))?;
                summary
                    .island_srcs
                    .insert(spec.slug.to_string(), format!("examples/_islands/{}/{js_rel}", spec.slug));
                if let Some(wasm_rel) = wasm_rel {
                    let expected_prefix = format!("{hash_dir}/");
                    let src_wasm = slug_dir.join(&wasm_rel);
                    if wasm_rel.starts_with(&expected_prefix) && src_wasm.is_file() {
                        summary.island_wasms.insert(
                            spec.slug.to_string(),
                            format!("examples/_islands/{}/{wasm_rel}", spec.slug),
                        );
                    }
                }
                "hashed"
            }
            DiscoveredBundle::Direct { app_dir } => {
                copy_dir_recursive(&app_dir, &island_out)?;
                stage_slug_assets(&app_dir.join("assets"), &out_dir.join("examples").join(spec.slug).join("assets"))?;
                summary.island_srcs.insert(
                    spec.slug.to_string(),
                    format!("examples/_islands/{}/nativeview_web_shell.js", spec.slug),
                );
                if app_dir.join("nativeview_web_shell_bg.wasm").is_file() {
                    summary.island_wasms.insert(
                        spec.slug.to_string(),
                        format!("examples/_islands/{}/nativeview_web_shell_bg.wasm", spec.slug),
                    );
                }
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

fn sanitize_manifest_rel(raw: &str, label: &str, manifest_path: &Path) -> Result<String, String> {
    let mut trimmed = raw.trim();
    while let Some(rest) = trimmed.strip_prefix("./").or_else(|| trimmed.strip_prefix('/')) {
        trimmed = rest;
    }
    let rel = trimmed.to_string();
    if rel.is_empty()
        || rel.contains('\\')
        || rel
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(format!(
            "invalid manifest {label} path '{raw}' in {}",
            manifest_path.display()
        ));
    }
    Ok(rel)
}

fn parse_manifest_entries(slug_dir: &Path) -> Result<(String, Option<String>), String> {
    let manifest_path = slug_dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid JSON in {}: {e}", manifest_path.display()))?;
    let js_rel = val
        .get("js")
        .and_then(serde_json::Value::as_str)
        .map(|s| sanitize_manifest_rel(s, "js", &manifest_path))
        .transpose()?
        .ok_or_else(|| format!("manifest {} missing string \"js\" field", manifest_path.display()))?;
    let mut wasm_rel = val
        .get("wasm")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| sanitize_manifest_rel(s, "wasm", &manifest_path))
        .transpose()?;
    if wasm_rel.is_none() {
        let dir_prefix = js_rel.split_once('/').map(|(d, _)| d);
        let candidates = [
            dir_prefix.map(|d| slug_dir.join(d).join("assets.manifest.json")),
            Some(slug_dir.join("assets.manifest.json")),
        ];
        for cand in candidates.into_iter().flatten() {
            if let Ok(raw_assets) = fs::read_to_string(&cand)
                && let Ok(assets_val) = serde_json::from_str::<serde_json::Value>(&raw_assets)
                && let Some(path) = assets_val
                    .get("wasm")
                    .and_then(|w| w.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
            {
                let mut trimmed = path.trim();
                while let Some(rest) = trimmed.strip_prefix("./").or_else(|| trimmed.strip_prefix('/')) {
                    trimmed = rest;
                }
                let rel = match dir_prefix {
                    Some(d) if !trimmed.starts_with(&format!("{d}/")) => format!("{d}/{trimmed}"),
                    _ => trimmed.to_string(),
                };
                wasm_rel = Some(sanitize_manifest_rel(&rel, "wasm", &cand)?);
                break;
            }
        }
    }
    Ok((js_rel, wasm_rel))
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

/// Stages a bundle's optional `assets/` directory into `<out_dir>/examples/<slug>/assets/` so
/// document-base-relative `asset://<rel>` (`assets/<rel>`) loads on `/examples/<slug>/`.
fn stage_slug_assets(src_assets: &Path, dst_assets: &Path) -> Result<(), String> {
    if dst_assets.exists() {
        fs::remove_dir_all(dst_assets)
            .map_err(|e| format!("failed to clean {}: {e}", dst_assets.display()))?;
    }
    if src_assets.is_dir() {
        copy_dir_recursive(src_assets, dst_assets)?;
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

#[cfg(feature = "island-frame0")]
pub(crate) fn build_island_frame0(enable_replay: bool) -> IslandFrame0 {
    Arc::new(move |app: &str, instance: &str| {
        let vp = Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        };
        let mut backend = WebBackend::new().with_id_scope(instance);
        let ssr = match app {
            "studio" => {
                let services = Arc::new(nativeview_studio_workspace_app::StudioHostServices::new());
                let mut module = nativeview_studio_workspace_app::StudioWorkspaceModule::with_services(
                    SurfaceId::ROOT,
                    services,
                );
                let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
                layout_ev.push_layout(nativeview_abi::LayoutEventInput {
                    surface: SurfaceId::ROOT,
                    node: ROOT_NODE_ID,
                    timestamp: TimestampUs::ZERO,
                    x: 0.0,
                    y: 0.0,
                    width: vp.width,
                    height: vp.height,
                });
                let _ = module.dispatch_events(layout_ev.as_validated());
                nativeview_studio_workspace_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            "kitchen-sink" => {
                let mut module =
                    nativeview_example_kitchen_sink_app::KitchenSinkModule::create(SurfaceId::ROOT);
                nativeview_example_kitchen_sink_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            _ => return None,
        };
        let mut out = String::with_capacity(ssr.style_css.len() + ssr.html.len() + 512);
        out.push_str(&ssr.style_tag(None));
        out.push_str(&ssr.html);
        if enable_replay {
            out.push_str(&pre_hydration_replay_script_tag(
                instance,
                ReplayScope::Island,
            ));
        }
        Some(out)
    })
}

#[cfg(not(feature = "island-frame0"))]
pub(crate) fn build_island_frame0(_enable_replay: bool) -> IslandFrame0 {
    Arc::new(|_app: &str, _instance: &str| None)
}

pub(crate) fn island_slug_for_route(route: &str) -> Option<&'static str> {
    match route.trim_end_matches('/') {
        "/examples/studio" => Some("studio"),
        "/examples/kitchen-sink" => Some("kitchen-sink"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_example_apps_copies_bundle_assets_and_cleans_stale() {
        let root = std::env::temp_dir().join(format!("nv_docs_examples_assets_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dist = root.join("web-shell");
        let out = root.join("out");

        // Prepare minimal web-pack hashed kitchen-sink bundle (`dist/nativeview_web_shell.<hash>.js`)
        // with `assets/icons/house.svg`.
        let ks = dist.join("pkg/kitchen-sink");
        fs::create_dir_all(ks.join("dist")).unwrap();
        fs::write(
            ks.join("manifest.json"),
            r#"{"js":"dist/nativeview_web_shell.abc123def456.js","wasm":"dist/nativeview_web_shell.112233445566.wasm"}"#,
        )
        .unwrap();
        fs::write(ks.join("dist/nativeview_web_shell.abc123def456.js"), "export default function() {}").unwrap();
        fs::write(ks.join("dist/nativeview_web_shell.112233445566.wasm"), b"\0asm").unwrap();
        fs::write(ks.join("dist/chunk_markdown.aabbccddeeff.wasm"), b"\0asm").unwrap();
        fs::write(ks.join("dist/chunk_markdown.aabbccddeeff.wasm.br"), b"br").unwrap();
        fs::create_dir_all(ks.join("assets/icons")).unwrap();
        fs::write(ks.join("assets/icons/house.svg"), "<svg/>").unwrap();

        // Prepare minimal legacy hashed studio bundle (`<hash>/nativeview_web_shell.js`) without
        // assets, plus a stale file at destination.
        let st = dist.join("pkg/studio");
        fs::create_dir_all(st.join("def456")).unwrap();
        fs::write(st.join("manifest.json"), r#"{"js":"def456/nativeview_web_shell.js","wasm":"def456/nativeview_web_shell_bg.wasm"}"#).unwrap();
        fs::write(st.join("def456/nativeview_web_shell.js"), "export default function() {}").unwrap();
        fs::write(st.join("def456/nativeview_web_shell_bg.wasm"), b"\0asm").unwrap();
        fs::create_dir_all(out.join("examples/studio/assets")).unwrap();
        fs::write(out.join("examples/studio/assets/stale.txt"), "stale").unwrap();

        let summary = stage_example_apps(&root, &root, &out, Some(&dist), false, false).unwrap();
        assert_eq!(summary.kitchen_sink_mode, "hashed");
        assert_eq!(summary.studio_mode, "hashed");
        assert_eq!(
            summary.island_srcs.get("kitchen-sink").map(String::as_str),
            Some("examples/_islands/kitchen-sink/dist/nativeview_web_shell.abc123def456.js")
        );
        assert_eq!(
            summary.island_srcs.get("studio").map(String::as_str),
            Some("examples/_islands/studio/def456/nativeview_web_shell.js")
        );
        assert_eq!(
            summary.island_wasms.get("kitchen-sink").map(String::as_str),
            Some("examples/_islands/kitchen-sink/dist/nativeview_web_shell.112233445566.wasm")
        );
        assert_eq!(
            summary.island_wasms.get("studio").map(String::as_str),
            Some("examples/_islands/studio/def456/nativeview_web_shell_bg.wasm")
        );
        assert!(out.join(&summary.island_srcs["kitchen-sink"]).is_file());
        assert!(out.join("examples/_islands/kitchen-sink/dist/chunk_markdown.aabbccddeeff.wasm").is_file());
        assert!(out.join("examples/_islands/kitchen-sink/dist/chunk_markdown.aabbccddeeff.wasm.br").is_file());
        assert!(out.join(&summary.island_srcs["studio"]).is_file());
        assert_eq!(
            fs::read_to_string(out.join("examples/kitchen-sink/assets/icons/house.svg")).unwrap(),
            "<svg/>"
        );
        assert!(!out.join("examples/studio/assets").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
