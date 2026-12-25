//! Zero-dependency Expo-style interactive terminal shortcuts for `nv dev` (`[c]` Companion,
//! `[p]` iPhone, `[i]` iOS Simulator, `[a]` Android, `[d]` Desktop, `[s]` Skia desktop, `[t]` TUI,
//! `[w]` Web, `[r]` rebuild, `[q]` quit), TTY handoff policy, and token-stacked log redirection
//! when a TUI child owns the foreground terminal.

use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Read, Write as _};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;

use super::companion::launch_companion_for_session;
use super::control::WatchTrigger;
use super::launch::{launch_target_for_session, DevLaunchContext, DevLaunchTarget};
#[cfg(unix)]
use super::shutdown::SavedCookedStty;
use super::shutdown::{emit_tui_terminal_reset, DevShutdownCoordinator};

/// Terminal handoff mode chosen when launching `nativeview-tui-shell` from `nv dev`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TuiHandoffMode {
    /// Foreground TTY ownership: redirect daemon build/reload logs to a file and attach
    /// `nativeview-tui-shell` directly to the terminal.
    InteractiveTty,
    /// Non-TTY or `--headless`: do not take over raw stdin or alt-screen; render a headless text
    /// cell-grid snapshot (`--screenshot`) and keep console logs + the `nv dev` daemon running.
    HeadlessSnapshot,
}

#[cfg(test)]
impl TuiHandoffMode {
    /// Returns `true` when daemon stdout/stderr logs must be redirected to a file while the TUI
    /// child owns the foreground terminal.
    pub(crate) const fn redirects_dev_logs(self) -> bool {
        matches!(self, Self::InteractiveTty)
    }
}

/// Computes the deterministic TTY handoff mode for `nv dev -t tui`.
pub(crate) const fn plan_tui_handoff(
    stdin_is_tty: bool,
    stdout_is_tty: bool,
    headless: bool,
) -> TuiHandoffMode {
    if stdin_is_tty && stdout_is_tty && !headless {
        TuiHandoffMode::InteractiveTty
    } else {
        TuiHandoffMode::HeadlessSnapshot
    }
}

struct DevLogFileEntry {
    token: u64,
    #[cfg(test)]
    path: PathBuf,
    file: File,
}

struct DevLogState {
    next_token: u64,
    redirects: Vec<DevLogFileEntry>,
}

/// Thread-safe log sink shared by `nv dev`'s watch loop, Cargo diagnostics pump, pairing server,
/// WS hub, and rebuild closures so output routes cleanly to a log file while a TUI child owns the
/// terminal.
pub(crate) struct DevLogSink {
    state: Mutex<DevLogState>,
}

impl DevLogSink {
    pub(crate) fn console() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(DevLogState {
                next_token: 1,
                redirects: Vec::new(),
            }),
        })
    }

    /// Redirects all subsequent daemon info/error lines to `path` until the returned RAII guard is
    /// dropped. Overlapping guards are tracked by monotonic token so dropping an earlier guard
    /// never prematurely resets logging back to `Console` while another guard is active.
    pub(crate) fn redirect_to_file(
        self: &Arc<Self>,
        path: &Path,
    ) -> Result<TuiLogRedirectGuard, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| {
                format!("failed to create TUI log dir '{}': {e}", parent.display())
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("failed to open TUI dev log '{}': {e}", path.display()))?;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let token = state.next_token;
        state.next_token = state.next_token.wrapping_add(1);
        state.redirects.push(DevLogFileEntry {
            token,
            #[cfg(test)]
            path: path.to_path_buf(),
            file,
        });
        Ok(TuiLogRedirectGuard {
            sink: Arc::clone(self),
            token,
        })
    }

    fn release_redirect(&self, token: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.redirects.retain(|entry| entry.token != token);
    }

    #[cfg(test)]
    pub(crate) fn is_redirected(&self) -> bool {
        !self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .redirects
            .is_empty()
    }

    #[cfg(test)]
    pub(crate) fn active_log_path(&self) -> Option<PathBuf> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .redirects
            .last()
            .map(|entry| entry.path.clone())
    }

    pub(crate) fn info(&self, line: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.redirects.last_mut() {
            None => println!("{line}"),
            Some(entry) => {
                let _ = writeln!(entry.file, "{line}");
                let _ = entry.file.flush();
            }
        }
    }

    pub(crate) fn error(&self, line: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.redirects.last_mut() {
            None => eprintln!("{line}"),
            Some(entry) => {
                let _ = writeln!(entry.file, "[stderr] {line}");
                let _ = entry.file.flush();
            }
        }
    }

    /// Returns a [`crate::cargo_env::LogLineSink`] forwarding subprocess stdout/stderr lines
    /// through this [`DevLogSink`].
    pub(crate) fn line_sink(self: &Arc<Self>) -> crate::cargo_env::LogLineSink {
        let sink = Arc::clone(self);
        Arc::new(move |is_stderr: bool, line: &str| {
            if is_stderr {
                sink.error(line);
            } else {
                sink.info(line);
            }
        })
    }

    /// Returns a thread-safe error-line callback backed by this [`DevLogSink`].
    pub(crate) fn error_sink(self: &Arc<Self>) -> Arc<dyn Fn(&str) + Send + Sync> {
        let sink = Arc::clone(self);
        Arc::new(move |line: &str| sink.error(line))
    }
}

