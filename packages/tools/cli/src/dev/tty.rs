//! Zero-dependency Expo-style interactive terminal shortcuts for `nv dev` (`[p]` iPhone,
//! `[i]` iOS Simulator, `[a]` Android, `[d]` Desktop, `[s]` Skia desktop, `[t]` TUI, `[w]` Web,
//! `[r]` rebuild, `[q]` quit), plus TTY handoff and log redirection when a TUI child owns the
//! foreground terminal.
//!
//! Only activates when stdin is an interactive TTY (`std::io::IsTerminal`); non-TTY runs (CI,
//! agents, pipes, `nv dev wait` harnesses) stay untouched. Uses `stty -icanon -echo` (keeping
//! `isig` for Ctrl-C and `opost` for normal newline rendering) with an automatic restore guard.

use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Read, Write as _};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;

use super::control::WatchTrigger;
use super::launch::{launch_target_for_session, DevLaunchContext, DevLaunchTarget};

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

/// Thread-safe log sink shared by `nv dev`'s watch loop, Cargo diagnostics pump, and rebuild
/// closures so output routes cleanly to a log file while a TUI child owns the terminal.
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
    Launch(DevLaunchTarget),
    ForceRebuild,
    Quit,
    Help,
}

/// Maps a raw stdin byte to an Expo-style `nv dev` shortcut (if any).
pub(crate) fn parse_dev_shortcut(byte: u8) -> Option<DevShortcut> {
    match byte {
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
        "Shortcuts: [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [t] TUI  [w] open Web  [r] rebuild  [q] quit"
            .to_owned()
    } else {
        "Shortcuts: [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [t] TUI  [r] rebuild  [q] quit"
            .to_owned()
    }
}

#[cfg(unix)]
type SharedStty = Arc<Mutex<Option<String>>>;

#[cfg(unix)]
fn enable_cbreak_stty() -> SharedStty {
    let saved = Command::new("stty")
        .arg("-g")
        .stdin(std::process::Stdio::inherit())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty());
    if saved.is_some() {
        // Keep `isig` (Ctrl-C) and `opost` (normal `\n`) intact while reading single keys.
        let _ = Command::new("stty")
            .args(["-icanon", "-echo", "min", "1", "time", "0"])
            .stdin(std::process::Stdio::inherit())
            .status();
    }
    Arc::new(Mutex::new(saved))
}

#[cfg(unix)]
fn restore_cbreak_stty(shared: &SharedStty) {
    let state = shared.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(state) = state {
        let _ = Command::new("stty")
            .arg(state)
            .stdin(std::process::Stdio::inherit())
            .status();
    }
}

#[cfg(unix)]
fn re_enable_cbreak_stty(shared: &SharedStty) {
    let saved = Command::new("stty")
        .arg("-g")
        .stdin(std::process::Stdio::inherit())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty());
    if saved.is_some() {
        let _ = Command::new("stty")
            .args(["-icanon", "-echo", "min", "1", "time", "0"])
            .stdin(std::process::Stdio::inherit())
            .status();
    }
    *shared.lock().unwrap_or_else(|e| e.into_inner()) = saved;
}

/// Guard returned by [`spawn_tty_shortcuts`]; restores terminal mode when dropped.
pub(crate) struct TtyShortcutHandle {
    #[cfg(unix)]
    saved_stty: Option<SharedStty>,
}

impl Drop for TtyShortcutHandle {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(ref shared) = self.saved_stty {
            restore_cbreak_stty(shared);
        }
    }
}

fn spawn_shutdown_signal_handler(
    trigger_tx: Sender<WatchTrigger>,
    #[cfg(unix)] saved_stty: SharedStty,
) {
    let _ = std::thread::Builder::new()
        .name("nv-dev-signal-handler".to_owned())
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

                let mut first = true;
                loop {
                    let received = {
                        #[cfg(unix)]
                        {
                            if let Some(term) = sigterm.as_mut() {
                                tokio::select! {
                                    res = tokio::signal::ctrl_c() => res.is_ok(),
                                    _ = term.recv() => true,
                                }
                            } else {
                                tokio::signal::ctrl_c().await.is_ok()
                            }
                        }
                        #[cfg(not(unix))]
                        {
                            tokio::signal::ctrl_c().await.is_ok()
                        }
                    };
                    if !received {
                        break;
                    }
                    #[cfg(unix)]
                    restore_cbreak_stty(&saved_stty);
                    if first {
                        first = false;
                        println!("\n==> Stopping `nv dev`...");
                        let _ = trigger_tx.send(WatchTrigger::Shutdown);
                    } else {
                        std::process::exit(130);
                    }
                }
            });
        });
}

