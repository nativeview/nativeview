//! Cross-platform TTY driver (`rustix` termios on Unix, `windows-sys` console VT mode on Windows)
//! with RAII terminal restoration, `Once`-guarded panic-hook cleanup, async-signal-safe raw restore,
//! and `SIGINT`/`SIGTERM`/`SIGHUP`/`SIGWINCH` flags.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

/// Escape sequences to enter the alternate screen, hide the cursor, and enable SGR mouse, focus,
/// bracketed paste, and DEC mode 2031 color-scheme change notifications.
pub const ENTER_TUI_MODES: &[u8] =
    b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[?2031h";

/// Escape sequences to restore the terminal cleanly (idempotent; emitted on Drop and panic hook).
pub const LEAVE_TUI_MODES: &[u8] =
    b"\x1b[?2031l\x1b[?2027l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[0 q\x1b[?25h\x1b[0m\x1b[?1049l";

/// Kitty keyboard protocol push sequence (flags = 1 disambiguate + 2 report event types = 3).
pub const KITTY_KB_PUSH: &[u8] = b"\x1b[>3u";
/// Kitty keyboard protocol pop sequence.
pub const KITTY_KB_POP: &[u8] = b"\x1b[<u";
/// DEC mode 2027 grapheme clustering enable.
pub const MODE_2027_ENABLE: &[u8] = b"\x1b[?2027h";
/// DEC mode 2031 color-scheme notification enable (`CSI ? 2031 h`).
pub const MODE_2031_ENABLE: &[u8] = b"\x1b[?2031h";
/// DEC mode 2031 color-scheme notification disable (`CSI ? 2031 l`).
pub const MODE_2031_DISABLE: &[u8] = b"\x1b[?2031l";

pub(super) static SIG_EXIT: AtomicBool = AtomicBool::new(false);
pub(super) static SIG_RESIZE: AtomicBool = AtomicBool::new(false);
pub(super) static KITTY_KB_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_ONCE: Once = Once::new();

/// Outcome of polling and reading bytes from [`TtyDriver::read_input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtyRead {
    /// Successfully read `n > 0` input bytes into the caller's buffer.
    Bytes(usize),
    /// Poll timed out or was interrupted by a signal (`EINTR` / `SIGWINCH`) with no input bytes.
    Timeout,
    /// Input stream reached EOF or hangup (`read == 0`, `POLLHUP`/`POLLERR`/`POLLNVAL`, broken pipe).
    Eof,
}

/// Terminal grid and optional pixel dimensions reported by the OS TTY driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    /// Width in character columns.
    pub cols: u16,
    /// Height in character rows.
    pub rows: u16,
    /// Optional pixel width reported by the terminal (`0` if unavailable).
    pub pixel_width: u16,
    /// Optional pixel height reported by the terminal (`0` if unavailable).
    pub pixel_height: u16,
}

/// Returns `true` when `SIGINT`, `SIGTERM`, `SIGHUP`, or a Windows console close event was received.
#[inline]
pub fn exit_requested() -> bool {
    SIG_EXIT.load(Ordering::Relaxed)
}

/// Atomically consumes a pending `SIGWINCH` / console resize notification.
#[inline]
pub fn take_resize_flag() -> bool {
    SIG_RESIZE.swap(false, Ordering::AcqRel)
}

/// Marks Kitty keyboard protocol active so cleanup always emits `CSI < u`.
#[inline]
pub fn mark_kitty_keyboard_pushed(active: bool) {
    KITTY_KB_ACTIVE.store(active, Ordering::Release);
}

pub(super) fn install_panic_hook_once() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            platform::restore_terminal_global();
            prev_hook(info);
        }));
    });
}

pub use platform::{TtyDriver, TtyWakeHandle};
