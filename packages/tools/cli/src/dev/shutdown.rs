//! Process-wide shutdown & signal coordination, foreground child registration, immutable cooked
//! `stty` snapshotting, and terminal reset escapes for `nv dev`.

use std::io::{IsTerminal, Write as _};
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crossbeam_channel::Sender;

use super::control::WatchTrigger;
use super::session::DevSessionFiles;

/// Terminal reset escapes emitted if a foreground TUI child exits abnormally or unwinds:
/// leave alt-screen, show cursor, disable mouse/bracketed-paste modes, and reset SGR attributes.
const TUI_TERMINAL_RESET_SEQ: &str =
    "\x1b[?1049l\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[0m";

/// Emits ANSI reset sequences to restore a terminal left in alternate-screen or mouse-tracking
/// mode by an abnormally exiting TUI child.
pub(crate) fn emit_tui_terminal_reset() {
    if !std::io::stdout().is_terminal() {
        return;
    }
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(TUI_TERMINAL_RESET_SEQ.as_bytes());
    let _ = stdout.flush();
}

/// Immutable initial cooked `stty -g` snapshot captured once at TTY shortcut startup.
/// Never overwritten or `.take()`n on suspend so an abnormally exiting TUI child can never
/// corrupt the restored cooked terminal mode.
#[cfg(unix)]
#[derive(Clone)]
pub(crate) struct SavedCookedStty {
    initial: Arc<Option<String>>,
}