/// Spawns the interactive TTY shortcut reader if stdin is a terminal; no-op in non-TTY environments.
pub(crate) fn spawn_tty_shortcuts(
    ctx: DevLaunchContext,
    trigger_tx: Sender<WatchTrigger>,
) -> TtyShortcutHandle {
    if !std::io::stdin().is_terminal() {
        return TtyShortcutHandle {
            #[cfg(unix)]
            saved_stty: None,
        };
    }

    let legend = format_shortcut_legend(ctx.web_url.is_some());
    println!("{legend}");

    #[cfg(unix)]
    let saved_stty = enable_cbreak_stty();
    #[cfg(unix)]
    spawn_shutdown_signal_handler(trigger_tx.clone(), Arc::clone(&saved_stty));
    #[cfg(not(unix))]
    spawn_shutdown_signal_handler(trigger_tx.clone());

    #[cfg(unix)]
    let reader_stty = Arc::clone(&saved_stty);
    let busy = Arc::new(AtomicBool::new(false));
    let _ = std::thread::Builder::new()
        .name("nv-dev-tty-shortcuts".to_owned())
        .spawn(move || {
            let mut buf = [0u8; 1];
            loop {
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
                            DevShortcut::ForceRebuild => {
                                println!("==> [r] Triggering rebuild...");
                                let _ = trigger_tx.send(WatchTrigger::ForceRebuild);
                            }
                            DevShortcut::Quit => {
                                println!("==> [q] Stopping `nv dev`...");
                                #[cfg(unix)]
                                restore_cbreak_stty(&reader_stty);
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
                                // Suspend `nv dev` raw stdin reading and cbreak stty synchronously
                                // while the TUI child owns the foreground terminal.
                                #[cfg(unix)]
                                restore_cbreak_stty(&reader_stty);
                                if let Err(err) = launch_target_for_session(DevLaunchTarget::Tui, &ctx) {
                                    eprintln!("[dev] failed to launch Terminal (tui): {err}");
                                }
                                #[cfg(unix)]
                                re_enable_cbreak_stty(&reader_stty);
                                busy.store(false, Ordering::SeqCst);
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
                                let busy_c = Arc::clone(&busy);
                                println!("==> Launching {}...", target.label());
                                let _ = std::thread::Builder::new()
                                    .name("nv-dev-shortcut-launch".to_owned())
                                    .spawn(move || {
                                        if let Err(err) = launch_target_for_session(target, &ctx_c) {
                                            eprintln!("[dev] failed to launch {}: {err}", target.label());
                                        }
                                        busy_c.store(false, Ordering::SeqCst);
                                    });
                            }
                        }
                    }
                }
            }
        });

    TtyShortcutHandle {
        #[cfg(unix)]
        saved_stty: Some(saved_stty),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_expo_style_tty_shortcuts() {
        assert_eq!(parse_dev_shortcut(b'p'), Some(DevShortcut::Launch(DevLaunchTarget::Ios)));
        assert_eq!(parse_dev_shortcut(b'I'), Some(DevShortcut::Launch(DevLaunchTarget::IosSim)));
        assert_eq!(parse_dev_shortcut(b'a'), Some(DevShortcut::Launch(DevLaunchTarget::Android)));
        assert_eq!(parse_dev_shortcut(b'd'), Some(DevShortcut::Launch(DevLaunchTarget::Desktop)));
        assert_eq!(parse_dev_shortcut(b's'), Some(DevShortcut::Launch(DevLaunchTarget::Skia)));
        assert_eq!(parse_dev_shortcut(b't'), Some(DevShortcut::Launch(DevLaunchTarget::Tui)));
        assert_eq!(parse_dev_shortcut(b'T'), Some(DevShortcut::Launch(DevLaunchTarget::Tui)));
        assert_eq!(parse_dev_shortcut(b'w'), Some(DevShortcut::Launch(DevLaunchTarget::Web)));
        assert_eq!(parse_dev_shortcut(b'r'), Some(DevShortcut::ForceRebuild));
        assert_eq!(parse_dev_shortcut(b'q'), Some(DevShortcut::Quit));
        assert_eq!(parse_dev_shortcut(b'?'), Some(DevShortcut::Help));
        assert_eq!(parse_dev_shortcut(b'x'), None);
        assert!(format_shortcut_legend(true).contains("[a] Android"));
        assert!(format_shortcut_legend(true).contains("[t] TUI"));
        assert!(format_shortcut_legend(false).contains("[t] TUI"));
        assert!(format_shortcut_legend(true).contains("[w] open Web"));
        assert!(!format_shortcut_legend(false).contains("[w] open Web"));
    }

    #[test]
    fn tui_handoff_policy_redirects_logs_only_on_interactive_tty() {
        let interactive = plan_tui_handoff(true, true, false);
        assert_eq!(interactive, TuiHandoffMode::InteractiveTty);
        assert!(interactive.redirects_dev_logs());

        for (stdin_tty, stdout_tty, headless) in [
            (false, true, false),
            (true, false, false),
            (false, false, false),
            (true, true, true),
            (false, false, true),
        ] {
            let mode = plan_tui_handoff(stdin_tty, stdout_tty, headless);
            assert_eq!(mode, TuiHandoffMode::HeadlessSnapshot);
            assert!(!mode.redirects_dev_logs());
        }
    }

    #[test]
    fn dev_log_sink_redirects_to_file_and_restores_console_on_drop() {
        let dir = std::env::temp_dir().join(format!(
            "nv-cli-tui-log-test-{}-{}",
            std::process::id(),
            crate::dev::session::now_unix_ms()
        ));
        let log_path = dir.join("tui-dev.log");
        let sink = DevLogSink::console();
        assert!(!sink.is_redirected());
        assert_eq!(sink.active_log_path(), None);

        {
            let _guard = sink.redirect_to_file(&log_path).expect("redirect log");
            assert!(sink.is_redirected());
            assert_eq!(sink.active_log_path().as_deref(), Some(log_path.as_path()));
            sink.info("[gen 2] rebuilt demo in 12ms");
            sink.error("warning: unused var");
        }

        assert!(!sink.is_redirected());
        assert_eq!(sink.active_log_path(), None);
        let contents = fs::read_to_string(&log_path).expect("read tui log");
        assert!(contents.contains("[gen 2] rebuilt demo in 12ms"));
        assert!(contents.contains("[stderr] warning: unused var"));
        let _ = fs::remove_dir_all(&dir);
    }
}
