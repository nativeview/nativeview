//! Terminal UI host (`nativeview-tui-shell`) launch planning, TTY handoff, log redirection,
//! and headless cell-grid snapshot orchestration for `nv dev`.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use nativeview_cli::manifest::NvManifest;

use crate::build::host_cache::HostShell;
use crate::cargo_env::{AppContext, NvSdkRoot};

use super::control::WatchTrigger;
use super::skia::{
    resolve_desktop_shell_binary, run_desktop_shell_subprocess, spawn_and_wait_shell,
    spawn_and_wait_shell_with_shutdown, wait_for_skia_launch_ready,
};
use super::shutdown::{emit_tui_terminal_reset, DevShutdownCoordinator};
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

/// Signals and joins a background watch thread cleanly (used before dropping `_log_guard` so
/// background build/watch output never races with console restoration).
pub(crate) fn stop_and_join_watch_thread(
    trigger_tx: &Sender<WatchTrigger>,
    watch_handle: &mut Option<JoinHandle<()>>,
) {
    if let Some(handle) = watch_handle.take() {
        let _ = trigger_tx.send(WatchTrigger::Shutdown);
        let _ = handle.join();
    }
}

struct WatchStopGuard<'a> {
    trigger_tx: Option<&'a Sender<WatchTrigger>>,
    handle_slot: &'a mut Option<JoinHandle<()>>,
}

impl Drop for WatchStopGuard<'_> {
    fn drop(&mut self) {
        if let Some(tx) = self.trigger_tx {
            stop_and_join_watch_thread(tx, self.handle_slot);
        }
    }
}

/// Runs the single interactive TTY handoff flow:
/// 1. Redirects daemon build/reload logs to `tui_log_path` via an RAII token guard.
/// 2. Optionally starts the background watch thread (`before_spawn`) once log redirection is active.
/// 3. Spawns & waits for `shell_bin` registered with `shutdown` (emitting terminal reset escapes
///    if the child exits abnormally).
/// 4. Sends `WatchTrigger::Shutdown` and joins `watch_handle` BEFORE dropping `_log_guard` (even
///    on early error or panic unwind).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_tui_interactive_with_bin<FBefore>(
    shell_bin: &Path,
    dylib_path: &Path,
    ws_url: &str,
    tui_log_path: &Path,
    dev_log: &Arc<DevLogSink>,
    handoff: TuiHandoffMode,
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
    watch_stop: Option<(&Sender<WatchTrigger>, &mut Option<JoinHandle<()>>)>,
    before_spawn: FBefore,
) -> Result<(), String>
where
    FBefore: FnOnce(&mut Option<JoinHandle<()>>),
{
    let mut local_handle: Option<JoinHandle<()>> = None;
    let (trigger_tx_opt, handle_slot) = match watch_stop {
        Some((tx, slot)) => (Some(tx), slot),
        None => (None, &mut local_handle),
    };
    if shutdown.is_some_and(|c| c.is_shutdown_requested()) {
        if let Some(tx) = trigger_tx_opt {
            stop_and_join_watch_thread(tx, handle_slot);
        }
        return Ok(());
    }
    println!(
        "[dev] handing terminal to TUI host (daemon build/reload logs -> {})",
        tui_log_path.display()
    );
    // Declare `_log_guard` before `watch_guard` so reverse drop order always stops & joins the
    // watch thread while file log redirection is still active, even on `?` error or panic unwind.
    let _log_guard = match handoff
        .redirects_dev_logs()
        .then(|| dev_log.redirect_to_file(tui_log_path))
        .transpose()
    {
        Ok(guard) => guard,
        Err(err) => {
            if let Some(tx) = trigger_tx_opt {
                stop_and_join_watch_thread(tx, handle_slot);
            }
            return Err(err);
        }
    };
    let watch_guard = WatchStopGuard {
        trigger_tx: trigger_tx_opt,
        handle_slot,
    };
    before_spawn(watch_guard.handle_slot);
    let args = tui_shell_args(dylib_path, Some(ws_url), None, None, None);
    let res = spawn_and_wait_shell_with_shutdown(shell_bin, &args, shutdown, true);
    if res.is_err() {
        emit_tui_terminal_reset();
    }
    drop(watch_guard);
    drop(_log_guard);
    println!("[dev] TUI host exited (daemon logs: {})", tui_log_path.display());
    res
}

