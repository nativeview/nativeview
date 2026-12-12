//! Unix TTY driver (`rustix` termios + poll + wake pipe) with RAII mode/signal restoration.

use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::stdio::{stdin, stdout};
use rustix::termios::{self, OptionalActions, Termios};

use super::{
    install_panic_hook_once, QueryTracker, TerminalSize, TtyRead, ALT_SCREEN_ACTIVE,
    ENTER_TUI_MODES, ENTER_TUI_MODES_NO_ALT, GUARD_ACTIVE, KITTY_KB_ACTIVE, KITTY_KB_POP,
    LEAVE_TUI_MODES, LEAVE_TUI_MODES_NO_ALT, SIG_EXIT, SIG_RESIZE, SUSPEND_REQUESTED,
};

/// Thread-safe handle that wakes a blocked [`TtyDriver::read_input`] call immediately.
#[derive(Clone)]
pub struct TtyWakeHandle {
    write_fd: BorrowedFd<'static>,
}

impl TtyWakeHandle {
    /// Signals the TTY poll loop to wake up immediately (non-blocking, coalesced).
    pub fn wake(&self) {
        let b = 1u8;
        // SAFETY: non-blocking 1-byte write to process-immortal pipe fd; ignores EAGAIN/EINTR.
        unsafe {
            let _ = libc::write(
                self.write_fd.as_raw_fd(),
                (&b as *const u8).cast::<libc::c_void>(),
                1,
            );
        }
    }
}

/// Process-immortal wake pipe initialized once and never closed so an in-flight signal handler
/// that already loaded `WAKE_PIPE_TX` can never write to a closed or reused file descriptor.
pub(super) struct ImmortalWakePipe {
    pub(super) rx: OwnedFd,
    pub(super) tx: OwnedFd,
}

static IMMORTAL_WAKE_PIPE: OnceLock<ImmortalWakePipe> = OnceLock::new();

pub(super) fn immortal_wake_pipe() -> io::Result<&'static ImmortalWakePipe> {
    if let Some(pipe) = IMMORTAL_WAKE_PIPE.get() {
        return Ok(pipe);
    }
    static INIT_LOCK: Mutex<()> = Mutex::new(());
    let _guard = INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pipe) = IMMORTAL_WAKE_PIPE.get() {
        return Ok(pipe);
    }
    let (rx, tx) = create_wake_pipe()?;
    let _ = IMMORTAL_WAKE_PIPE.set(ImmortalWakePipe { rx, tx });
    Ok(IMMORTAL_WAKE_PIPE.get().expect("immortal wake pipe initialized"))
}

fn drain_wake_pipe(wake_rx: BorrowedFd<'_>) {
    let mut drain = [0u8; 64];
    loop {
        // SAFETY: draining non-blocking wake pipe bytes into stack buffer until EAGAIN.
        let n = unsafe {
            libc::read(
                wake_rx.as_raw_fd(),
                drain.as_mut_ptr().cast::<libc::c_void>(),
                drain.len(),
            )
        };
        if n > 0 {
            continue;
        }
        if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        break;
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly",
    target_os = "solaris",
    target_os = "illumos",
))]
pub(super) fn create_wake_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    use rustix::pipe::{pipe_with, PipeFlags};

    pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)
        .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly",
    target_os = "solaris",
    target_os = "illumos",
)))]
pub(super) fn create_wake_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (rx, tx) = rustix::pipe::pipe()
        .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;
    for fd in [rx.as_raw_fd(), tx.as_raw_fd()] {
        // SAFETY: setting `O_NONBLOCK` and `FD_CLOEXEC` on freshly created owned pipe fds.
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
    Ok((rx, tx))
}

struct SavedSigactions {
    sigint: libc::sigaction,
    sigterm: libc::sigaction,
    sighup: libc::sigaction,
    sigwinch: libc::sigaction,
    sigtstp: libc::sigaction,
}

