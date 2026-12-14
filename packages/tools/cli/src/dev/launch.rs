//! Unified Expo-style preview target launching (`ios`, `ios-sim`, `android`, `desktop`, `macos`,
//! `windows`, `gtk`, `qt`, `skia`, `tui`, `web`) and existing live-session reuse for `nv dev` and
//! `nv run --pair-dev`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use crate::build::android::apksim::spawn_android_apksim_detached;
use crate::build::android::bundle::build_android_apk;
use crate::build::android::run::run_android_apk;
use crate::build::apple::devicectl::launch_ios_device_app;
use crate::build::apple::ios_bundle::{build_ios_sim_app, launch_ios_sim_app};
use crate::build::apple::ios_device::{build_ios_device_app, IosDeviceBuildOptions};
use crate::build::host_cache::HostShell;
use crate::build::pipeline::{detect_linux_default_shell, resolved_out_dir, BuildTarget};
use crate::build::signing::SigningCliArgs;
use crate::build::options::AppFeatureSelection;
use crate::cargo_env::{AppContext, BuildProfile, NvSdkRoot};

use super::session::{discover_live_session, DevSessionInfo};
use super::shutdown::DevShutdownCoordinator;
use super::skia::run_desktop_shell_subprocess;
use super::tty::DevLogSink;
use super::tui::{run_tui_dev_session, TuiSessionConfig};

/// Target platform launched directly from `nv dev -t <target>` or interactive TTY shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevLaunchTarget {
    Ios,
    IosSim,
    Android,
    AndroidSim,
    Desktop,
    Macos,
    Windows,
    Gtk,
    Qt,
    Skia,
    Tui,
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
        } else if s.eq_ignore_ascii_case("android") || s.eq_ignore_ascii_case("apk") {
            Ok(Self::Android)
        } else if s.eq_ignore_ascii_case("android-sim") || s.eq_ignore_ascii_case("apksim") {
            Ok(Self::AndroidSim)
        } else if s.eq_ignore_ascii_case("desktop") {
            Ok(Self::Desktop)
        } else if s.eq_ignore_ascii_case("macos") {
            Ok(Self::Macos)
        } else if s.eq_ignore_ascii_case("windows") {
            Ok(Self::Windows)
        } else if s.eq_ignore_ascii_case("gtk") {
            Ok(Self::Gtk)
        } else if s.eq_ignore_ascii_case("qt") {
            Ok(Self::Qt)
        } else if s.eq_ignore_ascii_case("skia") {
            Ok(Self::Skia)
        } else if s.eq_ignore_ascii_case("tui") {
            Ok(Self::Tui)
        } else if s.eq_ignore_ascii_case("web") {
            Ok(Self::Web)
        } else {
            Err(format!(
                "unknown `nv dev --target` '{raw}' (expected one of: ios, ios-sim, android, android-sim, desktop, macos, windows, gtk, qt, skia, tui, web)"
            ))
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ios => "iPhone (ios)",
            Self::IosSim => "iOS Simulator (ios-sim)",
            Self::Android => "Android (android)",
            Self::AndroidSim => "Android apksim (android-sim)",
            Self::Desktop => "Desktop (OS-native)",
            Self::Macos => "macOS Desktop (macos)",
            Self::Windows => "Windows Desktop (windows)",
            Self::Gtk => "GTK4 Desktop (gtk)",
            Self::Qt => "Qt6 Desktop (qt)",
            Self::Skia => "Skia Desktop (skia)",
            Self::Tui => "Terminal (tui)",
            Self::Web => "Web browser (web)",
        }
    }

    pub(crate) const fn uses_pairing(self) -> bool {
        matches!(self, Self::Ios | Self::IosSim | Self::Android | Self::AndroidSim)
    }

    pub(crate) const fn is_desktop(self) -> bool {
        matches!(
            self,
            Self::Desktop
                | Self::Macos
                | Self::Windows
                | Self::Gtk
                | Self::Qt
                | Self::Skia
                | Self::Tui
        )
    }

    pub(crate) const fn explicit_desktop_shell(self) -> Option<HostShell> {
        match self {
            Self::Macos => Some(HostShell::Macos),
            Self::Windows => Some(HostShell::Windows),
            Self::Gtk => Some(HostShell::Gtk),
            Self::Qt => Some(HostShell::Qt),
            Self::Skia => Some(HostShell::Skia),
            Self::Tui => Some(HostShell::Tui),
            _ => None,
        }
    }

    /// Resolves a desktop target to a concrete [`HostShell`] for `host_os` (`Desktop` uses the
    /// manifest's `[app.shell]` override when set, else `Macos` / `Windows` / `linux_default()`).
    pub(crate) fn resolve_desktop_shell_for_os(
        self,
        host_os: &str,
        manifest: &NvManifest,
        linux_default: impl FnOnce() -> HostShell,
    ) -> Option<HostShell> {
        if let Some(explicit) = self.explicit_desktop_shell() {
            return Some(explicit);
        }
        if self == Self::Desktop {
            return Some(default_desktop_shell_for_os(host_os, manifest, linux_default));
        }
        None
    }
}

