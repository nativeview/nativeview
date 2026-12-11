//! Desktop and terminal host shell (`nv_macos_shell`, `nv_windows_shell`, `nv_gtk_shell`,
//! `nv_qt_shell`, `nativeview-skia-shell`, and `nativeview-tui-shell`) subprocess launch,
//! `NvSdkRoot` binary resolution, `NvManifest` args, cached macOS `.app` TCC wrapping, TUI TTY
//! handoff, and RAII child cleanup for `nv dev`.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use nativeview_cli::manifest::NvManifest;

use crate::build::apple::macos_bundle::{macos_bundle_id, package_or_reuse_macos_dev_bundle};
use crate::build::host_cache::{ensure_host_shell, HostShell};
use crate::build::pipeline::append_manifest_shell_args;
use crate::cargo_env::{AppContext, NvSdkRoot};

use super::tty::{plan_tui_handoff, DevLogSink, TuiHandoffMode};

pub(crate) const DEFAULT_TUI_HEADLESS_COLS: u16 = 80;
pub(crate) const DEFAULT_TUI_HEADLESS_ROWS: u16 = 24;

/// How `nv dev` executes a desktop preview host shell for the active app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SkiaLaunchMode {
    /// Launch the host shell binary directly with `--dylib` + `--ws` + manifest flags.
    Direct,
    /// Assemble (or reuse cached) a signed Mach-O macOS `.app` bundle under
    /// `<target_dir>/nv-dev/bundles/` (isolated from `nv build`'s `nv-apps/`) for TCC usage
    /// descriptions, entitlements, or non-standard `LSUIElement` presence, then exec
    /// `Contents/MacOS/<Executable>` directly (retaining `ChildProcessGuard` PID/stdio control)
    /// with explicit `--dylib <live_target_dylib>` and `--ws <ws_url>`.
    MacosAppBundle {
        out_dir: PathBuf,
        bundle_id: String,
    },
}

/// Deterministic launch plan computed for `nv dev` desktop preview (unit-testable without spawning).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkiaDevLaunchPlan {
    pub mode: SkiaLaunchMode,
    pub args: Vec<OsString>,
}

pub(crate) fn wait_for_skia_launch_ready(
    initial_ok: bool,
    ready_rx: &Receiver<()>,
) -> Result<(), &'static str> {
    if initial_ok {
        return Ok(());
    }
    ready_rx
        .recv()
        .map_err(|_| "watch loop terminated before first successful rebuild")
}

pub(crate) fn resolve_explicit_shell_bin(
    env_var: &str,
    explicit: &std::ffi::OsStr,
) -> Result<PathBuf, String> {
    let p = PathBuf::from(explicit);
    if !p.as_os_str().is_empty() && p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "{env_var}='{}' does not exist or is not a regular file",
            p.display()
        ))
    }
}

#[cfg(test)]
pub(crate) fn resolve_explicit_skia_shell_bin(
    explicit: &std::ffi::OsStr,
) -> Result<PathBuf, String> {
    resolve_explicit_shell_bin("NV_SKIA_SHELL_BIN", explicit)
}

pub(crate) fn resolve_desktop_shell_binary(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    host_modules: &[String],
) -> Result<PathBuf, String> {
    if let Some(pkg) = shell.cargo_shell_package() {
        let env_var = if shell == HostShell::Tui {
            "NV_TUI_SHELL_BIN"
        } else {
            "NV_SKIA_SHELL_BIN"
        };
        if let Some(explicit) = std::env::var_os(env_var) {
            return resolve_explicit_shell_bin(env_var, &explicit);
        }
        println!("[dev] ensuring binary-only host `{pkg}` is up to date...");
        let host = ensure_host_shell(sdk_root, target_dir, shell, false, &[])?;
        return Ok(host.binary_path);
    }
    let target_name = shell.cmake_target_name().unwrap_or(shell.as_str());
    println!("[dev] ensuring native host shell `{target_name}` is up to date...");
    let host = ensure_host_shell(sdk_root, target_dir, shell, false, host_modules)?;
    Ok(host.binary_path)
}

/// Computes CLI arguments for desktop host shells in `nv dev`, sharing manifest flag formatting
/// (`--presence`, `--width`, `--height`) with `build::pipeline`.
pub(crate) fn skia_shell_args(
    dylib_path: &Path,
    ws_url: &str,
    manifest: &NvManifest,
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--dylib"),
        dylib_path.as_os_str().to_os_string(),
        OsString::from("--ws"),
        OsString::from(ws_url),
    ];
    let mut manifest_args = Vec::new();
    append_manifest_shell_args(&mut manifest_args, manifest);
    args.extend(manifest_args.into_iter().map(OsString::from));
    args
}

