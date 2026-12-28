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

#[cfg(all(test, unix))]
mod signal_tests;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::input::{TerminalInput, VtInputDecoder};
use super::probe::TerminalCaps;

/// Maximum plausible terminal width or height in cells.
pub const MAX_TERMINAL_DIM: u16 = 4096;

/// Maximum plausible total cell count (`cols * rows`, 1 Mi cells) to prevent OOM on corrupted or
/// hostile `TIOCGWINSZ` / resize reports.
pub const MAX_TERMINAL_CELLS: usize = 1 << 20;

/// Automatic expiry duration for tracked terminal queries so unsupported terminals that never
/// reply cannot stall clean exit or suspend.
pub const QUERY_EXPIRY: Duration = Duration::from_millis(150);

/// Default maximum wait when draining in-flight terminal query replies on clean exit / suspend.
pub const DEFAULT_QUERY_DRAIN_WAIT: Duration = Duration::from_millis(50);

/// Bounded extension applied when [`VtInputDecoder::is_mid_sequence`] is true at the drain deadline.
const QUERY_DRAIN_MID_SEQ_EXTEND: Duration = Duration::from_millis(25);

/// Hard upper bound for query draining including bounded mid-sequence extensions.
const QUERY_DRAIN_MAX_WAIT: Duration = Duration::from_millis(100);

/// Escape sequences disabling mouse, focus, bracketed paste, and DEC mode 2031 input reporting
/// before draining in-flight terminal query replies so pointer motion cannot flood the drain.
pub const DISABLE_INPUT_REPORTING: &[u8] =
    b"\x1b[?2031l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l";

