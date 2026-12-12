//! Unix async-signal-safe wake-pipe signal handlers, `ChildWaitSignalGuard`, and `SIGTSTP`
//! suspend/resume helpers.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use super::super::{SIG_EXIT, SIG_RESIZE, SUSPEND_REQUESTED};

struct SavedSigactions {
    sigint: libc::sigaction,
    sigterm: libc::sigaction,
    sighup: libc::sigaction,
    sigwinch: libc::sigaction,
    sigtstp: libc::sigaction,
}

static SAVED_SIGACTIONS: Mutex<Option<SavedSigactions>> = Mutex::new(None);
pub(in super::super) static WAKE_PIPE_TX: AtomicI32 = AtomicI32::new(-1);

#[inline]
pub(in super::super) unsafe fn errno_ptr() -> *mut libc::c_int {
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

pub(in super::super) extern "C" fn handle_exit_signal(_sig: libc::c_int) {
    SIG_EXIT.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

pub(in super::super) extern "C" fn handle_winch_signal(_sig: libc::c_int) {
    SIG_RESIZE.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

pub(in super::super) extern "C" fn handle_tstp_signal(_sig: libc::c_int) {
    SUSPEND_REQUESTED.store(true, Ordering::Release);
    // SAFETY: `signal_wake_pipe` performs only async-signal-safe operations.
    unsafe { signal_wake_pipe() };
}

/// Temporarily restores `SIGTSTP` to `SIG_DFL` and unblocks it in the thread signal mask, raises
/// `SIGTSTP` to stop the process until resumed by `SIGCONT`, and restores the prior `sigaction`
/// and signal mask upon return. No-op when `SIGTSTP` is ignored (`SIG_IGN`).
///
/// Callers must call [`super::TtyDriver::park`] before invoking this function and
/// [`super::TtyDriver::unpark`] after it returns.
pub fn suspend_process_via_sigtstp() {
    // SAFETY: inspects current `SIGTSTP` disposition (leaving `SIG_IGN` untouched), temporarily
    // sets `SIG_DFL` and unblocks `SIGTSTP` so `raise(SIGTSTP)` stops the process until `SIGCONT`,
    // then restores the previous signal mask and `sigaction` on resume.
    unsafe {
        let mut prev_act: libc::sigaction = core::mem::zeroed();
        if libc::sigaction(libc::SIGTSTP, core::ptr::null(), &mut prev_act) != 0
            || prev_act.sa_sigaction == libc::SIG_IGN
        {
            SUSPEND_REQUESTED.store(false, Ordering::Release);
            return;
        }

        let mut dfl: libc::sigaction = core::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut dfl.sa_mask);
        dfl.sa_flags = 0;
        libc::sigaction(libc::SIGTSTP, &dfl, &mut prev_act);

        let mut tstp_set: libc::sigset_t = core::mem::zeroed();
        let mut prev_mask: libc::sigset_t = core::mem::zeroed();
        libc::sigemptyset(&mut tstp_set);
        libc::sigaddset(&mut tstp_set, libc::SIGTSTP);
        let mask_changed =
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &tstp_set, &mut prev_mask) == 0;

        libc::raise(libc::SIGTSTP);

        if mask_changed {
            libc::pthread_sigmask(libc::SIG_SETMASK, &prev_mask, core::ptr::null_mut());
        }
        SUSPEND_REQUESTED.store(false, Ordering::Release);
        libc::sigaction(libc::SIGTSTP, &prev_act, core::ptr::null_mut());
    }
}

pub(in super::super) struct ChildWaitSignalGuard {
    prev_int: libc::sigaction,
    prev_quit: libc::sigaction,
    prev_tstp: libc::sigaction,
    tstp_changed: bool,
}

impl ChildWaitSignalGuard {
    pub(in super::super) fn install() -> Self {
        // SAFETY: temporarily ignoring `SIGINT`/`SIGQUIT` and resetting non-ignored `SIGTSTP` to
        // `SIG_DFL` in the parent only while waiting for an already-spawned foreground child
        // process, preserving prior dispositions for drop.
        unsafe {
            let mut ign: libc::sigaction = core::mem::zeroed();
            ign.sa_sigaction = libc::SIG_IGN;
            libc::sigemptyset(&mut ign.sa_mask);
            ign.sa_flags = 0;

            let mut prev_int: libc::sigaction = core::mem::zeroed();
            let mut prev_quit: libc::sigaction = core::mem::zeroed();
            libc::sigaction(libc::SIGINT, &ign, &mut prev_int);
            libc::sigaction(libc::SIGQUIT, &ign, &mut prev_quit);

            let mut prev_tstp: libc::sigaction = core::mem::zeroed();
            let tstp_changed =
                libc::sigaction(libc::SIGTSTP, core::ptr::null(), &mut prev_tstp) == 0
                    && prev_tstp.sa_sigaction != libc::SIG_IGN;
            if tstp_changed {
                let mut dfl: libc::sigaction = core::mem::zeroed();
                dfl.sa_sigaction = libc::SIG_DFL;
                libc::sigemptyset(&mut dfl.sa_mask);
                dfl.sa_flags = 0;
                libc::sigaction(libc::SIGTSTP, &dfl, &mut prev_tstp);
            }
            Self {
                prev_int,
                prev_quit,
                prev_tstp,
                tstp_changed,
            }
        }
    }
}

impl Drop for ChildWaitSignalGuard {
    fn drop(&mut self) {
        // SAFETY: restoring previously captured `SIGINT`, `SIGQUIT`, and `SIGTSTP` actions before
        // `unpark()`.
        unsafe {
            libc::sigaction(libc::SIGINT, &self.prev_int, core::ptr::null_mut());
            libc::sigaction(libc::SIGQUIT, &self.prev_quit, core::ptr::null_mut());
            if self.tstp_changed {
                libc::sigaction(libc::SIGTSTP, &self.prev_tstp, core::ptr::null_mut());
            }
        }
    }
}

pub(in super::super) fn install_signal_handlers() {
    // SAFETY: `sigaction` installs trivial async-signal-safe atomic-store handlers with
    // `SA_RESTART = 0` so blocking `poll()` wakes immediately on
    // SIGINT/SIGTERM/SIGHUP/SIGWINCH/SIGTSTP, saving prior handlers so `restore_terminal_global`
    // restores them cleanly on exit. Inherited `SIG_IGN` on `SIGTSTP` is preserved.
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

        let mut prev_tstp: libc::sigaction = core::mem::zeroed();
        if libc::sigaction(libc::SIGTSTP, core::ptr::null(), &mut prev_tstp) == 0
            && prev_tstp.sa_sigaction != libc::SIG_IGN
        {
            let mut tstp_act: libc::sigaction = core::mem::zeroed();
            tstp_act.sa_sigaction = handle_tstp_signal as *const () as usize;
            libc::sigemptyset(&mut tstp_act.sa_mask);
            tstp_act.sa_flags = 0;
            libc::sigaction(libc::SIGTSTP, &tstp_act, &mut prev_tstp);
        }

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

pub(in super::super) fn restore_signal_handlers() {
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
