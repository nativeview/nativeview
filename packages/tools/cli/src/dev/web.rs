//! Web topology resolution (`hosts/web-shell` vs standalone `[features] web` PWA), static HTTP
//! server startup, and incremental web rebuilds for `nve dev`.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use nve_cli::manifest::NveManifest;

use crate::build::pipeline::{resolved_out_dir, BuildTarget};
use crate::build::web_bundle;
use crate::cargo_env::{AppContext, NveSdkRoot};
use crate::static_http;
use crate::web_shell::{self, WebShellToolchain};

use super::dev_watch::{web_dev_redirect, ws_bind_addr};

/// Workspace packages hosted by the multi-app `hosts/web-shell` (`nve-web-shell`) dev shell.
const WEB_SHELL_HOSTED_PACKAGES: &[&str] = &[
    "nve-studio-workspace",
    "nve-example-kitchen-sink",
    "nve-example-fullstack-issues",
    "nve-example-issues-client",
];

/// Resolved Web dev topology for a `nve dev` session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DevWebTopology {
    /// Web builds disabled (`--no-web`, `--skia`/`--pair` default, or app without web support).
    Disabled,
    /// Workspace app hosted by `hosts/web-shell` (fast incremental `nve-web-shell` dev bundle).
    WorkspaceWebShell {
        web_shell_dir: PathBuf,
        web_out_dir: PathBuf,
    },
    /// Standalone `[features] web` app built via `build::web_bundle::build_web_app` and served
    /// from `<out_dir>/pwa/`.
    StandaloneApp {
        out_dir: PathBuf,
        pwa_dir: PathBuf,
        web_index: String,
    },
}