/// Resolves the host OS default desktop shell (honoring `nativeview.toml [app.shell]` if set):
/// `Macos` on macOS, `Windows` on Windows, `linux_default()` on Linux, `Skia` otherwise.
pub(crate) fn default_desktop_shell_for_os(
    host_os: &str,
    manifest: &NvManifest,
    linux_default: impl FnOnce() -> HostShell,
) -> HostShell {
    match host_os {
        "macos" => manifest
            .app
            .shell
            .macos
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Macos | HostShell::Skia | HostShell::Tui))
            .unwrap_or(HostShell::Macos),
        "windows" => manifest
            .app
            .shell
            .windows
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Windows | HostShell::Skia | HostShell::Tui))
            .unwrap_or(HostShell::Windows),
        "linux" => manifest
            .app
            .shell
            .linux
            .as_deref()
            .and_then(|s| HostShell::parse(s).ok())
            .filter(|s| matches!(s, HostShell::Gtk | HostShell::Qt | HostShell::Skia | HostShell::Tui))
            .unwrap_or_else(linux_default),
        _ => HostShell::Skia,
    }
}

/// Validates that `shell` can run natively on `host_os`.
pub(crate) fn validate_desktop_shell_for_host_os(
    shell: HostShell,
    host_os: &str,
) -> Result<(), String> {
    let required = match shell {
        HostShell::Macos => "macos",
        HostShell::Windows => "windows",
        HostShell::Gtk | HostShell::Qt => "linux",
        HostShell::Skia | HostShell::Tui => return Ok(()),
        HostShell::View | HostShell::Compose => {
            return Err(format!("`--shell {}` is an Android shell, not a desktop shell", shell.as_str()));
        }
    };
    if host_os != required {
        return Err(format!(
            "cannot launch desktop shell '{}' on host OS '{host_os}' (use `--shell skia`, `--shell tui`, or a native '{host_os}' shell)",
            shell.as_str()
        ));
    }
    Ok(())
}

/// Resolved `nv dev` desktop preview + optional Android shell selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedDevMode {
    pub desktop_shell: Option<HostShell>,
    pub android_shell: Option<AndroidShell>,
    pub explicit_desktop: bool,
}

