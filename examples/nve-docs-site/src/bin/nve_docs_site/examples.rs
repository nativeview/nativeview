//! Pluggable `hosts/web-shell` WASM example bundle discovery, dynamic `cdylib` Frame-0 SSG
//! prerendering, and NVE Portal Bar wrapper emission for `/examples/studio/` and
//! `/examples/kitchen-sink/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nve_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nve_backend_web::{
    inject_ssg_with_scripts_into_shell_html, SsrOutput, WebBackend,
    PRE_HYDRATION_REPLAY_SCRIPT_TAG, WEB_SHELL_SNAPSHOT_BOOT_SCRIPT_TAG,
};
use nve_engine::loader::HotAppInstance;
use nve_engine::{StoreBackend, StoreWireReplica, Viewport};
use nve_tables::tables::{core_realization_order, register_core_tables};

use crate::portal::render_portal_wrapper_html;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ExampleAppSpec {
    pub slug: &'static str,
    pub package: &'static str,
    pub lib_name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub(crate) const EXAMPLE_APPS: [ExampleAppSpec; 2] = [
    ExampleAppSpec {
        slug: "studio",
        package: "nve-studio-workspace",
        lib_name: "nve_studio_workspace",
        title: "Aether Workspace + NVE Studio",
        description: "Multi-pane workspace, 100k Fenwick VirtualList, X-Ray inspector, and NveCrdtDelta CRDTs in WASM.",
    },
    ExampleAppSpec {
        slug: "kitchen-sink",
        package: "nve-example-kitchen-sink",
        lib_name: "nve_example_kitchen_sink",
        title: "NVE Kitchen Sink Gallery",
        description: "Interactive showcase of every nve-ui component, theme/density/i18n switching, Canvas draw lists, and ErrorBoundary recovery.",
    },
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
    let mut summary = ExamplesStageSummary::default();

    for (spec, bundle) in resolved {
        let app_out = out_dir.join("examples").join(spec.slug);
        fs::create_dir_all(&app_out)
            .map_err(|e| format!("failed to create {}: {e}", app_out.display()))?;

        let (mode_label, iframe_src) = match bundle {
            DiscoveredBundle::PerApp {
                app_dir,
                shared_root,
            } => {
                let inner_dir = app_out.join("app");
                copy_dir_recursive(&app_dir, &inner_dir)?;
                copy_top_level_shared_assets(&shared_root, &app_out)?;
                let app_index = inner_dir.join("index.html");
                inject_embed_topbar_hider(&app_index)?;
                inject_cold_ssr_and_bootstrap(repo_root, target_dir, &app_index, spec)?;
                ("per-app", Some("./app/index.html?ws=off&embed=1".to_string()))
            }
            DiscoveredBundle::Unified { root_dir } => {
                if !staged_unified {
                    stage_unified_runtime(&root_dir, &runtime_dir)?;
                    staged_unified = true;
                }
                let app_html_name = format!("{}.html", spec.slug);
                let app_html_path = runtime_dir.join(&app_html_name);
                fs::copy(runtime_dir.join("index.html"), &app_html_path).map_err(|e| {
                    format!(
                        "failed to stage cold-SSR entry {}: {e}",
                        app_html_path.display()
                    )
                })?;
                inject_cold_ssr_and_bootstrap(repo_root, target_dir, &app_html_path, spec)?;
                (
                    "unified",
                    Some(format!(
                        "../_runtime/{app_html_name}?app={}&ws=off&embed=1",
                        spec.slug
                    )),
                )
            }
            DiscoveredBundle::Fallback => ("fallback", None),
        };

        let wrapper_html =
            render_portal_wrapper_html(spec, base_path, iframe_src.as_deref(), mode_label);
        fs::write(app_out.join("index.html"), wrapper_html)
            .map_err(|e| format!("failed to write {}/index.html: {e}", app_out.display()))?;

        summary.pages_emitted += 1;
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
    inject_embed_topbar_hider(&dst_index)?;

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

fn inject_embed_topbar_hider(index_path: &Path) -> Result<(), String> {
    if !index_path.is_file() {
        return Ok(());
    }
    let html = fs::read_to_string(index_path)
        .map_err(|e| format!("failed to read {}: {e}", index_path.display()))?;
    if html.contains("data-nve-embed-helper") {
        return Ok(());
    }
    let snippet = concat!(
        "<script data-nve-embed-helper>",
        "if(new URLSearchParams(location.search).get('embed')==='1'){",
        "const s=document.createElement('style');",
        "s.textContent='.topbar{display:none!important;}';",
        "document.head.appendChild(s);",
        "}",
        "</script>"
    );
    let patched = if let Some(idx) = html.find("</head>") {
        format!("{}{snippet}{}", &html[..idx], &html[idx..])
    } else {
        format!("{snippet}{html}")
    };
    fs::write(index_path, patched)
        .map_err(|e| format!("failed to write {}: {e}", index_path.display()))
}

/// Extracts the authoritative `cdylib` artifact path ending with `suffix` from
/// `cargo build --message-format=json-render-diagnostics` stdout (handles `CARGO_BUILD_TARGET`
/// and `[build] target` without hardcoding `target/debug/<lib>`).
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

fn resolve_or_build_example_cdylib(
    repo_root: &Path,
    target_dir: &Path,
    package: &str,
    lib_name: &str,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .arg("build");
    if repo_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    cmd.args([
        "-p",
        package,
        "--lib",
        "--message-format=json-render-diagnostics",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit());

    let out = cmd
        .output()
        .map_err(|e| format!("failed to build example cdylib '{package}': {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`cargo build -p {package} --lib` failed with {}",
            out.status
        ));
    }
    let path = parse_cdylib_artifact_from_json(&out.stdout, lib_name, std::env::consts::DLL_SUFFIX)?;
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "built '{package}' but Cargo-reported cdylib '{}' does not exist",
            path.display()
        ))
    }
}