/// Escape sequences to enter the alternate screen, hide the cursor, and enable SGR mouse, focus,
/// bracketed paste, and DEC mode 2031 color-scheme change notifications.
pub const ENTER_TUI_MODES: &[u8] =
    b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[?2031h";

/// Escape sequences to enable TUI modes without entering the alternate screen (Inline Mode).
///
/// Leaves SGR mouse reporting (`1000`/`1002`/`1003`/`1006`) disabled so native terminal
/// scrollback selection and wheel scrolling continue to work without row misalignment.
pub const ENTER_TUI_MODES_NO_ALT: &[u8] = b"\x1b[?25l\x1b[?1004h\x1b[?2004h\x1b[?2031h";

/// Escape sequences to enter the alternate screen buffer and enable SGR mouse reporting.
pub const ENTER_ALT_SCREEN_MODES: &[u8] =
    b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";

/// Escape sequences to disable SGR mouse reporting and exit the alternate screen buffer.
pub const LEAVE_ALT_SCREEN_MODES: &[u8] =
    b"\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1049l";

/// Escape sequences to restore the terminal cleanly (idempotent; emitted on Drop and panic hook).
pub const LEAVE_TUI_MODES: &[u8] =
    b"\x1b[?2031l\x1b[?2027l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b]9;4;0\x1b\\\x1b[0 q\x1b]112\x1b\\\x1b[?25h\x1b[0m\x1b[?1049l";

/// Escape sequences to restore TUI modes cleanly without leaving the alternate screen.
pub const LEAVE_TUI_MODES_NO_ALT: &[u8] =
    b"\x1b[?2031l\x1b[?2027l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b]9;4;0\x1b\\\x1b[0 q\x1b]112\x1b\\\x1b[?25h\x1b[0m";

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
pub(super) static SUSPEND_REQUESTED: AtomicBool = AtomicBool::new(false);
pub(super) static KITTY_KB_ACTIVE: AtomicBool = AtomicBool::new(false);
static LINEAR_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static ALT_SCREEN_ACTIVE: AtomicBool = AtomicBool::new(false);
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

impl TerminalSize {
    /// Returns `true` when `cols` and `rows` are within `1..=MAX_TERMINAL_DIM` and
    /// `cols * rows <= MAX_TERMINAL_CELLS`.
    #[inline]
    pub const fn is_plausible(&self) -> bool {
        self.cols >= 1
            && self.cols <= MAX_TERMINAL_DIM
            && self.rows >= 1
            && self.rows <= MAX_TERMINAL_DIM
            && (self.cols as usize) * (self.rows as usize) <= MAX_TERMINAL_CELLS
    }

    /// Clamps `cols` and `rows` to plausible terminal bounds (`1..=MAX_TERMINAL_DIM` and
    /// `cols * rows <= MAX_TERMINAL_CELLS`).
    #[inline]
    pub const fn clamp_plausible(mut self) -> Self {
        if self.cols < 1 {
            self.cols = 1;
        } else if self.cols > MAX_TERMINAL_DIM {
            self.cols = MAX_TERMINAL_DIM;
        }
        if self.rows < 1 {
            self.rows = 1;
        } else if self.rows > MAX_TERMINAL_DIM {
            self.rows = MAX_TERMINAL_DIM;
        }
        let max_rows = MAX_TERMINAL_CELLS / (self.cols as usize);
        let max_rows_u16 = if max_rows < 1 {
            1
        } else if max_rows > MAX_TERMINAL_DIM as usize {
            MAX_TERMINAL_DIM
        } else {
            max_rows as u16
        };
        if self.rows > max_rows_u16 {
            self.rows = max_rows_u16;
        }
        self
    }
}

/// Clamps raw `(cols, rows)` cell dimensions to plausible terminal bounds (`1..=MAX_TERMINAL_DIM`
/// and `cols * rows <= MAX_TERMINAL_CELLS`).
#[inline]
pub const fn clamp_terminal_dims(cols: u16, rows: u16) -> (u16, u16) {
    let clamped = TerminalSize {
        cols,
        rows,
        pixel_width: 0,
        pixel_height: 0,
    }
    .clamp_plausible();
    (clamped.cols, clamped.rows)
}

/// Returns `true` when `SIGINT`, `SIGTERM`, `SIGHUP`, or a Windows console close event was received.
#[inline]
pub fn exit_requested() -> bool {
    SIG_EXIT.load(Ordering::Acquire)
}

/// Returns `true` when a `SIGWINCH` / console resize notification is pending without consuming it.
#[inline]
pub fn resize_pending() -> bool {
    SIG_RESIZE.load(Ordering::Acquire)
}

/// Atomically consumes a pending `SIGWINCH` / console resize notification.
#[inline]
pub fn take_resize_flag() -> bool {
    SIG_RESIZE.swap(false, Ordering::AcqRel)
}

/// Returns `true` when a Unix `SIGTSTP` suspend notification is pending without consuming it.
#[inline]
pub fn suspend_pending() -> bool {
    SUSPEND_REQUESTED.load(Ordering::Acquire)
}

/// Atomically consumes a pending Unix `SIGTSTP` suspend notification.
#[inline]
pub fn take_suspend_flag() -> bool {
    SUSPEND_REQUESTED.swap(false, Ordering::AcqRel)
}

/// Marks Kitty keyboard protocol active so cleanup always emits `CSI < u`.
#[inline]
pub fn mark_kitty_keyboard_pushed(active: bool) {
    KITTY_KB_ACTIVE.store(active, Ordering::Release);
}

/// Marks whether the alternate screen buffer (`\x1b[?1049h`) is currently active so panic/Drop
/// teardown (`restore_terminal_global`) stays in sync with runtime screen-mode transitions.
#[inline]
pub fn mark_alt_screen_active(active: bool) {
    ALT_SCREEN_ACTIVE.store(active, Ordering::Release);
}

/// Returns `true` when the alternate screen buffer (`\x1b[?1049h`) is currently active.
#[inline]
pub fn is_alt_screen_active() -> bool {
    ALT_SCREEN_ACTIVE.load(Ordering::Acquire)
}

/// Writes the escape sequence for a runtime `AltScreen <-> Inline` screen-buffer transition into
/// `out`, popping the per-screen Kitty keyboard stack before switching buffers and re-pushing it
/// afterwards when requested.
pub fn write_alt_screen_transition(
    out: &mut Vec<u8>,
    to_alt_screen: bool,
    pop_kitty: bool,
    push_kitty: bool,
) {
    if pop_kitty {
        out.extend_from_slice(KITTY_KB_POP);
    }
    out.extend_from_slice(if to_alt_screen {
        ENTER_ALT_SCREEN_MODES
    } else {
        LEAVE_ALT_SCREEN_MODES
    });
    if push_kitty {
        out.extend_from_slice(KITTY_KB_PUSH);
    }
}

#[derive(Debug, Default)]
pub(super) struct QueryTracker {
    last_query_sent: Option<Instant>,
    in_flight_queries: u32,
}

impl QueryTracker {
    #[inline]
    pub(super) fn note_query(&mut self) {
        self.note_queries_at(1, Instant::now());
    }

    #[inline]
    pub(super) fn note_queries(&mut self, count: u32) {
        self.note_queries_at(count, Instant::now());
    }

    #[inline]
    #[cfg(test)]
    pub(super) fn note_query_at(&mut self, now: Instant) {
        self.note_queries_at(1, now);
    }

    pub(super) fn note_queries_at(&mut self, count: u32, now: Instant) {
        if count == 0 {
            return;
        }
        self.expire_stale_at(now);
        self.in_flight_queries = self.in_flight_queries.saturating_add(count);
        self.last_query_sent = Some(now);
    }

    #[inline]
    pub(super) fn note_query_reply(&mut self) {
        self.note_query_reply_at(Instant::now());
    }

    pub(super) fn note_query_reply_at(&mut self, now: Instant) {
        self.expire_stale_at(now);
        self.in_flight_queries = self.in_flight_queries.saturating_sub(1);
        if self.in_flight_queries == 0 {
            self.last_query_sent = None;
        }
    }

    pub(super) fn expire_stale_at(&mut self, now: Instant) {
        if let Some(sent) = self.last_query_sent
            && now.saturating_duration_since(sent) > QUERY_EXPIRY
        {
            self.in_flight_queries = 0;
            self.last_query_sent = None;
        }
    }

    #[inline]
    pub(super) fn has_in_flight(&mut self) -> bool {
        self.has_in_flight_at(Instant::now())
    }

    pub(super) fn has_in_flight_at(&mut self, now: Instant) -> bool {
        self.expire_stale_at(now);
        self.in_flight_queries > 0
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.in_flight_queries = 0;
        self.last_query_sent = None;
    }
}

pub(super) fn drain_queries_with<F>(
    queries: &mut QueryTracker,
    decoder: &mut VtInputDecoder,
    max_wait: Duration,
    mut read_fn: F,
) where
    F: FnMut(&mut [u8], i32) -> io::Result<TtyRead>,
{
    let start = Instant::now();
    if !queries.has_in_flight_at(start) && !decoder.is_mid_sequence() {
        return;
    }
    let mut deadline = start + max_wait;
    let hard_deadline = start
        + max_wait
            .saturating_add(Duration::from_millis(50))
            .min(QUERY_DRAIN_MAX_WAIT)
            .max(max_wait);
    let mut read_buf = [0u8; 512];
    let mut decoded = Vec::new();

    loop {
        let now = Instant::now();
        if !queries.has_in_flight_at(now) && !decoder.is_mid_sequence() {
            break;
        }
        if now >= deadline {
            if decoder.is_mid_sequence() && now < hard_deadline {
                deadline = (now + QUERY_DRAIN_MID_SEQ_EXTEND).min(hard_deadline);
            } else {
                break;
            }
        }
        let rem_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .clamp(1, 20) as i32;
        match read_fn(&mut read_buf, rem_ms) {
            Ok(TtyRead::Bytes(n)) => {
                decoder.feed(&read_buf[..n]);
                decoded.clear();
                decoder.drain_into(&mut decoded);
                let after = Instant::now();
                for ev in decoded.drain(..) {
                    if matches!(ev, TerminalInput::Probe(_) | TerminalInput::Osc52 { .. }) {
                        queries.note_query_reply_at(after);
                    }
                }
            }
            Ok(TtyRead::Timeout) => {}
            Ok(TtyRead::Eof) | Err(_) => break,
        }
    }
    queries.clear();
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

#[cfg(unix)]
pub use platform::suspend_process_via_sigtstp;
pub use platform::{TtyDriver, TtyWakeHandle};

struct UnparkGuard<'a> {
    tty: &'a mut TtyDriver,
    alt_screen: bool,
    caps: &'a TerminalCaps,
    armed: bool,
}

impl Drop for UnparkGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.tty.unpark(self.alt_screen, self.caps);
        }
    }
}