/// RAII guard restoring [`DevLogSink`] back to its prior target (or stdout/stderr when the last
/// active redirect ends) when the TUI child exits.
pub(crate) struct TuiLogRedirectGuard {
    sink: Arc<DevLogSink>,
    token: u64,
}

impl Drop for TuiLogRedirectGuard {
    fn drop(&mut self) {
        self.sink.release_redirect(self.token);
    }
}

/// Action mapped from a single interactive keypress in `nv dev`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevShortcut {
    LaunchCompanion,
    Launch(DevLaunchTarget),
    ForceRebuild,
    Quit,
    Help,
}

/// Maps a raw stdin byte to an Expo-style `nv dev` shortcut (if any).
pub(crate) fn parse_dev_shortcut(byte: u8) -> Option<DevShortcut> {
    match byte {
        b'c' | b'C' => Some(DevShortcut::LaunchCompanion),
        b'p' | b'P' => Some(DevShortcut::Launch(DevLaunchTarget::Ios)),
        b'i' | b'I' => Some(DevShortcut::Launch(DevLaunchTarget::IosSim)),
        b'a' | b'A' => Some(DevShortcut::Launch(DevLaunchTarget::Android)),
        b'd' | b'D' => Some(DevShortcut::Launch(DevLaunchTarget::Desktop)),
        b's' | b'S' => Some(DevShortcut::Launch(DevLaunchTarget::Skia)),
        b't' | b'T' => Some(DevShortcut::Launch(DevLaunchTarget::Tui)),
        b'w' | b'W' => Some(DevShortcut::Launch(DevLaunchTarget::Web)),
        b'r' | b'R' => Some(DevShortcut::ForceRebuild),
        b'q' | b'Q' | 0x03 | 0x04 => Some(DevShortcut::Quit),
        b'?' | b'h' | b'H' => Some(DevShortcut::Help),
        _ => None,
    }
}

/// Returns the single-line interactive shortcut legend displayed in TTY sessions.
pub(crate) fn format_shortcut_legend(has_web: bool) -> String {
    if has_web {
        "Shortcuts: [c] Companion  [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [t] TUI  [w] open Web  [r] rebuild  [q] quit"
            .to_owned()
    } else {
        "Shortcuts: [c] Companion  [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [t] TUI  [r] rebuild  [q] quit"
            .to_owned()
    }
}

/// Panic-safe RAII guard resetting an interactive shortcut `busy` flag back to `false` on drop
/// (covering normal exit, panics, and `std::thread::Builder::spawn` failures).
pub(crate) struct BusyResetGuard {
    busy: Arc<AtomicBool>,
}

impl BusyResetGuard {
    pub(crate) fn new(busy: Arc<AtomicBool>) -> Self {
        Self { busy }
    }
}

