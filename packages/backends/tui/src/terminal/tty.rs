//! Cross-platform TTY driver (`rustix` termios on Unix, `windows-sys` console VT mode on Windows)
//! with RAII terminal restoration, `Once`-guarded panic-hook cleanup, async-signal-safe raw restore,
//! and `SIGINT`/`SIGTERM`/`SIGWINCH` flags.

use std::io;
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

static SIG_EXIT: AtomicBool = AtomicBool::new(false);
static SIG_RESIZE: AtomicBool = AtomicBool::new(false);
static KITTY_KB_ACTIVE: AtomicBool = AtomicBool::new(false);
static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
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
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
    use std::sync::{Arc, Mutex};

    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::stdio::{stdin, stdout};
    use rustix::termios::{self, OptionalActions, Termios};

    /// Thread-safe handle that wakes a blocked [`TtyDriver::read_input`] call immediately.
    #[derive(Clone)]
    pub struct TtyWakeHandle {
        write_fd: Arc<OwnedFd>,
    }

    impl TtyWakeHandle {
        /// Signals the TTY poll loop to wake up immediately (non-blocking, coalesced).
        pub fn wake(&self) {
            let b = 1u8;
            // SAFETY: non-blocking 1-byte write to valid owned pipe fd; ignores EAGAIN/EINTR.
            unsafe {
                let _ = libc::write(
                    self.write_fd.as_raw_fd(),
                    (&b as *const u8).cast::<libc::c_void>(),
                    1,
                );
            }
        }
    }

    fn create_wake_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [0i32; 2];
        // SAFETY: `pipe` writes two new file descriptors into `fds`.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        for fd in fds {
            // SAFETY: setting `O_NONBLOCK` and `FD_CLOEXEC` on newly created pipe fds.
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
                let fd_flags = libc::fcntl(fd, libc::F_GETFD);
                if fd_flags >= 0 {
                    let _ = libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
                }
            }
        }
        // SAFETY: `fds[0]` and `fds[1]` are freshly created owned file descriptors.
        Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
    }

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
            libc::sigaction(libc::SIGHUP, &exit_act, core::ptr::null_mut());

            let mut winch_act: libc::sigaction = core::mem::zeroed();
            winch_act.sa_sigaction = handle_winch_signal as *const () as usize;
            libc::sigemptyset(&mut winch_act.sa_mask);
            winch_act.sa_flags = 0;
            libc::sigaction(libc::SIGWINCH, &winch_act, core::ptr::null_mut());
        }
    }

    /// Writes `bytes` directly to `STDOUT_FILENO` via `libc::write` (no `io::stdout().lock()`,
    /// safe to run inside a panic hook even if stdout's Rust mutex is held).
    fn write_all_raw_stdout(mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // SAFETY: `bytes.as_ptr()` is valid for `bytes.len()` bytes.
            let n = unsafe {
                libc::write(
                    libc::STDOUT_FILENO,
                    bytes.as_ptr().cast::<libc::c_void>(),
                    bytes.len(),
                )
            };
            if n > 0 {
                bytes = &bytes[n as usize..];
            } else if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            } else {
                break;
            }
        }
    }

    fn install_panic_hook_once() {
        PANIC_HOOK_ONCE.call_once(|| {
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal_global();
                prev_hook(info);
            }));
        });
    }

    pub fn restore_terminal_global() {
        if !GUARD_ACTIVE.swap(false, Ordering::AcqRel) {
            return;
        }
        if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
            write_all_raw_stdout(KITTY_KB_POP);
        }
        write_all_raw_stdout(LEAVE_TUI_MODES);

        if let Ok(mut guard) = SAVED_TERMIOS.lock()
            && let Some(orig) = guard.take()
        {
            let _ = termios::tcsetattr(stdin(), OptionalActions::Now, &orig);
        }
    }

    /// RAII Unix TTY driver managing raw mode, alt screen, signal flags, and panic restore.
    pub struct TtyDriver {
        wake_rx: OwnedFd,
        wake_tx: Arc<OwnedFd>,
    }

    impl TtyDriver {
        /// Enters raw mode + alternate screen and installs signal handlers and a one-shot panic hook.
        pub fn enter() -> io::Result<Self> {
            SIG_EXIT.store(false, Ordering::Relaxed);
            SIG_RESIZE.store(false, Ordering::Relaxed);

            let (wake_rx, wake_tx) = create_wake_pipe()?;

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

            install_panic_hook_once();
            install_signal_handlers();

            let write_res = {
                let mut out = io::stdout().lock();
                out.write_all(ENTER_TUI_MODES).and_then(|()| out.flush())
            };
            if let Err(e) = write_res {
                restore_terminal_global();
                return Err(e);
            }

            Ok(Self {
                wake_rx,
                wake_tx: Arc::new(wake_tx),
            })
        }

        /// Returns a cloneable [`TtyWakeHandle`] that interrupts [`Self::read_input`] immediately.
        pub fn wake_handle(&self) -> TtyWakeHandle {
            TtyWakeHandle {
                write_fd: Arc::clone(&self.wake_tx),
            }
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
        /// Distinguishes timeouts/interruptions from PTY hangup/EOF (`TtyRead::Eof`).
        pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<TtyRead> {
            if buf.is_empty() {
                return Ok(TtyRead::Timeout);
            }
            let fd: BorrowedFd<'_> = stdin();
            let wake_fd = self.wake_rx.as_fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&wake_fd, PollFlags::IN),
            ];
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
                Ok(0) => Ok(TtyRead::Timeout),
                Ok(_) => {
                    if fds[1].revents().contains(PollFlags::IN) {
                        let mut drain = [0u8; 64];
                        // SAFETY: draining non-blocking wake pipe bytes into stack buffer.
                        unsafe {
                            let _ = libc::read(
                                self.wake_rx.as_raw_fd(),
                                drain.as_mut_ptr().cast::<libc::c_void>(),
                                drain.len(),
                            );
                        }
                    }
                    let revents = fds[0].revents();
                    if !revents.contains(PollFlags::IN) {
                        if revents.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
                            return Ok(TtyRead::Eof);
                        }
                        return Ok(TtyRead::Timeout);
                    }
                    // SAFETY: `libc::read` on stdin fd 0 writes at most `buf.len()` bytes into `buf`.
                    let n = unsafe {
                        libc::read(
                            libc::STDIN_FILENO,
                            buf.as_mut_ptr().cast::<libc::c_void>(),
                            buf.len(),
                        )
                    };
                    if n == 0 {
                        return Ok(TtyRead::Eof);
                    }
                    if n < 0 {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted
                            || err.kind() == io::ErrorKind::WouldBlock
                        {
                            return Ok(TtyRead::Timeout);
                        }
                        return Err(err);
                    }
                    Ok(TtyRead::Bytes(n as usize))
                }
                Err(e) if e == rustix::io::Errno::INTR => Ok(TtyRead::Timeout),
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
    use std::sync::{Arc, Mutex};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_INVALID_HANDLE, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, PeekConsoleInputW,
        ReadConsoleInputW, SetConsoleCtrlHandler, SetConsoleMode, CONSOLE_SCREEN_BUFFER_INFO,
        CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS,
        ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_QUICK_EDIT_MODE,
        ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT,
        INPUT_RECORD, KEY_EVENT, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, WINDOW_BUFFER_SIZE_EVENT,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, SetEvent, WaitForMultipleObjects,
    };

    struct OwnedEventHandle(HANDLE);
    // SAFETY: Win32 Event handles are safe to signal (`SetEvent`) across threads.
    unsafe impl Send for OwnedEventHandle {}
    // SAFETY: Win32 Event handles are safe to share across threads.
    unsafe impl Sync for OwnedEventHandle {}

    impl Drop for OwnedEventHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: closes owned Win32 Event handle once.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    /// Thread-safe handle that wakes a blocked [`TtyDriver::read_input`] call immediately.
    #[derive(Clone)]
    pub struct TtyWakeHandle {
        event: Arc<OwnedEventHandle>,
    }

    impl TtyWakeHandle {
        /// Signals the TTY wait loop to wake up immediately.
        pub fn wake(&self) {
            // SAFETY: `self.event.0` is a valid owned Win32 Event handle.
            unsafe {
                let _ = SetEvent(self.event.0);
            }
        }
    }

    static SAVED_MODES: Mutex<Option<(u32, u32)>> = Mutex::new(None);

    unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
        if matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
            SIG_EXIT.store(true, Ordering::Relaxed);
            return 1;
        }
        0
    }

    fn install_panic_hook_once() {
        PANIC_HOOK_ONCE.call_once(|| {
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal_global();
                prev_hook(info);
            }));
        });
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

        // SAFETY: Unregistering our ctrl handler and restoring previously captured console modes.
        unsafe {
            SetConsoleCtrlHandler(Some(ctrl_handler), 0);
            if let Ok(mut guard) = SAVED_MODES.lock()
                && let Some((in_mode, out_mode)) = guard.take()
            {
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
        wake_event: Arc<OwnedEventHandle>,
        pending_high_surrogate: Option<u16>,
    }

    impl TtyDriver {
        /// Enters raw VT console mode (disabling QuickEdit, enabling `ENABLE_WINDOW_INPUT` and VT
        /// input/output) + alternate screen, installing a ctrl handler and one-shot panic hook.
        pub fn enter() -> io::Result<Self> {
            SIG_EXIT.store(false, Ordering::Relaxed);
            SIG_RESIZE.store(false, Ordering::Relaxed);

            // SAFETY: Creates an auto-reset unnamed Win32 event for loop wakeups.
            let wake_raw = unsafe { CreateEventW(core::ptr::null(), 0, 0, core::ptr::null()) };
            if wake_raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let wake_event = Arc::new(OwnedEventHandle(wake_raw));

            // SAFETY: Standard Win32 console mode setup for raw VT I/O with rollback on partial failure.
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
                    & !(ENABLE_ECHO_INPUT
                        | ENABLE_LINE_INPUT
                        | ENABLE_PROCESSED_INPUT
                        | ENABLE_QUICK_EDIT_MODE))
                    | ENABLE_EXTENDED_FLAGS
                    | ENABLE_WINDOW_INPUT
                    | ENABLE_VIRTUAL_TERMINAL_INPUT;
                let raw_out =
                    orig_out | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
                if SetConsoleMode(h_in, raw_in) == 0 {
                    return Err(io::Error::last_os_error());
                }
                if SetConsoleMode(h_out, raw_out) == 0 {
                    let err = io::Error::last_os_error();
                    SetConsoleMode(h_in, orig_in);
                    return Err(err);
                }
                SetConsoleCtrlHandler(Some(ctrl_handler), 1);
                (h_in, h_out, orig_in, orig_out)
            };

            if let Ok(mut guard) = SAVED_MODES.lock() {
                *guard = Some((orig_in, orig_out));
            }
            GUARD_ACTIVE.store(true, Ordering::Release);

            install_panic_hook_once();

            let write_res = {
                let mut out = io::stdout().lock();
                out.write_all(ENTER_TUI_MODES).and_then(|()| out.flush())
            };
            if let Err(e) = write_res {
                restore_terminal_global();
                return Err(e);
            }

            Ok(Self {
                h_in,
                h_out,
                wake_event,
                pending_high_surrogate: None,
            })
        }

        /// Returns a cloneable [`TtyWakeHandle`] that interrupts [`Self::read_input`] immediately.
        pub fn wake_handle(&self) -> TtyWakeHandle {
            TtyWakeHandle {
                event: Arc::clone(&self.wake_event),
            }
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

        /// Polls console input for up to `timeout_ms` milliseconds, draining `INPUT_RECORD`s via
        /// `PeekConsoleInputW`/`ReadConsoleInputW` (handling `WINDOW_BUFFER_SIZE_EVENT` ->
        /// `SIG_RESIZE` and UTF-16 `KEY_EVENT` bytes without ever blocking on non-key records).
        pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<TtyRead> {
            if buf.is_empty() {
                return Ok(TtyRead::Timeout);
            }
            let wait_ms = if timeout_ms < 0 { 50 } else { timeout_ms as u32 };
            // SAFETY: Win32 console wait + non-blocking Peek/ReadConsoleInputW (with ReadFile fallback for pipes).
            unsafe {
                let handles = [self.h_in, self.wake_event.0];
                if WaitForMultipleObjects(2, handles.as_ptr(), 0, wait_ms) != WAIT_OBJECT_0 {
                    return Ok(TtyRead::Timeout);
                }

                let mut records: [INPUT_RECORD; 64] = core::mem::zeroed();
                let mut avail = 0u32;
                if PeekConsoleInputW(self.h_in, records.as_mut_ptr(), records.len() as u32, &mut avail) == 0 {
                    let err = io::Error::last_os_error();
                    let raw = err.raw_os_error().unwrap_or(0) as u32;
                    if raw == ERROR_BROKEN_PIPE {
                        return Ok(TtyRead::Eof);
                    }
                    if raw == ERROR_INVALID_HANDLE {
                        // Pipe/redirected stdin fallback.
                        let mut read = 0u32;
                        if ReadFile(
                            self.h_in,
                            buf.as_mut_ptr(),
                            buf.len().min(u32::MAX as usize) as u32,
                            &mut read,
                            core::ptr::null_mut(),
                        ) == 0
                        {
                            let rerr = io::Error::last_os_error();
                            if rerr.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                                return Ok(TtyRead::Eof);
                            }
                            return Err(rerr);
                        }
                        return Ok(if read == 0 {
                            TtyRead::Eof
                        } else {
                            TtyRead::Bytes(read as usize)
                        });
                    }
                    return Err(err);
                }
                if avail == 0 {
                    return Ok(TtyRead::Timeout);
                }

                // Consume only as many records as fit in `buf` (each UTF-16 key yields <= 4 UTF-8 bytes).
                let max_recs = avail.min(records.len() as u32).min((buf.len() / 4).max(1) as u32);
                let mut count = 0u32;
                if ReadConsoleInputW(self.h_in, records.as_mut_ptr(), max_recs, &mut count) == 0 {
                    return Err(io::Error::last_os_error());
                }

                let mut written = 0usize;
                for rec in &records[..count as usize] {
                    match u32::from(rec.EventType) {
                        WINDOW_BUFFER_SIZE_EVENT => {
                            SIG_RESIZE.store(true, Ordering::Release);
                        }
                        KEY_EVENT => {
                            let ke = rec.Event.KeyEvent;
                            if ke.bKeyDown == 0 {
                                continue;
                            }
                            let code_unit = ke.uChar.UnicodeChar;
                            if code_unit == 0 {
                                continue;
                            }
                            let repeat = usize::from(ke.wRepeatCount.max(1));
                            let ch = if (0xD800..=0xDBFF).contains(&code_unit) {
                                self.pending_high_surrogate = Some(code_unit);
                                continue;
                            } else if (0xDC00..=0xDFFF).contains(&code_unit) {
                                if let Some(hi) = self.pending_high_surrogate.take() {
                                    let combined = 0x10000
                                        + ((u32::from(hi - 0xD800) << 10)
                                            | u32::from(code_unit - 0xDC00));
                                    char::from_u32(combined)
                                } else {
                                    None
                                }
                            } else {
                                self.pending_high_surrogate = None;
                                char::from_u32(u32::from(code_unit))
                            };
                            if let Some(c) = ch {
                                let mut tmp = [0u8; 4];
                                let encoded = c.encode_utf8(&mut tmp).as_bytes();
                                for _ in 0..repeat {
                                    if written + encoded.len() > buf.len() {
                                        break;
                                    }
                                    buf[written..written + encoded.len()].copy_from_slice(encoded);
                                    written += encoded.len();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if written > 0 {
                    Ok(TtyRead::Bytes(written))
                } else {
                    Ok(TtyRead::Timeout)
                }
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

pub use platform::{TtyDriver, TtyWakeHandle};