static SAVED_TERMIOS: Mutex<Option<Termios>> = Mutex::new(None);
static SAVED_SIGACTIONS: Mutex<Option<SavedSigactions>> = Mutex::new(None);
pub(super) static WAKE_PIPE_TX: AtomicI32 = AtomicI32::new(-1);

#[inline]
pub(super) unsafe fn errno_ptr() -> *mut libc::c_int {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "freebsd",
        target_os = "dragonfly",
    ))]
    {
        // SAFETY: platform TLS `errno` pointer accessor.
        unsafe { libc::__error() }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // SAFETY: platform TLS `errno` pointer accessor.
        unsafe { libc::__errno_location() }
    }
    #[cfg(any(target_os = "openbsd", target_os = "netbsd"))]
    {
        // SAFETY: platform TLS `errno` pointer accessor.
        unsafe { libc::__errno() }
    }
    #[cfg(any(target_os = "solaris", target_os = "illumos"))]
    {
        // SAFETY: platform TLS `errno` pointer accessor.
        unsafe { libc::___errno() }
    }
}

/// Async-signal-safe 1-byte write to the active wake pipe, preserving thread-local `errno`.
#[inline]
unsafe fn signal_wake_pipe() {
    let fd = WAKE_PIPE_TX.load(Ordering::Acquire);
    if fd >= 0 {
        // SAFETY: reading/writing TLS `errno` and issuing non-blocking `libc::write` (1 byte)
        // are async-signal-safe per POSIX.1-2008.
        unsafe {
            let err_p = errno_ptr();
            let saved_errno = *err_p;
            let b = 1u8;
            let _ = libc::write(fd, (&b as *const u8).cast::<libc::c_void>(), 1);
            *err_p = saved_errno;
        }
    }
}

