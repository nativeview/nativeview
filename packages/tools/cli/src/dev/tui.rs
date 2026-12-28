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
#[cfg(unix)]
use super::shutdown::SavedCookedStty;
use super::shutdown::{DevShutdownCoordinator, emit_tui_terminal_reset};
use super::skia::{
    resolve_desktop_shell_binary, run_desktop_shell_subprocess, spawn_and_wait_shell,
    spawn_and_wait_shell_with_shutdown, wait_for_skia_launch_ready,
};
use super::tty::{DevLogSink, TuiHandoffMode, plan_tui_handoff};

/// Shared paths, logging sink, WebSocket URL, and shutdown coordinator for a `nv dev` TUI session.
pub(crate) struct TuiSessionConfig<'a> {
    pub dylib_path: &'a Path,
    pub ws_url: &'a str,
    pub log_path: &'a Path,
    pub screenshot_path: &'a Path,
    pub dev_log: &'a Arc<DevLogSink>,
    pub shutdown: Option<&'a Arc<DevShutdownCoordinator>>,
}

/// Parameters coordinating `nv dev` desktop or TUI preview startup alongside the watch loop.
pub(crate) struct PreviewModeConfig<'a> {
    pub shell: HostShell,
    pub pre_resolved_tui_bin: Option<PathBuf>,
    pub tui_handoff: TuiHandoffMode,
    pub app: &'a AppContext,
    pub sdk_root: &'a NvSdkRoot,
    pub manifest: &'a NvManifest,
    pub dylib_path: &'a std::sync::Mutex<PathBuf>,
    pub ws_url: &'a str,
    pub tui_log_path: &'a Path,
    pub tui_screenshot_path: &'a Path,
    pub dev_log: &'a Arc<DevLogSink>,
    pub initial_ok: bool,
    pub ready_rx: &'a Receiver<()>,
    pub trigger_tx: &'a Sender<WatchTrigger>,
    pub shutdown: &'a Arc<DevShutdownCoordinator>,
}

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
/// 1. Captures and registers an immutable cooked `stty -g` snapshot (Unix, without enabling cbreak).
/// 2. Redirects daemon build/reload logs to `cfg.log_path` via an RAII token guard.
/// 3. Optionally starts the background watch thread (`before_spawn`) once log redirection is active.
/// 4. Spawns & waits for `shell_bin` registered with `cfg.shutdown` (restoring cooked mode and
///    emitting terminal reset escapes if the child exits abnormally).
/// 5. Sends `WatchTrigger::Shutdown` and joins `watch_handle` BEFORE dropping `_log_guard` (even
///    on early error or panic unwind).
pub(crate) fn run_tui_interactive_with_bin<FBefore>(
    shell_bin: &Path,
    cfg: &TuiSessionConfig<'_>,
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
    if cfg.shutdown.is_some_and(|c| c.is_shutdown_requested()) {
        if let Some(tx) = trigger_tx_opt {
            stop_and_join_watch_thread(tx, handle_slot);
        }
        return Ok(());
    }
    #[cfg(unix)]
    let saved_stty = match cfg.shutdown {
        Some(coord) => coord.capture_and_register_cooked_stty(),
        None => SavedCookedStty::capture_cooked(),
    };
    // Declare `_log_guard` before `watch_guard` so reverse drop order always stops & joins the
    // watch thread while file log redirection is still active, even on `?` error or panic unwind.
    let _log_guard = match cfg.dev_log.redirect_to_file(cfg.log_path) {
        Ok(guard) => guard,
        Err(err) => {
            if let Some(tx) = trigger_tx_opt {
                stop_and_join_watch_thread(tx, handle_slot);
            }
            return Err(err);
        }
    };
    println!(
        "[dev] handing terminal to TUI host (daemon build/reload logs -> {})",
        cfg.log_path.display()
    );
    let watch_guard = WatchStopGuard {
        trigger_tx: trigger_tx_opt,
        handle_slot,
    };
    before_spawn(watch_guard.handle_slot);
    let args = tui_shell_args(cfg.dylib_path, Some(cfg.ws_url), None, None, None);
    let res = spawn_and_wait_shell_with_shutdown(shell_bin, &args, cfg.shutdown, true);
    if res.is_err() {
        #[cfg(unix)]
        saved_stty.restore_cooked();
        emit_tui_terminal_reset();
    }
    drop(watch_guard);
    drop(_log_guard);
    println!(
        "[dev] TUI host exited (daemon logs: {})",
        cfg.log_path.display()
    );
    res
}

