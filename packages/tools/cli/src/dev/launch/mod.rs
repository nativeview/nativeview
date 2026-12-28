//! Unified Expo-style preview target launching (`ios`, `ios-sim`, `android`, `desktop`, `macos`,
//! `windows`, `gtk`, `qt`, `skia`, `tui`, `web`) and existing live-session reuse for `nv dev` and
//! `nv run --pair-dev`.

mod mode;
pub(crate) mod runner;

pub(crate) use mode::{
    DevLaunchTarget, resolve_dev_mode_for_os, validate_desktop_shell_for_host_os,
};

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use crate::build::android::apksim::spawn_android_apksim_detached;
use crate::build::android::bundle::build_android_apk;
use crate::build::android::run::run_android_apk;
use crate::build::apple::devicectl::launch_ios_device_app;
use crate::build::apple::ios_bundle::{build_ios_sim_app, launch_ios_sim_app};
use crate::build::apple::ios_device::{IosDeviceBuildOptions, build_ios_device_app};
use crate::build::host_cache::HostShell;
use crate::build::options::AppFeatureSelection;
use crate::build::pipeline::{BuildTarget, detect_linux_default_shell, resolved_out_dir};
use crate::build::signing::SigningCliArgs;
use crate::cargo_env::{AppContext, BuildProfile, NvSdkRoot};

use super::session::{DevSessionInfo, discover_live_session};
use super::shutdown::DevShutdownCoordinator;
use super::skia::run_desktop_shell_subprocess;
use super::tty::DevLogSink;
use super::tui::{TuiSessionConfig, run_tui_dev_session};

/// Shared runtime state required to launch a connected preview target from `nv dev`.
#[derive(Clone)]
pub(crate) struct DevLaunchContext {
    pub app: AppContext,
    pub sdk_root: Option<NvSdkRoot>,
    pub manifest: NvManifest,
    pub device: Option<String>,
    pub team: Option<String>,
    pub headless: bool,
    pub companion_target: Option<super::companion::CompanionTarget>,
    pub android_shell: Option<AndroidShell>,
    pub client_ws_url: String,
    pub web_url: Option<String>,
    pub dylib_path: Arc<Mutex<PathBuf>>,
    pub session_info: Arc<Mutex<DevSessionInfo>>,
    pub dev_log: Arc<DevLogSink>,
    pub shutdown: Arc<DevShutdownCoordinator>,
    pub tui_log_path: PathBuf,
    pub tui_screenshot_path: PathBuf,
}

/// Opens `url` in the host OS default browser.
pub(crate) fn open_url_in_browser(url: &str) -> Result<(), String> {
    let status = if cfg!(target_os = "macos") {
        Command::new("open").arg(url).status()
    } else if cfg!(target_os = "windows") {
        Command::new("cmd").args(["/C", "start", "", url]).status()
    } else {
        Command::new("xdg-open").arg(url).status()
    }
    .map_err(|e| format!("failed to open browser for '{url}': {e}"))?;
    if !status.success() {
        return Err(format!("browser launcher exited with {status} for '{url}'"));
    }
    Ok(())
}

/// Builds and launches a thin-client iPhone or iOS Simulator shell connected to `pair_uri`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn launch_paired_ios_target(
    target: DevLaunchTarget,
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    pair_uri: &str,
    device: Option<&str>,
    team: Option<&str>,
    headless: bool,
) -> Result<(), String> {
    let sdk = sdk_root.ok_or_else(|| {
        "NV SDK root is required to launch iOS targets (run `nv sdk install` or set NV_SDK_ROOT)"
            .to_owned()
    })?;
    match target {
        DevLaunchTarget::Ios => {
            let out_dir = resolved_out_dir(
                &app.target_directory,
                &app.lib_name,
                BuildTarget::Ios,
                None,
                None,
                &app.workspace_root,
            );
            let ios_opts = IosDeviceBuildOptions {
                pair_only: true,
                pair_uri: Some(pair_uri.to_owned()),
                team_id: team.map(str::to_owned),
                xcode_only: false,
                open_xcode: false,
                app_clip: false,
                clip_url: None,
                ..IosDeviceBuildOptions::default()
            };
            let built = build_ios_device_app(
                app,
                sdk,
                manifest,
                &out_dir,
                BuildProfile::Debug,
                None,
                true,
                false,
                AppFeatureSelection::default(),
                None,
                &ios_opts,
            )?;
            let bundle = built
                .app_bundle
                .ok_or_else(|| "no signed iOS .app bundle was built for launch".to_owned())?;
            launch_ios_device_app(&bundle, &built.bundle_id, device, Some(pair_uri), None, &[])
        }
        DevLaunchTarget::IosSim => {
            let out_dir = resolved_out_dir(
                &app.target_directory,
                &app.lib_name,
                BuildTarget::IosSim,
                None,
                None,
                &app.workspace_root,
            );
            let built = build_ios_sim_app(
                app,
                sdk,
                manifest,
                &out_dir,
                BuildProfile::Debug,
                true,
                false,
                AppFeatureSelection::default(),
                None,
                true,
                false,
                None,
                &SigningCliArgs::default(),
            )?;
            launch_ios_sim_app(
                &built.app_bundle,
                &built.bundle_id,
                device,
                headless,
                Some(pair_uri),
                None,
                &[],
            )
        }
        _ => Err(format!("'{}' is not an iOS paired target", target.label())),
    }
}