/// Computes CLI arguments for `nativeview-tui-shell`.
///
/// Interactive dev launches pass `--dylib <path> --ws <url>` (omitting desktop GUI flags like
/// `--presence` and pixel `--width`/`--height`). Headless snapshot launches pass `--width`,
/// `--height`, and `--screenshot <path>` without `--ws`.
pub(crate) fn tui_shell_args(
    dylib_path: &Path,
    ws_url: Option<&str>,
    width: Option<u16>,
    height: Option<u16>,
    screenshot_path: Option<&Path>,
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--dylib"),
        dylib_path.as_os_str().to_os_string(),
    ];
    if let Some(ws) = ws_url
        && screenshot_path.is_none()
    {
        args.push(OsString::from("--ws"));
        args.push(OsString::from(ws));
    }
    if let Some(cols) = width {
        args.push(OsString::from("--width"));
        args.push(OsString::from(cols.to_string()));
    }
    if let Some(rows) = height {
        args.push(OsString::from("--height"));
        args.push(OsString::from(rows.to_string()));
    }
    if let Some(out) = screenshot_path {
        args.push(OsString::from("--screenshot"));
        args.push(out.as_os_str().to_os_string());
    }
    args
}

/// Computes the deterministic `nv dev` desktop/TUI launch mode and CLI arguments for `shell`.
pub(crate) fn plan_desktop_dev_launch(
    shell: HostShell,
    app: &AppContext,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
    is_macos: bool,
) -> SkiaDevLaunchPlan {
    if shell == HostShell::Tui {
        return SkiaDevLaunchPlan {
            mode: SkiaLaunchMode::Direct,
            args: tui_shell_args(dylib_path, Some(ws_url), None, None, None),
        };
    }
    let args = skia_shell_args(dylib_path, ws_url, manifest);
    let mode = if is_macos
        && matches!(shell, HostShell::Macos | HostShell::Skia)
        && manifest.requires_macos_app_bundle()
    {
        let info = app.manifest_app_info();
        let bundle_dir = if shell == HostShell::Skia {
            app.target_directory
                .join("nv-dev")
                .join("bundles")
                .join(&app.lib_name)
        } else {
            app.target_directory
                .join("nv-dev")
                .join("bundles")
                .join(format!("{}-{}", app.lib_name, shell.as_str()))
        };
        SkiaLaunchMode::MacosAppBundle {
            out_dir: bundle_dir,
            bundle_id: macos_bundle_id(manifest, &info, shell),
        }
    } else {
        SkiaLaunchMode::Direct
    };
    SkiaDevLaunchPlan { mode, args }
}

/// Computes the deterministic `nv dev --skia` launch mode and CLI arguments.
#[cfg(test)]
pub(crate) fn plan_skia_dev_launch(
    app: &AppContext,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
    is_macos: bool,
) -> SkiaDevLaunchPlan {
    plan_desktop_dev_launch(HostShell::Skia, app, manifest, dylib_path, ws_url, is_macos)
}

pub(crate) struct ChildProcessGuard(pub(crate) Option<std::process::Child>);