/// Validates `nv dev` flag combinations and resolves the active desktop preview shell (pure,
/// deterministic, and race-free).
///
/// Compatibility rules for `--companion` / `--companion-target`:
/// - Incompatible with `--no-pair` (pairing is required to emit the `nv://pair?...` URI).
/// - Suppresses compiling the default OS-native desktop host shell unless an explicit desktop
///   preview flag (`--skia`, `--shell`, or desktop `--target`) is also passed.
/// - Combining `--companion` with daemon-startup flags (`--skia`, `--shell`, `--web`,
///   `--pair-token`, explicit port/host flags, `--auto-ports`, `--watch`, `--no-mdns`) starts a
///   fresh daemon instead of reusing an existing running session.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_dev_mode_for_os(
    skia: bool,
    shell_opt: Option<&str>,
    parsed_target: Option<DevLaunchTarget>,
    headless: bool,
    web: bool,
    pair: bool,
    no_pair: bool,
    companion: bool,
    manifest: &NvManifest,
    has_sdk_root: bool,
    host_os: &str,
    linux_default: impl FnOnce() -> HostShell,
) -> Result<ResolvedDevMode, String> {
    if no_pair && parsed_target.is_some_and(DevLaunchTarget::uses_pairing) {
        return Err(
            "`--no-pair` cannot be combined with `--target ios`, `--target ios-sim`, or `--target android`"
                .to_owned(),
        );
    }
    if no_pair && companion {
        return Err(
            "`--no-pair` cannot be combined with `--companion` or `--companion-target`".to_owned(),
        );
    }

    let mut explicit_desktop_shell: Option<HostShell> = None;
    let mut android_shell: Option<AndroidShell> = None;
    if let Some(raw_shell) = shell_opt {
        let parsed = HostShell::parse(raw_shell)?;
        if matches!(parsed_target, Some(DevLaunchTarget::Android | DevLaunchTarget::AndroidSim)) {
            match parsed {
                HostShell::View => android_shell = Some(AndroidShell::View),
                HostShell::Compose => android_shell = Some(AndroidShell::Compose),
                other => {
                    return Err(format!(
                        "`--shell {}` is not valid with `--target android`/`android-sim` (expected: view, compose)",
                        other.as_str()
                    ));
                }
            }
        } else {
            match parsed {
                HostShell::Macos
                | HostShell::Windows
                | HostShell::Gtk
                | HostShell::Qt
                | HostShell::Skia
                | HostShell::Tui => explicit_desktop_shell = Some(parsed),
                other => {
                    return Err(format!(
                        "`--shell {}` is only valid with `--target android` (expected desktop shell: macos, windows, gtk, qt, skia, tui)",
                        other.as_str()
                    ));
                }
            }
        }
    }

    let tui_requested =
        explicit_desktop_shell == Some(HostShell::Tui) || parsed_target == Some(DevLaunchTarget::Tui);
    if headless && skia {
        return Err("`--headless` cannot be combined with `--skia`".to_owned());
    }
    if headless && explicit_desktop_shell.is_some() && !tui_requested {
        return Err("`--headless` cannot be combined with `--shell`".to_owned());
    }
    if headless && parsed_target.is_some_and(DevLaunchTarget::is_desktop) && !tui_requested {
        return Err("`--headless` cannot be combined with a desktop `--target`".to_owned());
    }
    if skia
        && let Some(s) = explicit_desktop_shell
        && s != HostShell::Skia
    {
        return Err(format!(
            "`--skia` conflicts with `--shell {}` (omit `--skia` or pass `--shell skia`)",
            s.as_str()
        ));
    }
    if skia
        && let Some(t) = parsed_target
        && let Some(ts) = t.explicit_desktop_shell()
        && ts != HostShell::Skia
    {
        return Err(format!("`--skia` conflicts with `--target {}`", t.label()));
    }
    if let Some(s) = explicit_desktop_shell
        && let Some(t) = parsed_target
    {
        if !t.is_desktop() {
            return Err(format!(
                "`--shell {}` cannot be combined with `--target {}`",
                s.as_str(),
                t.label()
            ));
        }
        if let Some(ts) = t.explicit_desktop_shell()
            && ts != s
        {
            return Err(format!(
                "`--shell {}` conflicts with `--target {}`",
                s.as_str(),
                t.label()
            ));
        }
    }

    let (desktop_shell, explicit_desktop) = if headless && !tui_requested {
        (None, false)
    } else if skia {
        (Some(HostShell::Skia), true)
    } else if let Some(s) = explicit_desktop_shell {
        (Some(s), true)
    } else if let Some(t) = parsed_target {
        if let Some(s) = t.resolve_desktop_shell_for_os(host_os, manifest, linux_default) {
            (Some(s), true)
        } else {
            (None, false)
        }
    } else if web || pair || companion {
        (None, false)
    } else if has_sdk_root {
        (
            Some(default_desktop_shell_for_os(host_os, manifest, linux_default)),
            false,
        )
    } else {
        (None, false)
    };

    if let Some(shell) = desktop_shell {
        validate_desktop_shell_for_host_os(shell, host_os)?;
    }

    Ok(ResolvedDevMode {
        desktop_shell,
        android_shell,
        explicit_desktop,
    })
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
                &app.target_directory, &app.lib_name, BuildTarget::Ios, None, None, &app.workspace_root,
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
                &app.target_directory, &app.lib_name, BuildTarget::IosSim, None, None, &app.workspace_root,
            );
            let built = build_ios_sim_app(
                app,
                sdk,
                manifest,
                &out_dir,
                BuildProfile::Debug,
                true,
                false,
                AppFeatureSelection::default(), None,
                true,
                false,
                None,
                &SigningCliArgs::default(),
            )?;
            launch_ios_sim_app(&built.app_bundle, &built.bundle_id, device, headless, Some(pair_uri), None, &[])
        }
        _ => Err(format!("'{}' is not an iOS paired target", target.label())),
    }
}

