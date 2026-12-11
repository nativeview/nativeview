//! Cross-platform TTY driver (`rustix` termios on Unix, `windows-sys` console VT mode on Windows)
//! with RAII terminal restoration, panic-hook cleanup, and `SIGINT`/`SIGTERM`/`SIGWINCH` flags.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

/// Escape sequences to enter the alternate screen, hide the cursor, and enable SGR mouse, focus,
/// and bracketed paste.
pub const ENTER_TUI_MODES: &[u8] =
    b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1004h\x1b[?2004h";

/// Escape sequences to restore the terminal cleanly (idempotent; emitted on Drop and panic hook).
pub const LEAVE_TUI_MODES: &[u8] =
    b"\x1b[?2027l\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[0 q\x1b[?25h\x1b[0m\x1b[?1049l";

/// Kitty keyboard protocol push sequence (flags = 1 disambiguate + 2 report event types = 3).
pub const KITTY_KB_PUSH: &[u8] = b"\x1b[>3u";
/// Kitty keyboard protocol pop sequence.
pub const KITTY_KB_POP: &[u8] = b"\x1b[<u";
/// DEC mode 2027 grapheme clustering enable.
pub const MODE_2027_ENABLE: &[u8] = b"\x1b[?2027h";

static SIG_EXIT: AtomicBool = AtomicBool::new(false);
static SIG_RESIZE: AtomicBool = AtomicBool::new(false);
static KITTY_KB_ACTIVE: AtomicBool = AtomicBool::new(false);
static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);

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

/// Returns `true` when `SIGINT` or `SIGTERM` has been received.
#[inline]
pub fn exit_requested() -> bool {
    SIG_EXIT.load(Ordering::Relaxed)
}

/// Atomically consumes a pending `SIGWINCH` resize notification.
#[inline]
pub fn take_resize_flag() -> bool {
    SIG_RESIZE.swap(false, Ordering::AcqRel)
}