impl TtyDriver {
    /// Enter raw keyboard mode without negotiating VT protocols or changing the screen.
    pub fn enter_linear() -> io::Result<Self> {
        Self::enter_raw(false, true)
    }

    /// Whether terminal escape output is disabled for this session.
    pub fn is_linear(&self) -> bool {
        LINEAR_ACTIVE.load(Ordering::Acquire)
    }

    /// Returns `true` while the TTY driver is parked in cooked/original mode (e.g. during
    /// `SIGTSTP` suspend or an interactive subprocess handoff).
    #[inline]
    pub const fn is_parked(&self) -> bool {
        self.parked
    }

    /// Returns `true` when this TTY session is configured for the alternate screen buffer.
    #[inline]
    pub const fn is_alt_screen(&self) -> bool {
        self.alt_screen
    }

    /// Switches between alternate screen (`alt_screen == true`) and inline scrollback mode
    /// (`alt_screen == false`) at runtime, popping and re-pushing the per-screen Kitty keyboard
    /// stack around `\x1b[?1049h`/`\x1b[?1049l` and enabling/disabling SGR mouse reporting.
    ///
    /// Returns `Ok(true)` when the screen mode changed, or `Ok(false)` when already in the
    /// requested mode.
    pub fn set_alt_screen(&mut self, alt_screen: bool, caps: &TerminalCaps) -> io::Result<bool> {
        if self.alt_screen == alt_screen {
            return Ok(false);
        }
        if self.parked {
            self.alt_screen = alt_screen;
            return Ok(true);
        }
        let was_kitty = KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel);
        let mut seq = Vec::with_capacity(
            KITTY_KB_POP.len() + ENTER_ALT_SCREEN_MODES.len() + KITTY_KB_PUSH.len(),
        );
        write_alt_screen_transition(&mut seq, alt_screen, was_kitty, caps.kitty_keyboard);
        mark_alt_screen_active(alt_screen);
        if caps.kitty_keyboard {
            mark_kitty_keyboard_pushed(true);
        }
        self.alt_screen = alt_screen;
        self.write_all(&seq)?;
        Ok(true)
    }

    /// Non-destructively parks the TTY back into its original cooked/console mode so the process
    /// can suspend (`SIGTSTP`) or hand the terminal to an interactive child process without
    /// consuming saved terminal state.
    ///
    /// Pops Kitty keyboard protocol if active, emits teardown escapes (exiting alt screen only
    /// when `alt_screen` is `true` or alt screen is currently active), drains in-flight terminal
    /// queries for up to 50 ms while still in raw mode, restores the saved terminal modes, and
    /// disarms the global panic teardown guard while parked.
    pub fn park(&mut self, alt_screen: bool, decoder: &mut VtInputDecoder) -> io::Result<()> {
        if self.parked {
            return Ok(());
        }
        let exit_alt = ALT_SCREEN_ACTIVE.swap(false, Ordering::AcqRel) || alt_screen;
        let mut seq = Vec::with_capacity(KITTY_KB_POP.len() + LEAVE_TUI_MODES.len());
        if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
            seq.extend_from_slice(KITTY_KB_POP);
        }
        seq.extend_from_slice(if exit_alt {
            LEAVE_TUI_MODES
        } else {
            LEAVE_TUI_MODES_NO_ALT
        });
        if !self.is_linear() {
            self.write_all(&seq)?;
        }
        self.drain_queries(decoder, DEFAULT_QUERY_DRAIN_WAIT);
        self.park_platform()?;
        GUARD_ACTIVE.store(false, Ordering::Release);
        self.parked = true;
        Ok(())
    }

    /// Re-enters raw TTY mode and TUI escape modes after [`Self::park`], re-arming the global
    /// panic teardown guard before emitting screen/input/protocol re-entry sequences.
    pub fn unpark(&mut self, alt_screen: bool, caps: &TerminalCaps) -> io::Result<()> {
        if !self.parked {
            return Ok(());
        }
        self.unpark_platform()?;
        mark_alt_screen_active(alt_screen);
        self.alt_screen = alt_screen;
        GUARD_ACTIVE.store(true, Ordering::Release);
        self.parked = false;
        if self.is_linear() {
            return Ok(());
        }

        let mut seq = Vec::with_capacity(
            ENTER_TUI_MODES.len() + MODE_2027_ENABLE.len() + KITTY_KB_PUSH.len(),
        );
        seq.extend_from_slice(if alt_screen {
            ENTER_TUI_MODES
        } else {
            ENTER_TUI_MODES_NO_ALT
        });
        if caps.mode_2027 {
            seq.extend_from_slice(MODE_2027_ENABLE);
        }
        if caps.kitty_keyboard {
            seq.extend_from_slice(KITTY_KB_PUSH);
            mark_kitty_keyboard_pushed(true);
        }
        self.write_all(&seq)
    }

    /// Hands the terminal to an interactive child command (`cmd`), parking the TTY before spawning
    /// and guaranteeing restoration via an RAII unpark guard even if spawning/waiting fails or
    /// panics.
    ///
    /// When `strip_resume_token` is `true`, removes `OSC7577_TOKEN` from `cmd`'s environment so
    /// the child cannot overwrite the parent's `OSC 7577` resume slot. Signal/console-break
    /// isolation is installed in the parent *only after* `cmd.spawn()` while waiting, and restored
    /// before `unpark()`.
    pub fn exec_interactive(
        &mut self,
        cmd: &mut std::process::Command,
        alt_screen: bool,
        caps: &TerminalCaps,
        decoder: &mut VtInputDecoder,
        strip_resume_token: bool,
    ) -> io::Result<std::process::ExitStatus> {
        self.park(alt_screen, decoder)?;
        let mut unpark_guard = UnparkGuard {
            tty: self,
            alt_screen,
            caps,
            armed: true,
        };
        if strip_resume_token {
            cmd.env_remove(crate::flush::OSC7577_TOKEN_ENV);
        }
        let mut child = cmd.spawn()?;
        let wait_res = {
            let _sig_guard = platform::ChildWaitSignalGuard::install();
            child.wait()
        };
        unpark_guard.armed = false;
        let unpark_res = unpark_guard.tty.unpark(alt_screen, caps);
        let status = wait_res?;
        unpark_res?;
        Ok(status)
    }

    /// Marks one terminal query as in flight (automatically expiring after [`QUERY_EXPIRY`]).
    #[inline]
    pub fn note_query(&mut self) {
        self.queries.note_query();
    }

    /// Marks `count` terminal queries as in flight (automatically expiring after [`QUERY_EXPIRY`]).
    #[inline]
    pub fn note_queries(&mut self, count: u32) {
        self.queries.note_queries(count);
    }

    /// Marks one reply to an in-flight terminal query as received.
    #[inline]
    pub fn note_query_reply(&mut self) {
        self.queries.note_query_reply();
    }

    /// Returns `true` when at least one non-expired terminal query is currently in flight.
    #[inline]
    pub fn has_in_flight_queries(&mut self) -> bool {
        self.queries.has_in_flight()
    }

    /// Drains any in-flight terminal query replies (or completes an active partial VT sequence in
    /// `decoder`) for up to `max_wait`, extending in bounded 25 ms increments up to 100 ms while
    /// [`VtInputDecoder::is_mid_sequence`] remains true so late replies never leak into the shell.
    pub fn drain_queries(&mut self, decoder: &mut VtInputDecoder, max_wait: Duration) {
        let mut queries = core::mem::take(&mut self.queries);
        drain_queries_with(&mut queries, decoder, max_wait, |buf, ms| {
            self.read_input(buf, ms)
        });
        self.queries = queries;
    }
}