/// Runs `nativeview-tui-shell` for `nv dev` with clean TTY handoff (used by `[t]` shortcut and
/// tests; accepts an explicit `handoff` mode so tests can exercise both modes without a live PTY).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_tui_dev_session_with_mode(
    shell_bin: &Path,
    dylib_path: &Path,
    ws_url: &str,
    tui_log_path: &Path,
    tui_screenshot_path: &Path,
    dev_log: &Arc<DevLogSink>,
    handoff: TuiHandoffMode,
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
) -> Result<TuiHandoffMode, String> {
    match handoff {
        TuiHandoffMode::InteractiveTty => {
            run_tui_interactive_with_bin(
                shell_bin,
                dylib_path,
                ws_url,
                tui_log_path,
                dev_log,
                handoff,
                shutdown,
                None,
                |_| {},
            )?;
            Ok(TuiHandoffMode::InteractiveTty)
        }
        TuiHandoffMode::HeadlessSnapshot => {
            render_headless_tui_snapshot(shell_bin, dylib_path, tui_screenshot_path, dev_log)?;
            Ok(TuiHandoffMode::HeadlessSnapshot)
        }
    }
}

/// Ensures `nativeview-tui-shell` is built and runs it via [`run_tui_dev_session_with_mode`].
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
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
) -> Result<TuiHandoffMode, String> {
    let shell_bin =
        resolve_desktop_shell_binary(sdk_root, &app.target_directory, HostShell::Tui, &[])?;
    let handoff = plan_tui_handoff(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        headless,
    );
    run_tui_dev_session_with_mode(
        &shell_bin,
        dylib_path,
        ws_url,
        tui_log_path,
        tui_screenshot_path,
        dev_log,
        handoff,
        shutdown,
    )
}

/// Thread-safe callback refreshing a headless TUI cell-grid snapshot after each build.
pub(crate) type HeadlessTuiSnapshotHook = Arc<dyn Fn(&Path) + Send + Sync>;

/// Pre-resolved TUI dev session state prepared once at `nv dev` startup.
pub(crate) struct PreparedTuiRuntime {
    pub handoff: TuiHandoffMode,
    pub shell_bin: Option<PathBuf>,
    pub headless_snapshot: Option<HeadlessTuiSnapshotHook>,
}

/// Resolves TUI handoff mode, pre-builds/resolves `nativeview-tui-shell` once (avoiding duplicate
/// builds after initial failure), and prepares the headless snapshot refresh hook invoked on every
/// successful build/rebuild.
pub(crate) fn prepare_tui_dev_runtime(
    desktop_shell: Option<HostShell>,
    sdk_root: Option<&NvSdkRoot>,
    target_directory: &Path,
    tui_screenshot_path: &Path,
    dev_log: &Arc<DevLogSink>,
    headless: bool,
) -> Result<PreparedTuiRuntime, String> {
    let handoff = plan_tui_handoff(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        headless,
    );
    if desktop_shell != Some(HostShell::Tui) {
        return Ok(PreparedTuiRuntime {
            handoff,
            shell_bin: None,
            headless_snapshot: None,
        });
    }
    let sdk = sdk_root.ok_or_else(|| {
        "TUI preview requires an NV SDK root (run `nv sdk install` or set NV_SDK_ROOT)".to_owned()
    })?;
    let shell_bin = resolve_desktop_shell_binary(sdk, target_directory, HostShell::Tui, &[])?;
    let headless_snapshot = (handoff == TuiHandoffMode::HeadlessSnapshot).then(|| {
        let bin = shell_bin.clone();
        let shot_path = tui_screenshot_path.to_path_buf();
        let log = Arc::clone(dev_log);
        Arc::new(move |built_dylib: &Path| {
            if let Err(err) = render_headless_tui_snapshot(&bin, built_dylib, &shot_path, &log) {
                log.error(&format!("[dev] headless TUI snapshot failed: {err}"));
            }
        }) as HeadlessTuiSnapshotHook
    });
    Ok(PreparedTuiRuntime {
        handoff,
        shell_bin: Some(shell_bin),
        headless_snapshot,
    })
}