impl Drop for BusyResetGuard {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::SeqCst);
    }
}

/// Panic-safe RAII guard suspending `nv dev` cbreak shortcuts while a `[t]` TUI child owns the
/// foreground terminal. Restores the original cooked `stty` before launch, emits terminal reset
/// escapes + cooked restore on abnormal exit or panic unwind, re-applies cbreak mode unless
/// shutdown is in progress, and clears `busy` + active TUI state.
pub(crate) struct TuiShortcutSuspendGuard {
    busy: Arc<AtomicBool>,
    shutdown: Arc<DevShutdownCoordinator>,
    exited_cleanly: bool,
    #[cfg(unix)]
    stty: SavedCookedStty,
}

impl TuiShortcutSuspendGuard {
    pub(crate) fn enter(
        busy: Arc<AtomicBool>,
        shutdown: Arc<DevShutdownCoordinator>,
        #[cfg(unix)] stty: SavedCookedStty,
    ) -> Self {
        shutdown.set_tui_shortcut_active(true);
        #[cfg(unix)]
        stty.restore_cooked();
        Self {
            busy,
            shutdown,
            exited_cleanly: false,
            #[cfg(unix)]
            stty,
        }
    }

    pub(crate) fn mark_clean_exit(&mut self) {
        self.exited_cleanly = true;
    }
}

impl Drop for TuiShortcutSuspendGuard {
    fn drop(&mut self) {
        if !self.exited_cleanly {
            #[cfg(unix)]
            self.stty.restore_cooked();
            emit_tui_terminal_reset();
        }
        if self.shutdown.is_shutdown_requested() {
            #[cfg(unix)]
            self.stty.restore_cooked();
        } else {
            #[cfg(unix)]
            self.stty.apply_cbreak();
        }
        self.busy.store(false, Ordering::SeqCst);
        self.shutdown.set_tui_shortcut_active(false);
    }
}

/// Guard returned by [`spawn_tty_shortcuts`]; waits for any active `[t]` TUI child teardown and
/// restores cooked terminal mode when dropped.
pub(crate) struct TtyShortcutHandle {
    shutdown: Arc<DevShutdownCoordinator>,
    #[cfg(unix)]
    saved_stty: Option<SavedCookedStty>,
}

impl Drop for TtyShortcutHandle {
    fn drop(&mut self) {
        self.shutdown.wait_for_tui_shortcut_exit();
        #[cfg(unix)]
        if let Some(ref stty) = self.saved_stty {
            stty.restore_cooked();
        }
    }
}

