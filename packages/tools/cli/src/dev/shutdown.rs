//! Process-wide shutdown & signal coordination, foreground child registration, immutable cooked
//! `stty` snapshotting, and terminal reset escapes for `nv dev`.

use std::io::{IsTerminal, Write as _};
#[cfg(any(unix, windows))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crossbeam_channel::Sender;

use super::control::WatchTrigger;
use super::session::DevSessionFiles;

/// Terminal reset escapes emitted if a foreground TUI child exits abnormally or unwinds.
/// Kept in exact parity with `KITTY_KB_POP` + `LEAVE_TUI_MODES` in
/// `packages/backends/tui/src/terminal/tty/mod.rs`:
/// pop Kitty keyboard protocol, disable DEC modes 2031/2027/2004/1004, disable SGR/button/any
/// mouse tracking (1006/1003/1002/1000), clear OSC 9;4 indicator, reset cursor style (`DECSCUSR 0`)
/// and color (`OSC 112`), show cursor, reset SGR attributes, and leave alternate screen.
pub(crate) const TUI_TERMINAL_RESET_SEQ: &str = "\x1b[<u\x1b[?2031l\x1b[?2027l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b]9;4;0\x1b\\\x1b[0 q\x1b]112\x1b\\\x1b[?25h\x1b[0m\x1b[?1049l";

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
    /// Captures an immutable cooked `stty -g` snapshot without changing terminal modes.
    /// Returns an empty snapshot when stdin is not a terminal or `stty -g` fails.
    pub(crate) fn capture_cooked() -> Self {
        let initial = if std::io::stdin().is_terminal() {
            Command::new("stty")
                .arg("-g")
                .stdin(Stdio::inherit())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        Self {
            initial: Arc::new(initial),
        }
    }

    pub(crate) fn capture_and_enable_cbreak() -> Self {
        let saved = Self::capture_cooked();
        saved.apply_cbreak();
        saved
    }

    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self {
            initial: Arc::new(None),
        }
    }

    #[cfg(test)]
    pub(crate) fn from_state_for_test(state: &str) -> Self {
        Self {
            initial: Arc::new(Some(state.to_owned())),
        }
    }

    #[cfg(test)]
    pub(crate) fn state_for_test(&self) -> Option<&str> {
        self.initial.as_deref()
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

/// RAII registration of a background helper child (e.g. `dns-sd` / `avahi-publish-service`) with
/// [`DevShutdownCoordinator`] so a second forced `SIGINT`/`SIGTERM` never orphans it.
pub(crate) struct BackgroundChildRegistration {
    coordinator: Arc<DevShutdownCoordinator>,
    pid: u32,
}

impl Drop for BackgroundChildRegistration {
    fn drop(&mut self) {
        let mut children = self
            .coordinator
            .background_children
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = children.iter().position(|&p| p == self.pid) {
            children.swap_remove(pos);
        }
    }
}

/// Single process-wide shutdown & signal coordinator for `nv dev`.
///
/// Replaces competing `tokio::signal` handlers and raw `std::process::exit()` calls so a first
/// `SIGINT`/`SIGTERM` forwards graceful shutdown to any foreground child and the watch loop,
/// letting `ChildProcessGuard`, `TuiLogRedirectGuard`, `TuiShortcutSuspendGuard`,
/// `TtyShortcutHandle`, `MdnsAdvertisementGuard`, and `DevSessionFiles` drop cleanly before exiting.
pub(crate) struct DevShutdownCoordinator {
    session_files: Arc<DevSessionFiles>,
    trigger_tx: Sender<WatchTrigger>,
    shutdown_requested: AtomicBool,
    signal_exit_code: AtomicI32,
    foreground_child: Mutex<Option<ForegroundChild>>,
    background_children: Mutex<Vec<u32>>,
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
            background_children: Mutex::new(Vec::new()),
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

    /// Registers a background helper child PID (such as an OS mDNS publisher) so forced signals
    /// terminate it before `std::process::exit`. Unregisters automatically on drop.
    pub(crate) fn register_background_child(
        self: &Arc<Self>,
        pid: u32,
    ) -> BackgroundChildRegistration {
        self.background_children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(pid);
        BackgroundChildRegistration {
            coordinator: Arc::clone(self),
            pid,
        }
    }

    #[cfg(test)]
    pub(crate) fn registered_background_pids_for_test(&self) -> Vec<u32> {
        self.background_children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Registers an immutable cooked `stty -g` snapshot if none has been registered yet.
    #[cfg(unix)]
    pub(crate) fn register_saved_stty(&self, stty: SavedCookedStty) {
        let mut slot = self.saved_stty.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(stty);
        }
    }

    /// Captures and registers an immutable cooked `stty -g` snapshot (without enabling cbreak)
    /// when none is registered yet, returning the active snapshot.
    #[cfg(unix)]
    pub(crate) fn capture_and_register_cooked_stty(&self) -> SavedCookedStty {
        let mut slot = self.saved_stty.lock().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert_with(SavedCookedStty::capture_cooked)
            .clone()
    }

    #[cfg(unix)]
    pub(crate) fn restore_saved_stty(&self) {
        if let Some(ref stty) = *self.saved_stty.lock().unwrap_or_else(|e| e.into_inner()) {
            stty.restore_cooked();
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn has_registered_stty(&self) -> bool {
        self.saved_stty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Restores the saved cooked `stty` snapshot (Unix) and emits [`TUI_TERMINAL_RESET_SEQ`].
    pub(crate) fn restore_tui_terminal(&self) {
        #[cfg(unix)]
        self.restore_saved_stty();
        emit_tui_terminal_reset();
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
                signal_child_process(child.pid, is_sigterm, false);
            } else if !tui_shortcut {
                #[cfg(unix)]
                self.restore_saved_stty();
                println!("\n==> Stopping `nv dev`...");
            }
            let _ = self.trigger_tx.send(WatchTrigger::Shutdown);
            None
        } else {
            if let Some(child) = fg {
                signal_child_process(child.pid, is_sigterm, true);
            }
            let bg_pids: Vec<u32> = self
                .background_children
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            for pid in bg_pids {
                signal_child_process(pid, is_sigterm, true);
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

/// Signals a registered child process gracefully (`force == false`) or terminates it
/// forcibly (`force == true`) before `std::process::exit`.
fn signal_child_process(pid: u32, is_sigterm: bool, force: bool) {
    #[cfg(unix)]
    {
        let sig = if force {
            "-KILL"
        } else if is_sigterm {
            "-TERM"
        } else {
            "-INT"
        };
        let _ = Command::new("kill")
            .args([sig, &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = is_sigterm;
        // On Windows, the first Ctrl+C is delivered by the console to attached children; on a
        // second forced signal we terminate the child tree explicitly before `std::process::exit`.
        if force {
            let _ = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, is_sigterm, force);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_rust_byte_literal(source: &str, const_name: &str) -> String {
        let marker = format!("pub const {const_name}: &[u8] =");
        let after = source
            .split_once(&marker)
            .unwrap_or_else(|| panic!("missing `{marker}` in tty.rs"))
            .1;
        let start = after
            .find("b\"")
            .unwrap_or_else(|| panic!("missing byte literal for `{const_name}`"))
            + 2;
        let rest = &after[start..];
        let end = rest
            .find("\";")
            .unwrap_or_else(|| panic!("unterminated byte literal for `{const_name}`"));
        rest[..end].replace("\\x1b", "\x1b").replace("\\\\", "\\")
    }

    #[test]
    fn tui_terminal_reset_seq_matches_tty_driver_modes() {
        for seq in [
            "\x1b[<u",          // Kitty keyboard pop
            "\x1b[?2031l",      // DEC mode 2031 color-scheme DSR off
            "\x1b[?2027l",      // DEC mode 2027 grapheme clustering off
            "\x1b[?2004l",      // bracketed paste off
            "\x1b[?1004l",      // focus reporting off
            "\x1b[?1006l",      // SGR mouse off
            "\x1b[?1003l",      // any-event mouse off
            "\x1b[?1002l",      // button-event mouse off
            "\x1b[?1000l",      // X10 mouse off
            "\x1b]9;4;0\x1b\\", // OSC 9;4 indicator off
            "\x1b[0 q",         // DECSCUSR 0 default cursor style
            "\x1b]112\x1b\\",   // OSC 112 reset cursor color
            "\x1b[?25h",        // show cursor
            "\x1b[0m",          // reset SGR attributes
            "\x1b[?1049l",      // leave alt screen
        ] {
            assert!(
                TUI_TERMINAL_RESET_SEQ.contains(seq),
                "TUI_TERMINAL_RESET_SEQ missing `{}`",
                seq.escape_debug()
            );
        }

        let tty_rs = crate::cargo_env::find_workspace_root()
            .join("packages/backends/tui/src/terminal/tty/mod.rs");
        if tty_rs.is_file() {
            let source = std::fs::read_to_string(&tty_rs).expect("read backend tty.rs");
            let kitty_pop = extract_rust_byte_literal(&source, "KITTY_KB_POP");
            let leave_modes = extract_rust_byte_literal(&source, "LEAVE_TUI_MODES");
            assert_eq!(
                TUI_TERMINAL_RESET_SEQ,
                format!("{kitty_pop}{leave_modes}"),
                "TUI_TERMINAL_RESET_SEQ must stay in exact parity with TtyDriver KITTY_KB_POP + LEAVE_TUI_MODES"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn register_saved_stty_preserves_initial_immutable_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "nv-dev-stty-test-{}-{}",
            std::process::id(),
            crate::dev::session::now_unix_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let files = Arc::new(
            DevSessionFiles::create(&dir.join("target"), &dir, "stty-pkg").expect("session files"),
        );
        let (tx, _rx) = crossbeam_channel::unbounded::<WatchTrigger>();
        let coord = DevShutdownCoordinator::new(files, tx);
        assert!(!coord.has_registered_stty());

        coord.register_saved_stty(SavedCookedStty::from_state_for_test("cooked-initial"));
        assert!(coord.has_registered_stty());
        // Subsequent registrations or capture-and-register must NOT overwrite the initial snapshot.
        coord.register_saved_stty(SavedCookedStty::from_state_for_test("corrupted-raw"));
        let active = coord.capture_and_register_cooked_stty();
        assert_eq!(active.state_for_test(), Some("cooked-initial"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_child_registration_tracks_unregisters_and_kills_on_second_forced_signal() {
        let dir = std::env::temp_dir().join(format!(
            "nv-dev-bg-child-test-{}-{}",
            std::process::id(),
            crate::dev::session::now_unix_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let files = Arc::new(
            DevSessionFiles::create(&dir.join("target"), &dir, "bg-pkg").expect("session files"),
        );
        let (tx, _rx) = crossbeam_channel::unbounded::<WatchTrigger>();
        let coord = DevShutdownCoordinator::new(files, tx);

        // Registering and dropping cleans up the tracked PID list.
        {
            let _reg = coord.register_background_child(999_999);
            assert_eq!(coord.registered_background_pids_for_test(), vec![999_999]);
        }
        assert!(coord.registered_background_pids_for_test().is_empty());

        // Spawn a real dummy child and confirm the 2nd forced signal kills it promptly.
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        let mut child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy background child");
        let _reg = coord.register_background_child(child.id());

        // First signal requests graceful shutdown without forcing immediate exit.
        assert_eq!(coord.handle_signal(130, false), None);
        // Second forced signal terminates the registered background child and returns exit code.
        assert_eq!(coord.handle_signal(130, false), Some(130));

        let status = child.wait().expect("reap killed background child");
        assert!(
            !status.success(),
            "background child must be terminated by 2nd forced signal"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