/// Coordinates startup and execution of the `nv dev` desktop or TUI preview shell alongside the
/// watch loop thread. Returns `Ok(true)` when a preview session ran to completion (caller should
/// shut down), or `Ok(false)` when TUI runs in headless snapshot mode (caller should run the watch
/// loop on the main thread, refreshing `tui-screenshot.txt` on every successful rebuild).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_preview_or_tui_mode<FWatch>(
    shell: HostShell,
    pre_resolved_tui_bin: Option<PathBuf>,
    tui_handoff: TuiHandoffMode,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    dylib_path: &std::sync::Mutex<PathBuf>,
    ws_url: &str,
    tui_log_path: &Path,
    dev_log: &Arc<DevLogSink>,
    initial_ok: bool,
    ready_rx: &Receiver<()>,
    trigger_tx: &Sender<WatchTrigger>,
    shutdown: &Arc<DevShutdownCoordinator>,
    spawn_watch: FWatch,
) -> Result<bool, String>
where
    FWatch: FnOnce() -> Option<JoinHandle<()>>,
{
    let mut watch_handle: Option<JoinHandle<()>> = None;

    if shell == HostShell::Tui {
        if tui_handoff == TuiHandoffMode::HeadlessSnapshot {
            // Initial and subsequent snapshots are rendered inside `build_once` so both initial
            // success and post-failure rebuilds always refresh `tui-screenshot.txt`.
            return Ok(false);
        }
        let shell_bin = match pre_resolved_tui_bin {
            Some(bin) => bin,
            None => resolve_desktop_shell_binary(
                sdk_root,
                &app.target_directory,
                HostShell::Tui,
                &[],
            )?,
        };
        if initial_ok {
            let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
            return run_tui_interactive_with_bin(
                &shell_bin,
                &live_dylib,
                ws_url,
                tui_log_path,
                dev_log,
                tui_handoff,
                Some(shutdown),
                Some((trigger_tx, &mut watch_handle)),
                |slot| {
                    *slot = spawn_watch();
                },
            )
            .map(|()| true);
        }
        watch_handle = spawn_watch();
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            app.package_name,
            shell.as_str(),
        );
        if let Err(err) = wait_for_skia_launch_ready(initial_ok, ready_rx) {
            stop_and_join_watch_thread(trigger_tx, &mut watch_handle);
            return if shutdown.is_shutdown_requested() {
                Ok(true)
            } else {
                Err(err.to_owned())
            };
        }
        let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
        return run_tui_interactive_with_bin(
            &shell_bin,
            &live_dylib,
            ws_url,
            tui_log_path,
            dev_log,
            tui_handoff,
            Some(shutdown),
            Some((trigger_tx, &mut watch_handle)),
            |_| {},
        )
        .map(|()| true);
    }

    watch_handle = spawn_watch();
    if !initial_ok {
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            app.package_name,
            shell.as_str(),
        );
    }
    if let Err(err) = wait_for_skia_launch_ready(initial_ok, ready_rx) {
        stop_and_join_watch_thread(trigger_tx, &mut watch_handle);
        return if shutdown.is_shutdown_requested() {
            Ok(true)
        } else {
            Err(err.to_owned())
        };
    }
    let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let res = run_desktop_shell_subprocess(
        shell,
        app,
        sdk_root,
        manifest,
        &live_dylib,
        ws_url,
        Some(shutdown),
    );
    stop_and_join_watch_thread(trigger_tx, &mut watch_handle);
    res.map(|()| true)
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