pub(super) extern "C" fn handle_exit_signal(_sig: libc::c_int) {
    SIG_EXIT.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

pub(super) extern "C" fn handle_winch_signal(_sig: libc::c_int) {
    SIG_RESIZE.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

pub(super) extern "C" fn handle_tstp_signal(_sig: libc::c_int) {
    SUSPEND_REQUESTED.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

fn install_tstp_handler() -> libc::sigaction {
    // SAFETY: installing trivial async-signal-safe `SIGTSTP` handler with `SA_RESTART = 0`.
    unsafe {
        let mut tstp_act: libc::sigaction = core::mem::zeroed();
        tstp_act.sa_sigaction = handle_tstp_signal as *const () as usize;
        libc::sigemptyset(&mut tstp_act.sa_mask);
        tstp_act.sa_flags = 0;
        let mut prev_tstp: libc::sigaction = core::mem::zeroed();
        libc::sigaction(libc::SIGTSTP, &tstp_act, &mut prev_tstp);
        prev_tstp
    }
}

/// Temporarily restores `SIGTSTP` to `SIG_DFL`, raises `SIGTSTP` to stop the process until
/// resumed by `SIGCONT`, and reinstalls the async-signal-safe `SIGTSTP` handler upon return.
///
/// Callers must call [`TtyDriver::park`] before invoking this function and [`TtyDriver::unpark`]
/// after it returns.
pub fn suspend_process_via_sigtstp() {
    // SAFETY: restores default `SIGTSTP` disposition, raises `SIGTSTP` (kernel stops this process
    // until `SIGCONT`), and reinstalls our async-signal-safe `SIGTSTP` handler on resume.
    unsafe {
        let mut dfl: libc::sigaction = core::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut dfl.sa_mask);
        dfl.sa_flags = 0;
        libc::sigaction(libc::SIGTSTP, &dfl, core::ptr::null_mut());
        libc::raise(libc::SIGTSTP);
    }
    SUSPEND_REQUESTED.store(false, Ordering::Release);
    let _ = install_tstp_handler();
}

fn tcsetattr_retry(
    fd: impl AsFd,
    actions: OptionalActions,
    termios: &Termios,
) -> io::Result<()> {
    loop {
        match termios::tcsetattr(&fd, actions, termios) {
            Ok(()) => return Ok(()),
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(io::Error::from_raw_os_error(e.raw_os_error())),
        }
    }
}

pub(super) struct ChildWaitSignalGuard {
    prev_int: libc::sigaction,
    prev_quit: libc::sigaction,
}

impl ChildWaitSignalGuard {
    pub(super) fn install() -> Self {
        // SAFETY: temporarily ignoring `SIGINT` and `SIGQUIT` in the parent only while waiting for
        // an already-spawned foreground child process, preserving prior dispositions for drop.
        unsafe {
            let mut ign: libc::sigaction = core::mem::zeroed();
            ign.sa_sigaction = libc::SIG_IGN;
            libc::sigemptyset(&mut ign.sa_mask);
            ign.sa_flags = 0;

            let mut prev_int: libc::sigaction = core::mem::zeroed();
            let mut prev_quit: libc::sigaction = core::mem::zeroed();
            libc::sigaction(libc::SIGINT, &ign, &mut prev_int);
            libc::sigaction(libc::SIGQUIT, &ign, &mut prev_quit);
            Self {
                prev_int,
                prev_quit,
            }
        }
    }
}

impl Drop for ChildWaitSignalGuard {
    fn drop(&mut self) {
        // SAFETY: restoring previously captured `SIGINT` and `SIGQUIT` actions before `unpark()`.
        unsafe {
            libc::sigaction(libc::SIGINT, &self.prev_int, core::ptr::null_mut());
            libc::sigaction(libc::SIGQUIT, &self.prev_quit, core::ptr::null_mut());
        }
    }
}

fn install_signal_handlers() {
    // SAFETY: `sigaction` installs trivial async-signal-safe atomic-store handlers with
    // `SA_RESTART = 0` so blocking `poll()` wakes immediately on
    // SIGINT/SIGTERM/SIGHUP/SIGWINCH/SIGTSTP, saving prior handlers so `restore_terminal_global`
    // restores them cleanly on exit.
    let saved = unsafe {
        let mut exit_act: libc::sigaction = core::mem::zeroed();
        exit_act.sa_sigaction = handle_exit_signal as *const () as usize;
        libc::sigemptyset(&mut exit_act.sa_mask);
        exit_act.sa_flags = 0;

        let mut prev_int: libc::sigaction = core::mem::zeroed();
        let mut prev_term: libc::sigaction = core::mem::zeroed();
        let mut prev_hup: libc::sigaction = core::mem::zeroed();
        libc::sigaction(libc::SIGINT, &exit_act, &mut prev_int);
        libc::sigaction(libc::SIGTERM, &exit_act, &mut prev_term);
        libc::sigaction(libc::SIGHUP, &exit_act, &mut prev_hup);

        let mut winch_act: libc::sigaction = core::mem::zeroed();
        winch_act.sa_sigaction = handle_winch_signal as *const () as usize;
        libc::sigemptyset(&mut winch_act.sa_mask);
        winch_act.sa_flags = 0;
        let mut prev_winch: libc::sigaction = core::mem::zeroed();
        libc::sigaction(libc::SIGWINCH, &winch_act, &mut prev_winch);

        let prev_tstp = install_tstp_handler();

        SavedSigactions {
            sigint: prev_int,
            sigterm: prev_term,
            sighup: prev_hup,
            sigwinch: prev_winch,
            sigtstp: prev_tstp,
        }
    };
    let mut guard = SAVED_SIGACTIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(saved);
}

fn restore_signal_handlers() {
    let prev = SAVED_SIGACTIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(saved) = prev {
        // SAFETY: restoring previously captured `libc::sigaction` structs for each signal.
        unsafe {
            libc::sigaction(libc::SIGINT, &saved.sigint, core::ptr::null_mut());
            libc::sigaction(libc::SIGTERM, &saved.sigterm, core::ptr::null_mut());
            libc::sigaction(libc::SIGHUP, &saved.sighup, core::ptr::null_mut());
            libc::sigaction(libc::SIGWINCH, &saved.sigwinch, core::ptr::null_mut());
            libc::sigaction(libc::SIGTSTP, &saved.sigtstp, core::ptr::null_mut());
        }
    }
}

/// Writes `bytes` directly to `STDOUT_FILENO` via `libc::write` (no `io::stdout().lock()`,
/// safe to run inside a panic hook even if stdout's Rust mutex is held, retrying on `EINTR`
/// and non-blocking `EAGAIN`/`EWOULDBLOCK`).
fn write_all_raw_stdout(mut bytes: &[u8]) {
    let mut would_block_retries = 0u8;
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
            would_block_retries = 0;
        } else if n < 0 {
            let err = io::Error::last_os_error();
            match err.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock if would_block_retries < 20 => {
                    would_block_retries += 1;
                    let mut pfd = libc::pollfd {
                        fd: libc::STDOUT_FILENO,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: polling stdout fd for writability with a bounded 25 ms wait.
                    let pr = unsafe { libc::poll(&mut pfd, 1, 25) };
                    if pr < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                        break;
                    }
                    if pr == 0 || (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0
                    {
                        break;
                    }
                    continue;
                }
                _ => break,
            }
        } else {
            break;
        }
    }
}