/// Runs `nativeview-tui-shell` for `nv dev` with clean TTY handoff (used by `[t]` shortcut and
/// tests; accepts an explicit `handoff` mode so tests can exercise both modes without a live PTY).
pub(crate) fn run_tui_dev_session_with_mode(
    shell_bin: &Path,
    cfg: &TuiSessionConfig<'_>,
    handoff: TuiHandoffMode,
) -> Result<TuiHandoffMode, String> {
    match handoff {
        TuiHandoffMode::InteractiveTty => {
            run_tui_interactive_with_bin(shell_bin, cfg, None, |_| {})?;
            Ok(TuiHandoffMode::InteractiveTty)
        }
        TuiHandoffMode::HeadlessSnapshot => {
            render_headless_tui_snapshot(
                shell_bin,
                cfg.dylib_path,
                cfg.screenshot_path,
                cfg.dev_log,
            )?;
            Ok(TuiHandoffMode::HeadlessSnapshot)
        }
    }
}

/// Ensures `nativeview-tui-shell` is built and runs it via [`run_tui_dev_session_with_mode`].
pub(crate) fn run_tui_dev_session(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    cfg: &TuiSessionConfig<'_>,
    headless: bool,
) -> Result<TuiHandoffMode, String> {
    let shell_bin =
        resolve_desktop_shell_binary(sdk_root, &app.target_directory, HostShell::Tui, &[])?;
    let handoff = plan_tui_handoff(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        headless,
    );
    run_tui_dev_session_with_mode(&shell_bin, cfg, handoff)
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
pub(crate) fn run_preview_or_tui_mode<FWatch>(
    cfg: PreviewModeConfig<'_>,
    spawn_watch: FWatch,
) -> Result<bool, String>
where
    FWatch: FnOnce() -> Option<JoinHandle<()>>,
{
    let mut watch_handle: Option<JoinHandle<()>> = None;

    if cfg.shell == HostShell::Tui {
        if cfg.tui_handoff == TuiHandoffMode::HeadlessSnapshot {
            // Initial and subsequent snapshots are rendered inside `build_once` so both initial
            // success and post-failure rebuilds always refresh `tui-screenshot.txt`.
            return Ok(false);
        }
        let shell_bin = match cfg.pre_resolved_tui_bin {
            Some(bin) => bin,
            None => resolve_desktop_shell_binary(
                cfg.sdk_root,
                &cfg.app.target_directory,
                HostShell::Tui,
                &[],
            )?,
        };
        if cfg.initial_ok {
            let live_dylib = cfg
                .dylib_path
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let session = TuiSessionConfig {
                dylib_path: &live_dylib,
                ws_url: cfg.ws_url,
                log_path: cfg.tui_log_path,
                screenshot_path: cfg.tui_screenshot_path,
                dev_log: cfg.dev_log,
                shutdown: Some(cfg.shutdown),
            };
            return run_tui_interactive_with_bin(
                &shell_bin,
                &session,
                Some((cfg.trigger_tx, &mut watch_handle)),
                |slot| {
                    *slot = spawn_watch();
                },
            )
            .map(|()| true);
        }
        watch_handle = spawn_watch();
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            cfg.app.package_name,
            cfg.shell.as_str(),
        );
        if let Err(err) = wait_for_skia_launch_ready(cfg.initial_ok, cfg.ready_rx) {
            stop_and_join_watch_thread(cfg.trigger_tx, &mut watch_handle);
            return if cfg.shutdown.is_shutdown_requested() {
                Ok(true)
            } else {
                Err(err.to_owned())
            };
        }
        let live_dylib = cfg
            .dylib_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let session = TuiSessionConfig {
            dylib_path: &live_dylib,
            ws_url: cfg.ws_url,
            log_path: cfg.tui_log_path,
            screenshot_path: cfg.tui_screenshot_path,
            dev_log: cfg.dev_log,
            shutdown: Some(cfg.shutdown),
        };
        return run_tui_interactive_with_bin(
            &shell_bin,
            &session,
            Some((cfg.trigger_tx, &mut watch_handle)),
            |_| {},
        )
        .map(|()| true);
    }

    watch_handle = spawn_watch();
    if !cfg.initial_ok {
        eprintln!(
            "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `{}` preview...",
            cfg.app.package_name,
            cfg.shell.as_str(),
        );
    }
    if let Err(err) = wait_for_skia_launch_ready(cfg.initial_ok, cfg.ready_rx) {
        stop_and_join_watch_thread(cfg.trigger_tx, &mut watch_handle);
        return if cfg.shutdown.is_shutdown_requested() {
            Ok(true)
        } else {
            Err(err.to_owned())
        };
    }
    let live_dylib = cfg
        .dylib_path
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let res = run_desktop_shell_subprocess(
        cfg.shell,
        cfg.app,
        cfg.sdk_root,
        cfg.manifest,
        &live_dylib,
        cfg.ws_url,
        Some(cfg.shutdown),
    );
    stop_and_join_watch_thread(cfg.trigger_tx, &mut watch_handle);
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