/// Builds and launches a thin-client `--pair-only` Android APK connected to `pair_uri` via `adb` or `apksim`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn launch_paired_android_target(
    target: DevLaunchTarget, app: &AppContext, sdk_root: Option<&NvSdkRoot>, manifest: &NvManifest,
    pair_uri: &str, device: Option<&str>, headless: bool, shell_override: Option<AndroidShell>,
) -> Result<(), String> {
    let sdk = sdk_root.ok_or_else(|| {
        "NV SDK root is required to launch Android targets (run `nv sdk install` or set NV_SDK_ROOT)".to_owned()
    })?;
    let shell = shell_override.or(manifest.app.shell.android).unwrap_or(AndroidShell::View);
    let host_shell = match shell { AndroidShell::View => HostShell::View, AndroidShell::Compose => HostShell::Compose };
    let build_target = if target == DevLaunchTarget::AndroidSim { BuildTarget::AndroidSim } else { BuildTarget::Android };
    let out_dir = resolved_out_dir(&app.target_directory, &app.lib_name, build_target, Some(host_shell), None, &app.workspace_root);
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
        run_android_apk(&built.apk_path, &built.app_id, built.shell, device, Some(pair_uri))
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
        DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => {
            let info = ctx.session_info.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let uri = info.pair_uri.ok_or_else(|| {
                "pairing server is not running (restart `nv dev` without `--no-pair` or wait for initial build)".to_owned()
            })?;
            launch_paired_android_target(
                target, &ctx.app, ctx.sdk_root.as_ref(), &ctx.manifest, &uri,
                ctx.device.as_deref(), ctx.headless, ctx.android_shell,
            )
        }
        DevLaunchTarget::Tui => {
            let sdk = ctx.sdk_root.as_ref().ok_or_else(|| {
                "TUI preview requires an NV SDK root (run `nv sdk install` or set NV_SDK_ROOT)"
                    .to_owned()
            })?;
            let live_dylib = ctx.dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let session = TuiSessionConfig {
                dylib_path: &live_dylib, ws_url: &ctx.client_ws_url, log_path: &ctx.tui_log_path,
                screenshot_path: &ctx.tui_screenshot_path, dev_log: &ctx.dev_log,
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
            let live_dylib = ctx.dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
    !opts.companion && opts.companion_target.is_none() && !opts.skia && !opts.web
        && opts.pair_token.is_none() && !opts.auto_ports && opts.watch.is_empty()
        && opts.host == super::DEFAULT_DEV_HOST && opts.port == super::DEFAULT_DEV_PORT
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
        DevLaunchTarget::IosSim | DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => session.pair_uri?,
        _ => return None,
    };
    println!(
        "==> Reusing live `nv dev` session for '{}' (pid {}) -> launching {}...",
        session.package,
        session.pid,
        target.label(),
    );
    match target {
        DevLaunchTarget::Android | DevLaunchTarget::AndroidSim => Some(launch_paired_android_target(
            target, app, sdk_root, manifest, &uri, device, headless, android_shell,
        )),
        _ => Some(launch_paired_ios_target(
            target, app, sdk_root, manifest, &uri, device, team, headless,
        )),
    }
}