impl ChildProcessGuard {
    fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
        let res = self.0.as_mut().expect("ChildProcessGuard active").wait();
        if res.is_ok() {
            self.0 = None;
        }
        res
    }
}

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Spawns a host shell binary with `args`, manages lifetime via [`ChildProcessGuard`], and
/// verifies exit status.
pub(crate) fn spawn_and_wait_shell(launch_bin: &Path, args: &[OsString]) -> Result<(), String> {
    let child = ProcessCommand::new(launch_bin)
        .args(args)
        .spawn()
        .map_err(|e| format!("failed to launch '{}': {e}", launch_bin.display()))?;
    let guard = ChildProcessGuard(Some(child));
    let status = guard
        .wait()
        .map_err(|e| format!("failed waiting for '{}': {e}", launch_bin.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{}` exited with status {status}", launch_bin.display()))
    }
}

/// Launches the resolved desktop preview host shell (`macos`, `windows`, `gtk`, `qt`, or `skia`)
/// connected to `ws_url`, with cached macOS `.app` wrapping when required by `manifest`.
pub(crate) fn run_desktop_shell_subprocess(
    shell: HostShell,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    dylib_path: &Path,
    ws_url: &str,
) -> Result<(), String> {
    let plan = plan_desktop_dev_launch(
        shell,
        app,
        manifest,
        dylib_path,
        ws_url,
        cfg!(target_os = "macos"),
    );
    let shell_bin =
        resolve_desktop_shell_binary(sdk_root, &app.target_directory, shell, &app.host_modules)?;
    let launch_bin = match &plan.mode {
        SkiaLaunchMode::Direct => shell_bin,
        SkiaLaunchMode::MacosAppBundle { out_dir, bundle_id } => {
            let info = app.manifest_app_info();
            let (executable_path, reused) = package_or_reuse_macos_dev_bundle(
                out_dir,
                &app.manifest_dir,
                manifest,
                &info,
                shell,
                &shell_bin,
            )?;
            if reused {
                println!("[dev] reusing cached macOS `.app` bundle ({bundle_id})");
            } else {
                println!("[dev] packaged signed macOS `.app` bundle ({bundle_id}) for TCC/presence");
            }
            executable_path
        }
    };
    // Spawn `Contents/MacOS/<Executable>` directly so `ChildProcessGuard` kills the preview
    // cleanly on exit and terminal stdio stays attached while inheriting `.app` Info.plist +
    // entitlements.
    spawn_and_wait_shell(&launch_bin, &plan.args)
}

/// Runs `nativeview-tui-shell` for `nv dev` with clean TTY handoff:
/// - Interactive TTY: redirects daemon build/reload logs to `tui_log_path` via RAII guard while
///   the TUI child owns the foreground terminal, then restores console logging on exit.
/// - Non-TTY or `--headless`: renders one headless cell-grid snapshot to `tui_screenshot_path`
///   without entering raw TTY mode so `nv dev` / `nv dev wait` work cleanly in pipes/CI/agents.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_tui_dev_session_with_bin(
    shell_bin: &Path,
    dylib_path: &Path,
    ws_url: &str,
    tui_log_path: &Path,
    tui_screenshot_path: &Path,
    dev_log: &Arc<DevLogSink>,
    headless: bool,
) -> Result<TuiHandoffMode, String> {
    let handoff = plan_tui_handoff(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        headless,
    );
    match handoff.mode {
        TuiHandoffMode::InteractiveTty => {
            println!(
                "[dev] handing terminal to TUI host (daemon build/reload logs -> {})",
                tui_log_path.display()
            );
            let _log_guard = dev_log.redirect_to_file(tui_log_path)?;
            let args = tui_shell_args(dylib_path, Some(ws_url), None, None, None);
            let res = spawn_and_wait_shell(shell_bin, &args);
            drop(_log_guard);
            println!("[dev] TUI host exited (daemon logs: {})", tui_log_path.display());
            res.map(|()| TuiHandoffMode::InteractiveTty)
        }
        TuiHandoffMode::HeadlessSnapshot => {
            let args = tui_shell_args(
                dylib_path,
                None,
                Some(DEFAULT_TUI_HEADLESS_COLS),
                Some(DEFAULT_TUI_HEADLESS_ROWS),
                Some(tui_screenshot_path),
            );
            spawn_and_wait_shell(shell_bin, &args)?;
            dev_log.info(&format!(
                "[dev] rendered headless TUI snapshot -> {} ({DEFAULT_TUI_HEADLESS_COLS}x{DEFAULT_TUI_HEADLESS_ROWS}; non-TTY or --headless)",
                tui_screenshot_path.display()
            ));
            Ok(TuiHandoffMode::HeadlessSnapshot)
        }
    }
}

/// Ensures `nativeview-tui-shell` is built and runs it via [`run_tui_dev_session_with_bin`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_tui_dev_session(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    dylib_path: &Path,
    ws_url: &str,
    tui_log_path: &Path,
    tui_screenshot_path: &Path,
    dev_log: &Arc<DevLogSink>,
    headless: bool,
) -> Result<TuiHandoffMode, String> {
    let shell_bin =
        resolve_desktop_shell_binary(sdk_root, &app.target_directory, HostShell::Tui, &[])?;
    run_tui_dev_session_with_bin(
        &shell_bin,
        dylib_path,
        ws_url,
        tui_log_path,
        tui_screenshot_path,
        dev_log,
        headless,
    )
}

/// Coordinates startup and execution of the `nv dev` desktop or TUI preview shell alongside the
/// watch loop thread. Returns `Ok(true)` when a preview session ran to completion (caller should
/// shut down), or `Ok(false)` when TUI ran in headless snapshot mode (caller should run the watch
/// loop on the main thread).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_preview_or_tui_mode<FWatch>(
    shell: HostShell,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    dylib_path: &std::sync::Mutex<PathBuf>,
    ws_url: &str,
    tui_log_path: &Path,
    tui_screenshot_path: &Path,
    dev_log: &Arc<DevLogSink>,
    headless: bool,
    initial_ok: bool,
    ready_rx: &Receiver<()>,
    spawn_watch: FWatch,
) -> Result<bool, String>
where
    FWatch: FnOnce(),
{
    if shell == HostShell::Tui {
        let handoff = plan_tui_handoff(
            std::io::stdin().is_terminal(),
            std::io::stdout().is_terminal(),
            headless,
        );
        let shell_bin =
            resolve_desktop_shell_binary(sdk_root, &app.target_directory, HostShell::Tui, &[])?;
        if handoff.mode == TuiHandoffMode::HeadlessSnapshot {
            if initial_ok {
                let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Err(err) = run_tui_dev_session_with_bin(
                    &shell_bin,
                    &live_dylib,
                    ws_url,
                    tui_log_path,
                    tui_screenshot_path,
                    dev_log,
                    true,
                ) {
                    eprintln!("[dev] headless TUI snapshot failed: {err}");
                }
            }
            return Ok(false);
        }
        if initial_ok {
            let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
            println!(
                "[dev] handing terminal to TUI host (daemon build/reload logs -> {})",
                tui_log_path.display()
            );
            let _log_guard = dev_log.redirect_to_file(tui_log_path)?;
            spawn_watch();
            let args = tui_shell_args(&live_dylib, Some(ws_url), None, None, None);
            let res = spawn_and_wait_shell(&shell_bin, &args);
            drop(_log_guard);
            println!("[dev] TUI host exited (daemon logs: {})", tui_log_path.display());
            return res.map(|()| true);
        }
    }

    spawn_watch();
    if !initial_ok {
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            app.package_name,
            shell.as_str(),
        );
    }
    wait_for_skia_launch_ready(initial_ok, ready_rx).map_err(str::to_owned)?;
    let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if shell == HostShell::Tui {
        run_tui_dev_session(
            app,
            sdk_root,
            &live_dylib,
            ws_url,
            tui_log_path,
            tui_screenshot_path,
            dev_log,
            headless,
        )
        .map(|_| true)
    } else {
        run_desktop_shell_subprocess(shell, app, sdk_root, manifest, &live_dylib, ws_url)
            .map(|()| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_shell_args_handles_interactive_and_headless_screenshot_modes() {
        let dylib = Path::new("/tmp/libdemo.dylib");
        let interactive = tui_shell_args(dylib, Some("ws://127.0.0.1:8089"), None, None, None);
        assert_eq!(
            interactive,
            vec![
                OsString::from("--dylib"),
                OsString::from("/tmp/libdemo.dylib"),
                OsString::from("--ws"),
                OsString::from("ws://127.0.0.1:8089"),
            ]
        );

        // When `--screenshot` is set, `--ws` is omitted (tui-shell headless screenshot mode exits
        // after one frame) while `--width`, `--height`, and `--screenshot` are forwarded.
        let shot = tui_shell_args(
            dylib,
            Some("ws://127.0.0.1:8089"),
            Some(100),
            Some(30),
            Some(Path::new("/tmp/frame.txt")),
        );
        assert_eq!(
            shot,
            vec![
                OsString::from("--dylib"),
                OsString::from("/tmp/libdemo.dylib"),
                OsString::from("--width"),
                OsString::from("100"),
                OsString::from("--height"),
                OsString::from("30"),
                OsString::from("--screenshot"),
                OsString::from("/tmp/frame.txt"),
            ]
        );
    }

    #[test]
    fn plan_desktop_dev_launch_tui_stays_direct_and_omits_gui_manifest_flags() {
        let root = crate::cargo_env::find_workspace_root();
        let cam_dir = root.join("packages/modules/camera/example");
        let manifest = NvManifest::load_for_dir(&cam_dir).expect("camera manifest");
        assert!(manifest.requires_macos_app_bundle());
        let app = AppContext {
            package_name: "nativeview-example-camera-demo".into(),
            package_id: "cam".into(),
            package_version: "0.1.0".into(),
            lib_name: "nativeview_camera_demo".into(),
            manifest_path: cam_dir.join("Cargo.toml"),
            manifest_dir: cam_dir,
            workspace_root: root.clone(),
            target_directory: root.join("target"),
            has_lockfile: true,
            has_web_feature: true,
            host_modules: Vec::new(),
            path_deps: Vec::new(),
        };
        let dylib = root.join("target/debug/libdemo.dylib");
        let plan = plan_desktop_dev_launch(
            HostShell::Tui,
            &app,
            &manifest,
            &dylib,
            "ws://127.0.0.1:8089",
            true,
        );
        assert_eq!(plan.mode, SkiaLaunchMode::Direct);
        assert_eq!(
            plan.args,
            vec![
                OsString::from("--dylib"),
                dylib.as_os_str().to_os_string(),
                OsString::from("--ws"),
                OsString::from("ws://127.0.0.1:8089"),
            ]
        );
    }
}