/// Pre-renders default Frame-0 SSG HTML + Option 5 CSS for an example app by loading its
/// compiled `cdylib` via [`HotAppInstance`] (zero compile-time dependency on example crates).
fn render_example_default_ssr(
    repo_root: &Path,
    target_dir: &Path,
    spec: ExampleAppSpec,
) -> Result<SsrOutput, String> {
    let dylib_path =
        resolve_or_build_example_cdylib(repo_root, target_dir, spec.package, spec.lib_name)?;
    register_core_tables();
    let mut app = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).map_err(|e| {
        format!(
            "failed to load {} cdylib '{}': {e}",
            spec.slug,
            dylib_path.display()
        )
    })?;
    let vp = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
    layout_ev.push_layout(
        SurfaceId::ROOT,
        ROOT_NODE_ID,
        TimestampUs::ZERO,
        0.0,
        0.0,
        vp.width,
        vp.height,
    );
    let _ = app.dispatch_events(layout_ev.as_validated());

    let mut web = WebBackend::new();
    nve_docs_site::register_web_systems(web.table_registry_mut());
    web.set_viewport(SurfaceId::ROOT, vp);
    let mut replica = StoreWireReplica::new(web, core_realization_order());
    let frame = app.render(FrameId(1));
    if frame.is_empty() {
        return Err(format!(
            "example '{}' cdylib '{}' rendered an empty Frame-0 payload",
            spec.slug,
            dylib_path.display()
        ));
    }
    replica.submit_nve2_frame(frame).map_err(|e| {
        format!(
            "failed to prerender Frame-0 SSG for example '{}': {e}",
            spec.slug
        )
    })?;
    Ok(replica.backend().render_ssr(replica.store()))
}

fn inject_cold_ssr_and_bootstrap(
    repo_root: &Path,
    target_dir: &Path,
    index_path: &Path,
    spec: ExampleAppSpec,
) -> Result<(), String> {
    if !index_path.is_file() {
        return Ok(());
    }
    let html = fs::read_to_string(index_path)
        .map_err(|e| format!("failed to read {}: {e}", index_path.display()))?;
    let scripts = format!("{WEB_SHELL_SNAPSHOT_BOOT_SCRIPT_TAG}\n{PRE_HYDRATION_REPLAY_SCRIPT_TAG}");
    let ssr = render_example_default_ssr(repo_root, target_dir, spec)?;
    let patched = inject_ssg_with_scripts_into_shell_html(&html, "app", &ssr, &scripts);
    fs::write(index_path, patched)
        .map_err(|e| format!("failed to write {}: {e}", index_path.display()))
}

pub(crate) fn join_base(base_path: &str, path: &str) -> String {
    let b = base_path.trim().trim_matches('/');
    let p = path.trim().trim_start_matches('/');
    if b.is_empty() {
        if p.is_empty() {
            "/".to_string()
        } else {
            format!("/{p}")
        }
    } else if p.is_empty() {
        format!("/{b}/")
    } else {
        format!("/{b}/{p}")
    }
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
