//! Unified Expo-style preview target launching (`ios`, `ios-sim`, `skia`, `web`) and existing
//! live-session reuse for `nv dev` and `nv run --pair-dev`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use nativeview_cli::manifest::NvManifest;

use crate::build::apple::devicectl::launch_ios_device_app;
use crate::build::apple::ios_bundle::{build_ios_sim_app, launch_ios_sim_app};
use crate::build::apple::ios_device::{build_ios_device_app, IosDeviceBuildOptions};
use crate::build::pipeline::{resolved_out_dir, BuildTarget};
use crate::cargo_env::{AppContext, NvSdkRoot};

use super::session::{discover_live_session, DevSessionInfo};
use super::skia::run_skia_shell_subprocess;

/// Target platform launched directly from `nv dev -t <target>` or interactive TTY shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevLaunchTarget {
    Ios,
    IosSim,
    Skia,
    Web,
}

impl DevLaunchTarget {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("ios") || s.eq_ignore_ascii_case("iphone") {
            Ok(Self::Ios)
        } else if s.eq_ignore_ascii_case("ios-sim")
            || s.eq_ignore_ascii_case("sim")
            || s.eq_ignore_ascii_case("simulator")
        {
            Ok(Self::IosSim)
        } else if s.eq_ignore_ascii_case("skia") || s.eq_ignore_ascii_case("desktop") {
            Ok(Self::Skia)
        } else if s.eq_ignore_ascii_case("web") {
            Ok(Self::Web)
        } else {
            Err(format!(
                "unknown `nv dev --target` '{raw}' (expected one of: ios, ios-sim, skia, web)"
            ))
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ios => "iPhone (ios)",
            Self::IosSim => "iOS Simulator (ios-sim)",
            Self::Skia => "Skia Desktop (skia)",
            Self::Web => "Web browser (web)",
        }
    }

    pub(crate) const fn uses_pairing(self) -> bool {
        matches!(self, Self::Ios | Self::IosSim)
    }
}

/// Shared runtime state required to launch a connected preview target from `nv dev`.
#[derive(Clone)]
pub(crate) struct DevLaunchContext {
    pub app: AppContext,
    pub sdk_root: Option<NvSdkRoot>,
    pub manifest: NvManifest,
    pub device: Option<String>,
    pub team: Option<String>,
    pub headless: bool,
    pub client_ws_url: String,
    pub web_url: Option<String>,
    pub dylib_path: Arc<Mutex<PathBuf>>,
    pub session_info: Arc<Mutex<DevSessionInfo>>,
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
            };
            let built = build_ios_device_app(app, sdk, manifest, &out_dir, false, &ios_opts)?;
            let bundle = built
                .app_bundle
                .ok_or_else(|| "no signed iOS .app bundle was built for launch".to_owned())?;
            launch_ios_device_app(&bundle, &built.bundle_id, device, Some(pair_uri), &[])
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
            let built = build_ios_sim_app(app, sdk, manifest, &out_dir, false, true)?;
            launch_ios_sim_app(
                &built.app_bundle,
                &built.bundle_id,
                device,
                headless,
                Some(pair_uri),
                &[],
            )
        }
        _ => Err(format!("'{}' is not an iOS paired target", target.label())),
    }
}

/// Launches `target` against the active in-process `nv dev` session.
pub(crate) fn launch_target_for_session(
    target: DevLaunchTarget,
    ctx: &DevLaunchContext,
) -> Result<(), String> {
    match target {
        DevLaunchTarget::Ios => {
            let info = ctx.session_info.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
            let info = ctx.session_info.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
        DevLaunchTarget::Skia => {
            let sdk = ctx.sdk_root.as_ref().ok_or_else(|| {
                "Skia preview requires an NV SDK root (run `nv sdk install` or set NV_SDK_ROOT)"
                    .to_owned()
            })?;
            let live_dylib = ctx.dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
            run_skia_shell_subprocess(&ctx.app, sdk, &ctx.manifest, &live_dylib, &ctx.client_ws_url)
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
) -> Option<Result<(), String>> {
    if !target.uses_pairing() {
        return None;
    }
    let session = discover_live_session(&app.target_directory, session_root, Some(&app.package_name)).ok()?;
    let uri = match target {
        DevLaunchTarget::Ios => session.pair_lan_uri.or(session.pair_uri)?,
        DevLaunchTarget::IosSim => session.pair_uri?,
        _ => return None,
    };
    println!(
        "==> Reusing live `nv dev` session for '{}' (pid {}) -> launching {}...",
        session.package,
        session.pid,
        target.label(),
    );
    Some(launch_paired_ios_target(
        target, app, sdk_root, manifest, &uri, device, team, headless,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dev_launch_targets_and_aliases() {
        assert_eq!(DevLaunchTarget::parse("ios").unwrap(), DevLaunchTarget::Ios);
        assert_eq!(DevLaunchTarget::parse("iphone").unwrap(), DevLaunchTarget::Ios);
        assert_eq!(DevLaunchTarget::parse("ios-sim").unwrap(), DevLaunchTarget::IosSim);
        assert_eq!(DevLaunchTarget::parse("simulator").unwrap(), DevLaunchTarget::IosSim);
        assert_eq!(DevLaunchTarget::parse("skia").unwrap(), DevLaunchTarget::Skia);
        assert_eq!(DevLaunchTarget::parse("desktop").unwrap(), DevLaunchTarget::Skia);
        assert_eq!(DevLaunchTarget::parse("web").unwrap(), DevLaunchTarget::Web);
        assert!(DevLaunchTarget::parse("bogus").is_err());
    }
}