/// Spawns the interactive TTY shortcut reader if stdin is a terminal; no-op in non-TTY environments.
pub(crate) fn spawn_tty_shortcuts(
    ctx: DevLaunchContext,
    trigger_tx: Sender<WatchTrigger>,
    shutdown: Arc<DevShutdownCoordinator>,
) -> TtyShortcutHandle {
    if !std::io::stdin().is_terminal() {
        return TtyShortcutHandle {
            shutdown,
            #[cfg(unix)]
            saved_stty: None,
        };
    }

    let legend = format_shortcut_legend(ctx.web_url.is_some());
    println!("{legend}");

    #[cfg(unix)]
    let saved_stty = {
        let stty = SavedCookedStty::capture_and_enable_cbreak();
        shutdown.register_saved_stty(stty.clone());
        stty
    };
    #[cfg(unix)]
    let reader_stty = saved_stty.clone();
    let reader_shutdown = Arc::clone(&shutdown);
    let busy = Arc::new(AtomicBool::new(false));
    let _ = std::thread::Builder::new()
        .name("nv-dev-tty-shortcuts".to_owned())
        .spawn(move || {
            let mut buf = [0u8; 1];
            loop {
                if reader_shutdown.is_shutdown_requested() {
                    break;
                }
                let read_res = {
                    let mut stdin = std::io::stdin().lock();
                    stdin.read(&mut buf)
                };
                match read_res {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let Some(action) = parse_dev_shortcut(buf[0]) else {
                            continue;
                        };
                        match action {
                            DevShortcut::Help => {
                                println!("{}", format_shortcut_legend(ctx.web_url.is_some()));
                            }
                            DevShortcut::LaunchCompanion => {
                                if busy
                                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_err()
                                {
                                    println!(
                                        "[dev] another launch is already in progress; wait for it to finish..."
                                    );
                                    continue;
                                }
                                let ctx_c = ctx.clone();
                                let busy_guard = BusyResetGuard::new(Arc::clone(&busy));
                                println!("==> [c] Launching Native View Companion Shell...");
                                if let Err(err) = std::thread::Builder::new()
                                    .name("nv-dev-companion-launch".to_owned())
                                    .spawn(move || {
                                        let _busy_guard = busy_guard;
                                        match launch_companion_for_session(&ctx_c) {
                                            Ok(target) => {
                                                println!(
                                                    "==> [c] Opened {} with live nv://pair URI.",
                                                    target.label()
                                                );
                                            }
                                            Err(err) => {
                                                eprintln!(
                                                    "[dev] failed to launch Companion Shell: {err}"
                                                );
                                            }
                                        }
                                    })
                                {
                                    eprintln!(
                                        "[dev] failed to spawn Companion launch thread: {err}"
                                    );
                                }
                            }
                            DevShortcut::ForceRebuild => {
                                println!("==> [r] Triggering rebuild...");
                                let _ = trigger_tx.send(WatchTrigger::ForceRebuild { why: "manual rebuild shortcut".to_owned() });
                            }
                            DevShortcut::Quit => {
                                println!("==> [q] Stopping `nv dev`...");
                                #[cfg(unix)]
                                reader_stty.restore_cooked();
                                let _ = trigger_tx.send(WatchTrigger::Shutdown);
                                break;
                            }
                            DevShortcut::Launch(DevLaunchTarget::Tui) => {
                                if busy
                                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_err()
                                {
                                    println!(
                                        "[dev] another launch is already in progress; wait for it to finish..."
                                    );
                                    continue;
                                }
                                let mut suspend_guard = TuiShortcutSuspendGuard::enter(
                                    Arc::clone(&busy),
                                    Arc::clone(&reader_shutdown),
                                    #[cfg(unix)]
                                    reader_stty.clone(),
                                );
                                match launch_target_for_session(DevLaunchTarget::Tui, &ctx) {
                                    Ok(()) => suspend_guard.mark_clean_exit(),
                                    Err(err) => {
                                        eprintln!("[dev] failed to launch Terminal (tui): {err}");
                                    }
                                }
                                drop(suspend_guard);
                                if reader_shutdown.is_shutdown_requested() {
                                    break;
                                }
                                println!("{}", format_shortcut_legend(ctx.web_url.is_some()));
                            }
                            DevShortcut::Launch(target) => {
                                if target == DevLaunchTarget::Web {
                                    if let Err(err) = launch_target_for_session(target, &ctx) {
                                        eprintln!("[dev] {err}");
                                    }
                                    continue;
                                }
                                if busy
                                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_err()
                                {
                                    println!(
                                        "[dev] another launch is already in progress; wait for it to finish..."
                                    );
                                    continue;
                                }
                                let ctx_c = ctx.clone();
                                let busy_guard = BusyResetGuard::new(Arc::clone(&busy));
                                println!("==> Launching {}...", target.label());
                                if let Err(err) = std::thread::Builder::new()
                                    .name("nv-dev-shortcut-launch".to_owned())
                                    .spawn(move || {
                                        let _busy_guard = busy_guard;
                                        if let Err(err) = launch_target_for_session(target, &ctx_c) {
                                            eprintln!("[dev] failed to launch {}: {err}", target.label());
                                        }
                                    })
                                {
                                    eprintln!("[dev] failed to spawn shortcut launch thread: {err}");
                                }
                            }
                        }
                    }
                }
            }
        });

    TtyShortcutHandle {
        shutdown,
        #[cfg(unix)]
        saved_stty: Some(saved_stty),
    }
}
