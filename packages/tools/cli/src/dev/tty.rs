//! Zero-dependency Expo-style interactive terminal shortcuts for `nv dev` (`[p]` iPhone,
//! `[i]` iOS Simulator, `[a]` Android, `[d]` Desktop, `[s]` Skia desktop, `[w]` Web, `[r]` rebuild, `[q]` quit).
//!
//! Only activates when stdin is an interactive TTY (`std::io::IsTerminal`); non-TTY runs (CI,
//! agents, pipes, `nv dev wait` harnesses) stay untouched. Uses `stty -icanon -echo` (keeping
//! `isig` for Ctrl-C and `opost` for normal newline rendering) with an automatic restore guard.

use std::io::{IsTerminal, Read};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;

use super::control::WatchTrigger;
use super::launch::{launch_target_for_session, DevLaunchContext, DevLaunchTarget};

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
        "Shortcuts: [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [w] open Web  [r] rebuild  [q] quit"
            .to_owned()
    } else {
        "Shortcuts: [p] iPhone  [i] iOS Simulator  [a] Android  [d] Desktop  [s] Skia  [r] rebuild  [q] quit"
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
            let mut stdin = std::io::stdin().lock();
            let mut buf = [0u8; 1];
            loop {
                match stdin.read(&mut buf) {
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
        assert_eq!(parse_dev_shortcut(b'w'), Some(DevShortcut::Launch(DevLaunchTarget::Web)));
        assert_eq!(parse_dev_shortcut(b'r'), Some(DevShortcut::ForceRebuild));
        assert_eq!(parse_dev_shortcut(b'q'), Some(DevShortcut::Quit));
        assert_eq!(parse_dev_shortcut(b'?'), Some(DevShortcut::Help));
        assert_eq!(parse_dev_shortcut(b'x'), None);
        assert!(format_shortcut_legend(true).contains("[a] Android"));
        assert!(format_shortcut_legend(true).contains("[w] open Web"));
        assert!(!format_shortcut_legend(false).contains("[w] open Web"));
    }
}