pub(super) fn restore_terminal_global() {
    if !GUARD_ACTIVE.swap(false, Ordering::AcqRel) {
        return;
    }
    if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
        write_all_raw_stdout(KITTY_KB_POP);
    }
    let leave_seq = if ALT_SCREEN_ACTIVE.swap(false, Ordering::AcqRel) {
        LEAVE_TUI_MODES
    } else {
        LEAVE_TUI_MODES_NO_ALT
    };
    write_all_raw_stdout(leave_seq);

    restore_signal_handlers();
    WAKE_PIPE_TX.store(-1, Ordering::Release);

    let mut guard = SAVED_TERMIOS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(orig) = guard.take() {
        let _ = tcsetattr_retry(stdin(), OptionalActions::Now, &orig);
    }
}

/// RAII Unix TTY driver managing raw mode, alt screen, signal flags, and panic restore.
pub struct TtyDriver {
    wake_rx: BorrowedFd<'static>,
    wake_tx: BorrowedFd<'static>,
    pub(super) alt_screen: bool,
    pub(super) parked: bool,
    pub(super) queries: QueryTracker,
}

impl TtyDriver {
    /// Enters raw mode + alternate screen and installs signal handlers and a one-shot panic hook.
    pub fn enter() -> io::Result<Self> {
        Self::enter_with_mode(true)
    }

    /// Enters raw mode in either alternate screen (`alt_screen == true`) or inline scrollback
    /// mode (`alt_screen == false`, no `\x1b[?1049h`, SGR mouse reporting disabled), installing
    /// signal handlers and a one-shot panic hook.
    pub fn enter_with_mode(alt_screen: bool) -> io::Result<Self> {
        SIG_EXIT.store(false, Ordering::Relaxed);
        SIG_RESIZE.store(false, Ordering::Relaxed);
        SUSPEND_REQUESTED.store(false, Ordering::Relaxed);

        let pipe = immortal_wake_pipe()?;
        let wake_rx = pipe.rx.as_fd();
        let wake_tx = pipe.tx.as_fd();
        drain_wake_pipe(wake_rx);

        let orig = termios::tcgetattr(stdin())
            .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;
        let mut raw = orig.clone();
        raw.make_raw();

        {
            let mut guard = SAVED_TERMIOS.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(orig);
        }
        if let Err(e) = tcsetattr_retry(stdin(), OptionalActions::Now, &raw) {
            let mut guard = SAVED_TERMIOS.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
            return Err(e);
        }
        ALT_SCREEN_ACTIVE.store(alt_screen, Ordering::Release);
        GUARD_ACTIVE.store(true, Ordering::Release);

        WAKE_PIPE_TX.store(wake_tx.as_raw_fd(), Ordering::Release);
        install_panic_hook_once();
        install_signal_handlers();

        let enter_seq = if alt_screen {
            ENTER_TUI_MODES
        } else {
            ENTER_TUI_MODES_NO_ALT
        };
        let write_res = {
            let mut out = io::stdout().lock();
            out.write_all(enter_seq).and_then(|()| out.flush())
        };
        if let Err(e) = write_res {
            restore_terminal_global();
            return Err(e);
        }

        Ok(Self {
            wake_rx,
            wake_tx,
            alt_screen,
            parked: false,
            queries: QueryTracker::default(),
        })
    }