/// Builds and launches a thin-client `--pair-only` Android APK connected to `pair_uri` via `adb` or `apksim`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn launch_paired_android_target(
    target: DevLaunchTarget,
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    pair_uri: &str,
    device: Option<&str>,
    headless: bool,
    shell_override: Option<AndroidShell>,
) -> Result<(), String> {
    let sdk = sdk_root.ok_or_else(|| {
        "NV SDK root is required to launch Android targets (run `nv sdk install` or set NV_SDK_ROOT)".to_owned()
    })?;
    let shell = shell_override
        .or(manifest.app.shell.android)
        .unwrap_or(AndroidShell::View);
    let host_shell = match shell {
        AndroidShell::View => HostShell::View,
        AndroidShell::Compose => HostShell::Compose,
    };
    let build_target = if target == DevLaunchTarget::AndroidSim {
        BuildTarget::AndroidSim
    } else {
        BuildTarget::Android
    };
    let out_dir = resolved_out_dir(
        &app.target_directory,
        &app.lib_name,
        build_target,
        Some(host_shell),
        None,
        &app.workspace_root,
    );
    let built = build_android_apk(
        app,
        sdk,
        manifest,
        shell,
        &out_dir,
        BuildProfile::Debug,
        true,
        false,
        AppFeatureSelection::default(),
        true,
        &SigningCliArgs::default(),
    )?;
    if target == DevLaunchTarget::AndroidSim {
        spawn_android_apksim_detached(&built.apk_path, device, headless, Some(pair_uri))
    } else {
        run_android_apk(
            &built.apk_path,
            &built.app_id,
            built.shell,
            device,
            Some(pair_uri),
            None,
        )
    }
}