impl DevWebTopology {
    pub(crate) fn is_enabled(&self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

/// Returns `true` when `package_name` is one of the workspace apps hosted by `hosts/web-shell`.
pub(crate) fn is_web_shell_hosted_package(package_name: &str) -> bool {
    WEB_SHELL_HOSTED_PACKAGES.contains(&package_name)
}

/// Resolves which Web topology `nve dev` should run (if any).
///
/// - Workspace `hosts/web-shell` apps (`nve-studio-workspace`, `nve-example-kitchen-sink`,
///   `nve-example-fullstack-issues`, `nve-example-issues-client`) use the fast `web_shell.rs` path.
/// - Standalone apps with `[features] web` use `build::web_bundle::build_web_app` and serve
///   `<out_dir>/pwa/`.
/// - Apps with neither never silently auto-rebuild `hosts/web-shell`; an explicit `--web` flag
///   returns an actionable error, while implicit default mode cleanly disables web rebuilds.
pub(crate) fn resolve_dev_web_topology(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    web: bool,
    no_web: bool,
    skia: bool,
    pair: bool,
) -> Result<DevWebTopology, String> {
    if no_web || (!web && (skia || pair)) {
        return Ok(DevWebTopology::Disabled);
    }

    let web_shell_dir = sdk_root.path().join("hosts").join("web-shell");
    if is_web_shell_hosted_package(&app.package_name) {
        if web_shell_dir.join("Cargo.toml").is_file() {
            return Ok(DevWebTopology::WorkspaceWebShell {
                web_out_dir: web_shell_dir.join("pkg").join("dev"),
                web_shell_dir,
            });
        }
        if web {
            return Err(format!(
                "package '{}' requires `hosts/web-shell`, but '{}' was not found",
                app.package_name,
                web_shell_dir.join("Cargo.toml").display()
            ));
        }
        return Ok(DevWebTopology::Disabled);
    }

    if app.has_web_feature {
        let out_dir = resolved_out_dir(
            &app.target_directory,
            &app.lib_name,
            BuildTarget::Web,
            None,
            None,
            &app.manifest_dir,
        );
        let pwa_dir = out_dir.join("pwa");
        return Ok(DevWebTopology::StandaloneApp {
            out_dir,
            pwa_dir,
            web_index: manifest.web.index.clone(),
        });
    }

    if web {
        return Err(format!(
            "package '{}' does not declare a `[features] web` feature in {} and is not hosted by `hosts/web-shell` (omit `--web` or add a `web` feature)",
            app.package_name,
            app.manifest_path.display()
        ));
    }

    Ok(DevWebTopology::Disabled)
}

/// Returns extra source/asset directories to watch for standalone Web apps (e.g. `<app>/web`).
pub(crate) fn extra_watch_dirs_for_web(
    topology: &DevWebTopology,
    app: &AppContext,
    manifest: &NveManifest,
) -> Vec<PathBuf> {
    if let DevWebTopology::StandaloneApp { .. } = topology
        && manifest.web.root != "."
    {
        let web_dir = app.manifest_dir.join(&manifest.web.root);
        if web_dir.is_dir() {
            return vec![web_dir];
        }
    }
    Vec::new()
}

/// Started static HTTP server details for `nve dev`.
pub(crate) struct StartedDevWebServer {
    pub port: u16,
    pub url: String,
    pub banner_detail: &'static str,
}

/// Binds and spawns the static HTTP server for the active [`DevWebTopology`].
pub(crate) fn start_dev_web_server(
    topology: &DevWebTopology,
    host: &str,
    web_port_req: u16,
    ws_port: u16,
    web_lock: Arc<RwLock<()>>,
) -> Result<Option<StartedDevWebServer>, String> {
    match topology {
        DevWebTopology::Disabled => Ok(None),
        DevWebTopology::WorkspaceWebShell { web_shell_dir, .. } => {
            let web_bind = ws_bind_addr(host, web_port_req);
            let listener = TcpListener::bind(&web_bind)
                .map_err(|e| format!("failed to bind web-shell HTTP {web_bind}: {e}"))?;
            let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(web_port_req);
            let redirect: static_http::Redirect =
                Arc::new(move |target, req_host| web_dev_redirect(target, req_host, ws_port));
            let serve_root = web_shell_dir.clone();
            std::thread::spawn(move || {
                static_http::serve(listener, serve_root, web_lock, Some(redirect));
            });
            Ok(Some(StartedDevWebServer {
                port: actual_port,
                url: format!("http://127.0.0.1:{actual_port}/"),
                banner_detail: "dev bundle, rebuilt on save; pass --no-web to skip",
            }))
        }
        DevWebTopology::StandaloneApp { pwa_dir, web_index, .. } => {
            let listener = TcpListener::bind(("127.0.0.1", web_port_req))
                .map_err(|e| format!("failed to bind http://127.0.0.1:{web_port_req}: {e}"))?;
            let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(web_port_req);
            let redirect = static_http::custom_index_redirect(web_index);
            let serve_root = pwa_dir.clone();
            std::thread::spawn(move || {
                static_http::serve(listener, serve_root, web_lock, redirect);
            });
            Ok(Some(StartedDevWebServer {
                port: actual_port,
                url: format!("http://localhost:{actual_port}/"),
                banner_detail: "standalone PWA, rebuilt on save; pass --no-web to skip",
            }))
        }
    }
}

/// Runs one incremental Web rebuild for the active [`DevWebTopology`], returning the bundle content
/// hash on success.
pub(crate) fn rebuild_dev_web(
    topology: &DevWebTopology,
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    web_toolchain_slot: &Mutex<Option<WebShellToolchain>>,
    web_lock: &RwLock<()>,
) -> Result<Option<String>, String> {
    match topology {
        DevWebTopology::Disabled => Ok(None),
        DevWebTopology::WorkspaceWebShell { web_out_dir, .. } => {
            let toolchain = {
                let mut guard = web_toolchain_slot.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(tc) = guard.clone() {
                    tc
                } else {
                    let tc = web_shell::prepare_web_shell_toolchain(sdk_root.path())?;
                    *guard = Some(tc.clone());
                    tc
                }
            };
            let staged = web_shell::stage_web_shell_dev_bundle(
                sdk_root.path(),
                &app.target_directory,
                web_out_dir,
                &toolchain,
            )?;
            let hash = staged.hash().to_owned();
            let _serving_paused = web_lock.write();
            web_shell::publish_staged_bundle(staged, web_out_dir)?;
            Ok(Some(hash))
        }
        DevWebTopology::StandaloneApp { out_dir, .. } => {
            let _serving_paused = web_lock.write();
            let built = web_bundle::build_web_app(app, sdk_root, manifest, out_dir, false)?;
            let hash = web_shell::hash_staged_bundle_dir(&built.pwa_dir)?;
            Ok(Some(hash))
        }
    }
}