#[cfg(unix)]
impl SavedCookedStty {
    pub(crate) fn capture_and_enable_cbreak() -> Self {
        let initial = Command::new("stty")
            .arg("-g")
            .stdin(std::process::Stdio::inherit())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());
        let saved = Self {
            initial: Arc::new(initial),
        };
        saved.apply_cbreak();
        saved
    }

    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self {
            initial: Arc::new(None),
        }
    }

    /// Applies cbreak single-key mode (`-icanon -echo min 1 time 0`, keeping `isig` and `opost`).
    pub(crate) fn apply_cbreak(&self) {
        if self.initial.is_some() {
            let _ = Command::new("stty")
                .args(["-icanon", "-echo", "min", "1", "time", "0"])
                .stdin(Stdio::inherit())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    /// Idempotently restores the original cooked `stty -g` state captured at startup.
    pub(crate) fn restore_cooked(&self) {
        if let Some(ref state) = *self.initial {
            let _ = Command::new("stty")
                .arg(state)
                .stdin(Stdio::inherit())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ForegroundChild {
    pid: u32,
    is_tui: bool,
}

/// RAII registration of a foreground preview/TUI child with [`DevShutdownCoordinator`].
pub(crate) struct ForegroundChildRegistration {
    coordinator: Arc<DevShutdownCoordinator>,
    pid: u32,
}

impl Drop for ForegroundChildRegistration {
    fn drop(&mut self) {
        let mut slot = self
            .coordinator
            .foreground_child
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.is_some_and(|c| c.pid == self.pid) {
            *slot = None;
        }
    }
}

/// Single process-wide shutdown & signal coordinator for `nv dev`.
///
/// Replaces competing `tokio::signal` handlers and raw `std::process::exit()` calls so a first
/// `SIGINT`/`SIGTERM` forwards graceful shutdown to any foreground child and the watch loop,
/// letting `ChildProcessGuard`, `TuiLogRedirectGuard`, `TuiShortcutSuspendGuard`,
/// `TtyShortcutHandle`, and `DevSessionFiles` drop cleanly before exiting.
pub(crate) struct DevShutdownCoordinator {
    session_files: Arc<DevSessionFiles>,
    trigger_tx: Sender<WatchTrigger>,
    shutdown_requested: AtomicBool,
    signal_exit_code: AtomicI32,
    foreground_child: Mutex<Option<ForegroundChild>>,
    tui_shortcut_active: Mutex<bool>,
    tui_shortcut_done: Condvar,
    #[cfg(unix)]
    saved_stty: Mutex<Option<SavedCookedStty>>,
}

impl DevShutdownCoordinator {
    pub(crate) fn new(
        session_files: Arc<DevSessionFiles>,
        trigger_tx: Sender<WatchTrigger>,
    ) -> Arc<Self> {
        Arc::new(Self {
            session_files,
            trigger_tx,
            shutdown_requested: AtomicBool::new(false),
            signal_exit_code: AtomicI32::new(0),
            foreground_child: Mutex::new(None),
            tui_shortcut_active: Mutex::new(false),
            tui_shortcut_done: Condvar::new(),
            #[cfg(unix)]
            saved_stty: Mutex::new(None),
        })
    }

    pub(crate) fn is_shutdown_requested(&self) -> bool {
        self.shutdown_requested.load(Ordering::Acquire)
    }

    pub(crate) fn signal_exit_code(&self) -> i32 {
        self.signal_exit_code.load(Ordering::Acquire)
    }

    pub(crate) fn register_foreground_child(
        self: &Arc<Self>,
        pid: u32,
        is_tui: bool,
    ) -> ForegroundChildRegistration {
        *self
            .foreground_child
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(ForegroundChild { pid, is_tui });
        ForegroundChildRegistration {
            coordinator: Arc::clone(self),
            pid,
        }
    }

    #[cfg(unix)]
    pub(crate) fn register_saved_stty(&self, stty: SavedCookedStty) {
        *self.saved_stty.lock().unwrap_or_else(|e| e.into_inner()) = Some(stty);
    }

    #[cfg(unix)]
    fn restore_saved_stty(&self) {
        if let Some(ref stty) = *self.saved_stty.lock().unwrap_or_else(|e| e.into_inner()) {
            stty.restore_cooked();
        }
    }

    pub(crate) fn set_tui_shortcut_active(&self, active: bool) {
        let mut guard = self
            .tui_shortcut_active
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = active;
        if !active {
            self.tui_shortcut_done.notify_all();
        }
    }

    pub(crate) fn wait_for_tui_shortcut_exit(&self) {
        let mut guard = self
            .tui_shortcut_active
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while *guard {
            guard = self
                .tui_shortcut_done
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Handles one incoming `SIGINT` (`code = 130`, `is_sigterm = false`) or `SIGTERM`
    /// (`code = 143`, `is_sigterm = true`). Returns `Some(code)` only on a second forced signal.
    pub(crate) fn handle_signal(&self, code: i32, is_sigterm: bool) -> Option<i32> {
        let first = !self.shutdown_requested.swap(true, Ordering::SeqCst);
        let _ = self
            .signal_exit_code
            .compare_exchange(0, code, Ordering::SeqCst, Ordering::SeqCst);
        let fg = *self
            .foreground_child
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tui_shortcut = *self
            .tui_shortcut_active
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        if first {
            if let Some(child) = fg {
                #[cfg(unix)]
                {
                    let sig = if is_sigterm { "-TERM" } else { "-INT" };
                    let _ = Command::new("kill")
                        .args([sig, &child.pid.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                #[cfg(not(unix))]
                let _ = (child, is_sigterm);
            } else if !tui_shortcut {
                #[cfg(unix)]
                self.restore_saved_stty();
                println!("\n==> Stopping `nv dev`...");
            }
            let _ = self.trigger_tx.send(WatchTrigger::Shutdown);
            None
        } else {
            if let Some(child) = fg {
                #[cfg(unix)]
                let _ = Command::new("kill")
                    .args(["-KILL", &child.pid.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                #[cfg(not(unix))]
                let _ = child;
            }
            #[cfg(unix)]
            self.restore_saved_stty();
            if fg.is_some_and(|c| c.is_tui) || tui_shortcut {
                emit_tui_terminal_reset();
            }
            self.session_files.cleanup_session_file();
            Some(code)
        }
    }

    /// Installs the single process-wide `SIGINT` / `SIGTERM` handler for `nv dev`.
    pub(crate) fn install_signal_handler(self: &Arc<Self>) {
        let coord = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("nv-dev-signal".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    #[cfg(unix)]
                    let mut sigterm = tokio::signal::unix::signal(
                        tokio::signal::unix::SignalKind::terminate(),
                    )
                    .ok();

                    loop {
                        let sig = {
                            #[cfg(unix)]
                            {
                                if let Some(term) = sigterm.as_mut() {
                                    tokio::select! {
                                        res = tokio::signal::ctrl_c() => res.ok().map(|()| (130, false)),
                                        res = term.recv() => res.map(|()| (143, true)),
                                    }
                                } else {
                                    tokio::signal::ctrl_c().await.ok().map(|()| (130, false))
                                }
                            }
                            #[cfg(not(unix))]
                            {
                                tokio::signal::ctrl_c().await.ok().map(|()| (130, false))
                            }
                        };
                        let Some((code, is_sigterm)) = sig else {
                            break;
                        };
                        if let Some(force_code) = coord.handle_signal(code, is_sigterm) {
                            std::process::exit(force_code);
                        }
                    }
                });
            });
    }
}
