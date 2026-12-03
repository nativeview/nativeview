//! Web (PWA + optional Manifest V3 browser extension) bundler for `nve build -t web`.

use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::NveManifest;

use super::pipeline::{app_wasm_spec, WASM_TARGET};
use crate::cargo_env::{build_artifact, AppContext, NveSdkRoot};
use crate::web_shell;

/// Paths emitted by [`build_web_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltWebBundle {
    pub pwa_dir: PathBuf,
    pub extension_dir: Option<PathBuf>,
}

pub(crate) fn copy_file_ensuring_parent(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_file() {
        return Err(format!("required asset not found: '{}'", src.display()));
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::copy(src, dst)
        .map_err(|e| format!("failed to copy '{}' -> '{}': {e}", src.display(), dst.display()))?;
    Ok(())
}

fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", src.display()))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// Compiles `app` to `wasm32-unknown-unknown --features web`, runs `wasm-bindgen`, and stages
/// `<out_dir>/pwa/` (plus `<out_dir>/extension/` when `[web.extension]` is present).
pub(crate) fn build_web_app(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    out_dir: &Path,
    release: bool,
) -> Result<BuiltWebBundle, String> {
    if !app.has_web_feature {
        return Err(format!(
            "package '{}' does not declare a `[features] web` feature in {}",
            app.package_name,
            app.manifest_path.display()
        ));
    }
    let wasm_bindgen = web_shell::verify_wasm_bindgen_for(&app.workspace_root, sdk_root.path())?;
    web_shell::ensure_wasm32_target(&app.manifest_dir)?;

    println!("==> Building '{}' for {WASM_TARGET} (--features web)...", app.package_name);
    let wasm_path = build_artifact(&app_wasm_spec(app, release))?;

    let pwa_dir = out_dir.join("pwa");
    let pwa_pkg = pwa_dir.join("pkg");
    if pwa_dir.exists() {
        fs::remove_dir_all(&pwa_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", pwa_dir.display()))?;
    }
    fs::create_dir_all(&pwa_pkg)
        .map_err(|e| format!("failed to create '{}': {e}", pwa_pkg.display()))?;

    println!("==> Generating JS/WASM bindings with wasm-bindgen...");
    web_shell::run_wasm_bindgen(&wasm_bindgen, &wasm_path, &pwa_pkg)?;

    let web_src = app.manifest_dir.join(&manifest.web.root);
    copy_file_ensuring_parent(
        &web_src.join(&manifest.web.index),
        &pwa_dir.join(&manifest.web.index),
    )?;

    let extension_dir = if let Some(ext) = &manifest.web.extension {
        let ext_dir = out_dir.join("extension");
        if ext_dir.exists() {
            fs::remove_dir_all(&ext_dir)
                .map_err(|e| format!("failed to clean '{}': {e}", ext_dir.display()))?;
        }
        fs::create_dir_all(&ext_dir)
            .map_err(|e| format!("failed to create '{}': {e}", ext_dir.display()))?;
        let info = app.manifest_app_info();
        let mv3_json = manifest.emit_web_mv3_manifest_json(&info).map_err(|e| e.to_string())?;
        fs::write(ext_dir.join("manifest.json"), mv3_json)
            .map_err(|e| format!("failed to write extension manifest.json: {e}"))?;
        copy_file_ensuring_parent(&web_src.join(&ext.popup), &ext_dir.join(&ext.popup))?;
        copy_file_ensuring_parent(
            &web_src.join(&ext.service_worker),
            &ext_dir.join(&ext.service_worker),
        )?;
        for asset in &ext.assets {
            copy_file_ensuring_parent(&web_src.join(asset), &ext_dir.join(asset))?;
        }
        copy_dir_contents(&pwa_pkg, &ext_dir.join("pkg"))?;
        Some(ext_dir)
    } else {
        None
    };

    Ok(BuiltWebBundle { pwa_dir, extension_dir })
}

/// Serves a built Web PWA bundle over `127.0.0.1:<http_port>`, redirecting `/` to
/// `/{manifest.web.index}` when a non-default index filename is configured.
pub(crate) fn serve_web_bundle(
    pwa_dir: PathBuf,
    extension_dir: Option<PathBuf>,
    index: &str,
    http_port: u16,
) -> Result<(), String> {
    use std::net::TcpListener;
    use std::sync::{Arc, RwLock};
    use crate::static_http::Redirect;

    let listener = TcpListener::bind(("127.0.0.1", http_port))
        .map_err(|e| format!("failed to bind http://127.0.0.1:{http_port}: {e}"))?;
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(http_port);
    println!("==> Serving {} at http://localhost:{bound_port}/", pwa_dir.display());
    if let Some(ext) = extension_dir {
        println!("    Extension (MV3): {}", ext.display());
    }
    let redirect: Option<Redirect> = (index != "index.html").then(|| {
        let target_index = format!("/{index}");
        Arc::new(move |req_target: &str, _host: Option<&str>| {
            let (path_only, query) = match req_target.split_once('?') {
                Some((p, q)) => (p, Some(q)),
                None => (req_target, None),
            };
            if path_only == "/" {
                Some(match query {
                    Some(q) => format!("{target_index}?{q}"),
                    None => target_index.clone(),
                })
            } else {
                None
            }
        }) as Redirect
    });
    crate::static_http::serve(listener, pwa_dir, Arc::new(RwLock::new(())), redirect);
    Ok(())
}
