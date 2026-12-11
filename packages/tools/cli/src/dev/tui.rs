//! Terminal UI host (`nativeview-tui-shell`) launch planning, TTY handoff, log redirection,
//! and headless cell-grid snapshot orchestration for `nv dev`.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::Receiver;
use nativeview_cli::manifest::NvManifest;

use crate::build::host_cache::HostShell;
use crate::cargo_env::{AppContext, NvSdkRoot};

use super::skia::{
    resolve_desktop_shell_binary, run_desktop_shell_subprocess, spawn_and_wait_shell,
    wait_for_skia_launch_ready,
};
use super::tty::{plan_tui_handoff, DevLogSink, TuiHandoffMode};

pub(crate) const DEFAULT_TUI_HEADLESS_COLS: u16 = 80;
pub(crate) const DEFAULT_TUI_HEADLESS_ROWS: u16 = 24;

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

/// Renders one headless TUI cell-grid snapshot to `tui_screenshot_path` using `shell_bin`.
pub(crate) fn render_headless_tui_snapshot(
    shell_bin: &Path,
    dylib_path: &Path,
    tui_screenshot_path: &Path,
    dev_log: &DevLogSink,
) -> Result<(), String> {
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
    Ok(())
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
    match handoff {
        TuiHandoffMode::InteractiveTty => {
            println!(
                "[dev] handing terminal to TUI host (daemon build/reload logs -> {})",
                tui_log_path.display()
            );
            let _log_guard = handoff
                .redirects_dev_logs()
                .then(|| dev_log.redirect_to_file(tui_log_path))
                .transpose()?;
            let args = tui_shell_args(dylib_path, Some(ws_url), None, None, None);
            let res = spawn_and_wait_shell(shell_bin, &args);
            drop(_log_guard);
            println!("[dev] TUI host exited (daemon logs: {})", tui_log_path.display());
            res.map(|()| TuiHandoffMode::InteractiveTty)
        }
        TuiHandoffMode::HeadlessSnapshot => {
            render_headless_tui_snapshot(shell_bin, dylib_path, tui_screenshot_path, dev_log)?;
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
        if handoff == TuiHandoffMode::HeadlessSnapshot {
            if initial_ok {
                let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Err(err) = render_headless_tui_snapshot(
                    &shell_bin,
                    &live_dylib,
                    tui_screenshot_path,
                    dev_log,
                ) {
                    dev_log.error(&format!("[dev] headless TUI snapshot failed: {err}"));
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
            let _log_guard = handoff
                .redirects_dev_logs()
                .then(|| dev_log.redirect_to_file(tui_log_path))
                .transpose()?;
            spawn_watch();
            let args = tui_shell_args(&live_dylib, Some(ws_url), None, None, None);
            let res = spawn_and_wait_shell(&shell_bin, &args);
            drop(_log_guard);
            println!("[dev] TUI host exited (daemon logs: {})", tui_log_path.display());
            return res.map(|()| true);
        }
        spawn_watch();
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            app.package_name,
            shell.as_str(),
        );
        wait_for_skia_launch_ready(initial_ok, ready_rx).map_err(str::to_owned)?;
        let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
        return run_tui_dev_session_with_bin(
            &shell_bin,
            &live_dylib,
            ws_url,
            tui_log_path,
            tui_screenshot_path,
            dev_log,
            headless,
        )
        .map(|_| true);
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
    run_desktop_shell_subprocess(shell, app, sdk_root, manifest, &live_dylib, ws_url).map(|()| true)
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
}