    pub(super) fn park_platform(&mut self) -> io::Result<()> {
        let orig = SAVED_TERMIOS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| io::Error::other("missing saved termios for TTY park"))?;
        tcsetattr_retry(stdin(), OptionalActions::Now, &orig)
    }

    pub(super) fn unpark_platform(&mut self) -> io::Result<()> {
        let mut raw = SAVED_TERMIOS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| io::Error::other("missing saved termios for TTY unpark"))?;
        raw.make_raw();
        tcsetattr_retry(stdin(), OptionalActions::Now, &raw)
    }

    /// Returns a cloneable [`TtyWakeHandle`] that interrupts [`Self::read_input`] immediately.
    pub fn wake_handle(&self) -> TtyWakeHandle {
        TtyWakeHandle {
            write_fd: self.wake_tx,
        }
    }

    /// Queries current terminal columns, rows, and optional pixel dimensions via `TIOCGWINSZ`,
    /// clamped to plausible terminal bounds.
    pub fn window_size(&self) -> io::Result<TerminalSize> {
        let ws = termios::tcgetwinsize(stdout())
            .or_else(|_| termios::tcgetwinsize(stdin()))
            .map_err(|e| io::Error::from_raw_os_error(e.raw_os_error()))?;
        Ok(TerminalSize {
            cols: ws.ws_col,
            rows: ws.ws_row,
            pixel_width: ws.ws_xpixel,
            pixel_height: ws.ws_ypixel,
        }
        .clamp_plausible())
    }

    /// Polls stdin for up to `timeout_ms` milliseconds (`< 0` waits indefinitely until input,
    /// signal, or [`TtyWakeHandle::wake`]) and reads available bytes into `buf`.
    /// Distinguishes timeouts/interruptions from PTY hangup/EOF (`TtyRead::Eof`).
    pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<TtyRead> {
        read_fd_with_wake(stdin(), self.wake_rx, buf, timeout_ms)
    }

    /// Writes all bytes to stdout and flushes.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(bytes)?;
        out.flush()
    }
}

pub(super) fn read_fd_with_wake(
    in_fd: BorrowedFd<'_>,
    wake_rx: BorrowedFd<'_>,
    buf: &mut [u8],
    timeout_ms: i32,
) -> io::Result<TtyRead> {
    if buf.is_empty() {
        return Ok(TtyRead::Timeout);
    }
    let mut fds = [
        PollFd::new(&in_fd, PollFlags::IN),
        PollFd::new(&wake_rx, PollFlags::IN),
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
                drain_wake_pipe(wake_rx);
            }
            let revents = fds[0].revents();
            if !revents.contains(PollFlags::IN) {
                if revents.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
                    return Ok(TtyRead::Eof);
                }
                return Ok(TtyRead::Timeout);
            }
            // SAFETY: `libc::read` on `in_fd` writes at most `buf.len()` bytes into `buf`.
            let n = unsafe {
                libc::read(
                    in_fd.as_raw_fd(),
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

impl Drop for TtyDriver {
    fn drop(&mut self) {
        // Restores signal handlers and clears `WAKE_PIPE_TX`; the immortal wake pipe stays open
        // for the process lifetime so in-flight signal handlers never write to a closed/reused fd.
        if self.parked {
            ALT_SCREEN_ACTIVE.store(false, Ordering::Release);
            restore_signal_handlers();
            WAKE_PIPE_TX.store(-1, Ordering::Release);
            let _ = SAVED_TERMIOS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
        } else {
            restore_terminal_global();
            WAKE_PIPE_TX.store(-1, Ordering::Release);
        }
    }
}