/// Marks Kitty keyboard protocol active so cleanup always emits `CSI < u`.
#[inline]
pub fn mark_kitty_keyboard_pushed(active: bool) {
    KITTY_KB_ACTIVE.store(active, Ordering::Release);
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::io::Write;
    use std::os::fd::BorrowedFd;
    use std::sync::Mutex;

    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::stdio::{stdin, stdout};
    use rustix::termios::{self, OptionalActions, Termios};

    static SAVED_TERMIOS: Mutex<Option<Termios>> = Mutex::new(None);

    extern "C" fn handle_exit_signal(_sig: libc::c_int) {
        SIG_EXIT.store(true, Ordering::Relaxed);
    }

    extern "C" fn handle_winch_signal(_sig: libc::c_int) {
        SIG_RESIZE.store(true, Ordering::Relaxed);
    }

    fn install_signal_handlers() {
        // SAFETY: `sigaction` installs trivial async-signal-safe atomic-store handlers with
        // `SA_RESTART = 0` so blocking `poll()` wakes immediately on SIGINT/SIGTERM/SIGWINCH.
        unsafe {
            let mut exit_act: libc::sigaction = core::mem::zeroed();
            exit_act.sa_sigaction = handle_exit_signal as *const () as usize;
            libc::sigemptyset(&mut exit_act.sa_mask);
            exit_act.sa_flags = 0;
            libc::sigaction(libc::SIGINT, &exit_act, core::ptr::null_mut());
            libc::sigaction(libc::SIGTERM, &exit_act, core::ptr::null_mut());

            let mut winch_act: libc::sigaction = core::mem::zeroed();
            winch_act.sa_sigaction = handle_winch_signal as *const () as usize;
            libc::sigemptyset(&mut winch_act.sa_mask);
            winch_act.sa_flags = 0;
            libc::sigaction(libc::SIGWINCH, &winch_act, core::ptr::null_mut());
        }
    }

    pub fn restore_terminal_global() {
        if !GUARD_ACTIVE.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut out = io::stdout().lock();
        if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
            let _ = out.write_all(KITTY_KB_POP);
        }
        let _ = out.write_all(LEAVE_TUI_MODES);
        let _ = out.flush();

        if let Ok(mut guard) = SAVED_TERMIOS.lock()
            && let Some(orig) = guard.take()
        {
            let _ = termios::tcsetattr(stdin(), OptionalActions::Now, &orig);
        }
    }

    /// RAII Unix TTY driver managing raw mode, alt screen, signal flags, and panic restore.
    pub struct TtyDriver {
        _private: (),
    }

    impl TtyDriver {
        /// Enters raw mode + alternate screen and installs signal handlers and a panic hook.
        pub fn enter() -> io::Result<Self> {
            SIG_EXIT.store(false, Ordering::Relaxed);
            SIG_RESIZE.store(false, Ordering::Relaxed);

            let orig = termios::tcgetattr(stdin())
                .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;
            let mut raw = orig.clone();
            raw.make_raw();
            termios::tcsetattr(stdin(), OptionalActions::Now, &raw)
                .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;

            if let Ok(mut guard) = SAVED_TERMIOS.lock() {
                *guard = Some(orig);
            }
            GUARD_ACTIVE.store(true, Ordering::Release);

            // Install panic hook that restores terminal modes before delegating to the prior hook.
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal_global();
                prev_hook(info);
            }));

            install_signal_handlers();

            let mut out = io::stdout().lock();
            out.write_all(ENTER_TUI_MODES)?;
            out.flush()?;

            Ok(Self { _private: () })
        }

        /// Queries current terminal columns, rows, and optional pixel dimensions via `TIOCGWINSZ`.
        pub fn window_size(&self) -> io::Result<TerminalSize> {
            let ws = termios::tcgetwinsize(stdout())
                .or_else(|_| termios::tcgetwinsize(stdin()))
                .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;
            Ok(TerminalSize {
                cols: ws.ws_col.max(1),
                rows: ws.ws_row.max(1),
                pixel_width: ws.ws_xpixel,
                pixel_height: ws.ws_ypixel,
            })
        }

        /// Polls stdin for up to `timeout_ms` milliseconds and reads available bytes into `buf`.
        /// Returns `Ok(0)` on timeout or signal interruption.
        pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
            let fd: BorrowedFd<'_> = stdin();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            let ts = if timeout_ms < 0 {
                None
            } else {
                let ms = timeout_ms as u64;
                Some(Timespec {
                    tv_sec: (ms / 1000) as _,
                    tv_nsec: ((ms % 1000) * 1_000_000) as _,
                })
            };
            match poll(&mut fds, ts.as_ref()) {
                Ok(0) => Ok(0),
                Ok(_) => {
                    if !fds[0].revents().contains(PollFlags::IN) {
                        return Ok(0);
                    }
                    // SAFETY: `libc::read` on stdin fd 0 writes at most `buf.len()` bytes into `buf`.
                    let n = unsafe {
                        libc::read(
                            libc::STDIN_FILENO,
                            buf.as_mut_ptr().cast::<libc::c_void>(),
                            buf.len(),
                        )
                    };
                    if n < 0 {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted
                            || err.kind() == io::ErrorKind::WouldBlock
                        {
                            return Ok(0);
                        }
                        return Err(err);
                    }
                    Ok(n as usize)
                }
                Err(e) if e == rustix::io::Errno::INTR => Ok(0),
                Err(e) => Err(io::Error::from_raw_os_error(e.raw_os_error())),
            }
        }

        /// Writes all bytes to stdout and flushes.
        pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            let mut out = io::stdout().lock();
            out.write_all(bytes)?;
            out.flush()
        }
    }

    impl Drop for TtyDriver {
        fn drop(&mut self) {
            restore_terminal_global();
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleCtrlHandler,
        SetConsoleMode, CONSOLE_SCREEN_BUFFER_INFO, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT,
        CTRL_C_EVENT, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
        ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    static SAVED_MODES: Mutex<Option<(u32, u32)>> = Mutex::new(None);

    unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
        if matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
            SIG_EXIT.store(true, Ordering::Relaxed);
            return 1;
        }
        0
    }

    pub fn restore_terminal_global() {
        if !GUARD_ACTIVE.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut out = io::stdout().lock();
        if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
            let _ = out.write_all(KITTY_KB_POP);
        }
        let _ = out.write_all(LEAVE_TUI_MODES);
        let _ = out.flush();

        if let Ok(mut guard) = SAVED_MODES.lock()
            && let Some((in_mode, out_mode)) = guard.take()
        {
            // SAFETY: Restoring previously captured console handles/modes.
            unsafe {
                let h_in = GetStdHandle(STD_INPUT_HANDLE);
                let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
                if h_in != INVALID_HANDLE_VALUE {
                    SetConsoleMode(h_in, in_mode);
                }
                if h_out != INVALID_HANDLE_VALUE {
                    SetConsoleMode(h_out, out_mode);
                }
            }
        }
    }

    /// RAII Windows ConPTY / VT console driver.
    pub struct TtyDriver {
        h_in: HANDLE,
        h_out: HANDLE,
    }

    impl TtyDriver {
        /// Enters raw VT console mode + alternate screen and installs a ctrl handler and panic hook.
        pub fn enter() -> io::Result<Self> {
            SIG_EXIT.store(false, Ordering::Relaxed);
            SIG_RESIZE.store(false, Ordering::Relaxed);

            // SAFETY: Standard Win32 console mode setup for raw VT I/O.
            let (h_in, h_out, orig_in, orig_out) = unsafe {
                let h_in = GetStdHandle(STD_INPUT_HANDLE);
                let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
                if h_in == INVALID_HANDLE_VALUE || h_out == INVALID_HANDLE_VALUE {
                    return Err(io::Error::last_os_error());
                }
                let mut orig_in = 0u32;
                let mut orig_out = 0u32;
                if GetConsoleMode(h_in, &mut orig_in) == 0
                    || GetConsoleMode(h_out, &mut orig_out) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                let raw_in = (orig_in
                    & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT))
                    | ENABLE_VIRTUAL_TERMINAL_INPUT;
                let raw_out =
                    orig_out | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
                if SetConsoleMode(h_in, raw_in) == 0 || SetConsoleMode(h_out, raw_out) == 0 {
                    return Err(io::Error::last_os_error());
                }
                SetConsoleCtrlHandler(Some(ctrl_handler), 1);
                (h_in, h_out, orig_in, orig_out)
            };

            if let Ok(mut guard) = SAVED_MODES.lock() {
                *guard = Some((orig_in, orig_out));
            }
            GUARD_ACTIVE.store(true, Ordering::Release);

            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal_global();
                prev_hook(info);
            }));

            let mut out = io::stdout().lock();
            out.write_all(ENTER_TUI_MODES)?;
            out.flush()?;

            Ok(Self { h_in, h_out })
        }

        /// Queries current console screen buffer columns and rows.
        pub fn window_size(&self) -> io::Result<TerminalSize> {
            // SAFETY: Queries active screen buffer window dimensions.
            unsafe {
                let mut info: CONSOLE_SCREEN_BUFFER_INFO = core::mem::zeroed();
                if GetConsoleScreenBufferInfo(self.h_out, &mut info) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let cols = (info.srWindow.Right - info.srWindow.Left + 1).max(1) as u16;
                let rows = (info.srWindow.Bottom - info.srWindow.Top + 1).max(1) as u16;
                Ok(TerminalSize {
                    cols,
                    rows,
                    pixel_width: 0,
                    pixel_height: 0,
                })
            }
        }

        /// Polls console input for up to `timeout_ms` milliseconds and reads available bytes into `buf`.
        pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
            let wait_ms = if timeout_ms < 0 { 50 } else { timeout_ms as u32 };
            // SAFETY: Wait + ReadFile on console input handle.
            unsafe {
                if WaitForSingleObject(self.h_in, wait_ms) != WAIT_OBJECT_0 {
                    return Ok(0);
                }
                let mut read = 0u32;
                if ReadFile(
                    self.h_in,
                    buf.as_mut_ptr(),
                    buf.len().min(u32::MAX as usize) as u32,
                    &mut read,
                    core::ptr::null_mut(),
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(read as usize)
            }
        }

        /// Writes all bytes to stdout and flushes.
        pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            let mut out = io::stdout().lock();
            out.write_all(bytes)?;
            out.flush()
        }
    }

    impl Drop for TtyDriver {
        fn drop(&mut self) {
            restore_terminal_global();
        }
    }
}

pub use platform::TtyDriver;