/// Launches `target` against the active in-process `nv dev` session.
pub(crate) fn launch_target_for_session(
    target: DevLaunchTarget,
    ctx: &DevLaunchContext,
) -> Result<(), String> {
    match target {
        DevLaunchTarget::Ios => {
            let info = ctx
                .session_info
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let uri = info.pair_lan_uri.or(info.pair_uri).ok_or_else(|| {
                "pairing server is not running (restart `nv dev` without `--no-pair` or wait for initial build)"
                    .to_owned()
            })?;
            launch_paired_ios_target(
                DevLaunchTarget::Ios,
                &ctx.app,
                ctx.sdk_root.as_ref(),
                &ctx.manifest,
                &uri,
                ctx.device.as_deref(),
                ctx.team.as_deref(),
                ctx.headless,
            )
        }
        DevLaunchTarget::IosSim => {
            let info = ctx
                .session_info
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let uri = info.pair_uri.ok_or_else(|| {
                "pairing server is not running (restart `nv dev` without `--no-pair` or wait for initial build)"
                    .to_owned()
            })?;
            launch_paired_ios_target(
                DevLaunchTarget::IosSim,
                &ctx.app,
                ctx.sdk_root.as_ref(),
                &ctx.manifest,
                &uri,
                ctx.device.as_deref(),
                ctx.team.as_deref(),
                ctx.headless,
            )
        }
        DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => {
            let info = ctx
                .session_info
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let uri = info.pair_uri.ok_or_else(|| {
                "pairing server is not running (restart `nv dev` without `--no-pair` or wait for initial build)".to_owned()
            })?;
            launch_paired_android_target(
                target,
                &ctx.app,
                ctx.sdk_root.as_ref(),
                &ctx.manifest,
                &uri,
                ctx.device.as_deref(),
                ctx.headless,
                ctx.android_shell,
            )
        }
        DevLaunchTarget::Tui => {
            let sdk = ctx.sdk_root.as_ref().ok_or_else(|| {
                "TUI preview requires an NV SDK root (run `nv sdk install` or set NV_SDK_ROOT)"
                    .to_owned()
            })?;
            let live_dylib = ctx
                .dylib_path
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let session = TuiSessionConfig {
                dylib_path: &live_dylib,
                ws_url: &ctx.client_ws_url,
                log_path: &ctx.tui_log_path,
                screenshot_path: &ctx.tui_screenshot_path,
                dev_log: &ctx.dev_log,
                shutdown: Some(&ctx.shutdown),
            };
            run_tui_dev_session(&ctx.app, sdk, &session, ctx.headless).map(|_| ())
        }
        DevLaunchTarget::Desktop
        | DevLaunchTarget::Macos
        | DevLaunchTarget::Windows
        | DevLaunchTarget::Gtk
        | DevLaunchTarget::Qt
        | DevLaunchTarget::Skia => {
            let sdk = ctx.sdk_root.as_ref().ok_or_else(|| {
                "Desktop preview requires an NV SDK root (run `nv sdk install` or set NV_SDK_ROOT)"
                    .to_owned()
            })?;
            let shell = target
                .resolve_desktop_shell_for_os(
                    std::env::consts::OS,
                    &ctx.manifest,
                    detect_linux_default_shell,
                )
                .unwrap_or(HostShell::Skia);
            validate_desktop_shell_for_host_os(shell, std::env::consts::OS)?;
            let live_dylib = ctx
                .dylib_path
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            run_desktop_shell_subprocess(
                shell,
                &ctx.app,
                sdk,
                &ctx.manifest,
                &live_dylib,
                &ctx.client_ws_url,
                Some(&ctx.shutdown),
            )
        }
        DevLaunchTarget::Web => {
            let url = ctx.web_url.as_deref().ok_or_else(|| {
                "web dev server is not enabled for this session (start `nv dev --web` to serve Web WASM)"
                    .to_owned()
            })?;
            println!("==> Opening {url} in browser...");
            open_url_in_browser(url)
        }
    }
}

/// Returns `true` when `opts` requests a paired `--target` launch without conflicting
/// daemon-startup or `--companion` flags so an already-running daemon can be reused safely.
pub(crate) fn can_reuse_running_daemon_for_target(opts: &super::DevOptions) -> bool {
    !opts.companion
        && opts.companion_target.is_none()
        && !opts.skia
        && !opts.web
        && opts.pair_token.is_none()
        && !opts.auto_ports
        && opts.watch.is_empty()
        && opts.host == super::DEFAULT_DEV_HOST
        && opts.port == super::DEFAULT_DEV_PORT
        && opts.web_port == super::DEFAULT_DEV_WEB_PORT
        && opts.pair_udp_port == super::DEFAULT_PAIR_UDP_PORT
        && opts.pair_ws_port == super::DEFAULT_PAIR_WS_PORT
}

/// If a live `nv dev` session with pairing is already running for `(session_root, app.package_name)`,
/// reuses it to launch `target` directly without starting a duplicate daemon.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_reuse_running_session_for_target(
    target: DevLaunchTarget,
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    session_root: &Path,
    device: Option<&str>,
    team: Option<&str>,
    headless: bool,
    android_shell: Option<AndroidShell>,
) -> Option<Result<(), String>> {
    if !target.uses_pairing() {
        return None;
    }
    let session =
        discover_live_session(&app.target_directory, session_root, Some(&app.package_name)).ok()?;
    let uri = match target {
        DevLaunchTarget::Ios => session.pair_lan_uri.or(session.pair_uri)?,
        DevLaunchTarget::IosSim | DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => {
            session.pair_uri?
        }
        _ => return None,
    };
    println!(
        "==> Reusing live `nv dev` session for '{}' (pid {}) -> launching {}...",
        session.package,
        session.pid,
        target.label(),
    );
    match target {
        DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => {
            Some(launch_paired_android_target(
                target,
                app,
                sdk_root,
                manifest,
                &uri,
                device,
                headless,
                android_shell,
            ))
        }
        _ => Some(launch_paired_ios_target(
            target, app, sdk_root, manifest, &uri, device, team, headless,
        )),
    }
}
