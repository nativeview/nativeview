//! Unix `SIGTSTP` signal-disposition, `ChildWaitSignalGuard`, and `pthread_sigmask` tests.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::unix::{
    handle_tstp_signal, install_signal_handlers, restore_signal_handlers, ChildWaitSignalGuard,
};
use super::{suspend_pending, suspend_process_via_sigtstp};

static SIGNAL_TEST_LOCK: Mutex<()> = Mutex::new(());

fn current_sigaction(sig: libc::c_int) -> libc::sigaction {
    // SAFETY: querying current signal disposition with `oldact` only.
    unsafe {
        let mut act: libc::sigaction = core::mem::zeroed();
        assert_eq!(libc::sigaction(sig, core::ptr::null(), &mut act), 0);
        act
    }
}

fn set_sigaction(sig: libc::c_int, handler: usize) -> libc::sigaction {
    // SAFETY: installing a plain handler (`SIG_DFL`, `SIG_IGN`, or `handle_tstp_signal`).
    unsafe {
        let mut act: libc::sigaction = core::mem::zeroed();
        act.sa_sigaction = handler;
        libc::sigemptyset(&mut act.sa_mask);
        act.sa_flags = 0;
        let mut prev: libc::sigaction = core::mem::zeroed();
        assert_eq!(libc::sigaction(sig, &act, &mut prev), 0);
        prev
    }
}

struct RestoreSigGuard {
    sig: libc::c_int,
    prev: libc::sigaction,
}

impl Drop for RestoreSigGuard {
    fn drop(&mut self) {
        // SAFETY: restoring previously captured `sigaction`.
        unsafe {
            let _ = libc::sigaction(self.sig, &self.prev, core::ptr::null_mut());
        }
    }
}

#[test]
fn child_wait_signal_guard_resets_tstp_to_dfl_and_preserves_sig_ign() {
    let _lock = SIGNAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let orig_int = current_sigaction(libc::SIGINT);
    let orig_quit = current_sigaction(libc::SIGQUIT);
    let orig_tstp = current_sigaction(libc::SIGTSTP);
    let _restore_int = RestoreSigGuard {
        sig: libc::SIGINT,
        prev: orig_int,
    };
    let _restore_quit = RestoreSigGuard {
        sig: libc::SIGQUIT,
        prev: orig_quit,
    };
    let _restore_tstp = RestoreSigGuard {
        sig: libc::SIGTSTP,
        prev: orig_tstp,
    };

    // 1. Caught `SIGTSTP` (`handle_tstp_signal`) resets to `SIG_DFL` while waiting and restores on drop.
    let _ = set_sigaction(libc::SIGTSTP, handle_tstp_signal as *const () as usize);
    {
        let _guard = ChildWaitSignalGuard::install();
        assert_eq!(current_sigaction(libc::SIGINT).sa_sigaction, libc::SIG_IGN);
        assert_eq!(current_sigaction(libc::SIGQUIT).sa_sigaction, libc::SIG_IGN);
        assert_eq!(
            current_sigaction(libc::SIGTSTP).sa_sigaction,
            libc::SIG_DFL,
            "ChildWaitSignalGuard must reset caught SIGTSTP to SIG_DFL"
        );
    }
    assert_eq!(
        current_sigaction(libc::SIGTSTP).sa_sigaction,
        handle_tstp_signal as *const () as usize,
        "ChildWaitSignalGuard::drop must restore previous SIGTSTP handler"
    );

    // 2. Inherited `SIG_IGN` stays `SIG_IGN` during child wait and after drop.
    let _ = set_sigaction(libc::SIGTSTP, libc::SIG_IGN);
    {
        let _guard = ChildWaitSignalGuard::install();
        assert_eq!(
            current_sigaction(libc::SIGTSTP).sa_sigaction,
            libc::SIG_IGN,
            "ChildWaitSignalGuard must not overwrite SIG_IGN"
        );
    }
    assert_eq!(current_sigaction(libc::SIGTSTP).sa_sigaction, libc::SIG_IGN);
}

#[test]
fn install_signal_handlers_preserves_inherited_sig_ign_and_suspend_is_noop() {
    let _lock = SIGNAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let orig_tstp = set_sigaction(libc::SIGTSTP, libc::SIG_IGN);
    let _restore_tstp = RestoreSigGuard {
        sig: libc::SIGTSTP,
        prev: orig_tstp,
    };

    install_signal_handlers();
    let after_install = current_sigaction(libc::SIGTSTP).sa_sigaction;
    assert_eq!(
        after_install,
        libc::SIG_IGN,
        "install_signal_handlers must leave inherited SIG_IGN untouched"
    );

    // `suspend_process_via_sigtstp` must return immediately without stopping or overwriting SIG_IGN.
    suspend_process_via_sigtstp();
    assert_eq!(
        current_sigaction(libc::SIGTSTP).sa_sigaction,
        libc::SIG_IGN,
        "suspend_process_via_sigtstp must preserve SIG_IGN"
    );
    assert!(!suspend_pending());

    restore_signal_handlers();
    assert_eq!(current_sigaction(libc::SIGTSTP).sa_sigaction, libc::SIG_IGN);
}

fn run_suspend_mask_child() {
    // 1. Verify blocked `SIGTSTP` + custom handler (`handle_tstp_signal`) stops, resumes on
    //    `SIGCONT`, and restores BOTH `sigaction` and `pthread_sigmask`.
    let _ = set_sigaction(libc::SIGTSTP, handle_tstp_signal as *const () as usize);

    // SAFETY: blocking `SIGTSTP` in this child process's thread signal mask before suspend.
    unsafe {
        let mut block_set: libc::sigset_t = core::mem::zeroed();
        libc::sigemptyset(&mut block_set);
        libc::sigaddset(&mut block_set, libc::SIGTSTP);
        assert_eq!(
            libc::pthread_sigmask(libc::SIG_BLOCK, &block_set, core::ptr::null_mut()),
            0
        );
    }

    suspend_process_via_sigtstp();

    assert!(!suspend_pending());
    assert_eq!(
        current_sigaction(libc::SIGTSTP).sa_sigaction,
        handle_tstp_signal as *const () as usize,
        "suspend_process_via_sigtstp must restore prior sigaction"
    );
    // SAFETY: querying current thread signal mask to confirm `SIGTSTP` remains blocked.
    unsafe {
        let mut cur_mask: libc::sigset_t = core::mem::zeroed();
        assert_eq!(
            libc::pthread_sigmask(libc::SIG_SETMASK, core::ptr::null(), &mut cur_mask),
            0
        );
        assert_eq!(
            libc::sigismember(&cur_mask, libc::SIGTSTP),
            1,
            "suspend_process_via_sigtstp must restore prior signal mask"
        );
    }

    // 2. Verify `SIG_DFL` stays `SIG_DFL` after resume (not overwritten with `handle_tstp_signal`).
    let _ = set_sigaction(libc::SIGTSTP, libc::SIG_DFL);
    suspend_process_via_sigtstp();
    assert_eq!(
        current_sigaction(libc::SIGTSTP).sa_sigaction,
        libc::SIG_DFL,
        "suspend_process_via_sigtstp must restore SIG_DFL rather than installing handle_tstp_signal"
    );
}

#[test]
fn suspend_process_via_sigtstp_unblocks_sigmask_stops_and_restores_action_and_mask() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    if std::env::var_os("NV_TTY_SUSPEND_MASK_CHILD").is_some() {
        run_suspend_mask_child();
        return;
    }

    let exe = std::env::current_exe().expect("current_exe");
    let mut cmd = Command::new(exe);
    cmd.args([
        "--exact",
        "terminal::tty::signal_tests::suspend_process_via_sigtstp_unblocks_sigmask_stops_and_restores_action_and_mask",
        "--nocapture",
    ])
    .env("NV_TTY_SUSPEND_MASK_CHILD", "1");
    // Place the child in its own process group within our session so POSIX does not treat it as
    // an orphaned process group (where the kernel silently discards `SIGTSTP` with `SIG_DFL`).
    // SAFETY: `setpgid(0, 0)` is async-signal-safe per POSIX.1-2008.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = cmd.spawn().expect("spawn suspend mask child");
    let pid = child.id() as libc::pid_t;
    let mut stops = 0u32;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exited_ok = false;

    while Instant::now() < deadline {
        let mut status: libc::c_int = 0;
        // SAFETY: non-blocking `waitpid` with `WUNTRACED | WNOHANG` on our spawned child pid.
        let r = unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED | libc::WNOHANG) };
        if r == pid {
            if libc::WIFSTOPPED(status) {
                assert_eq!(libc::WSTOPSIG(status), libc::SIGTSTP);
                stops += 1;
                // SAFETY: sending `SIGCONT` to resume our stopped child process.
                unsafe {
                    assert_eq!(libc::kill(pid, libc::SIGCONT), 0);
                }
            } else if libc::WIFEXITED(status) {
                assert_eq!(libc::WEXITSTATUS(status), 0, "child failed with status {status}");
                exited_ok = true;
                break;
            } else if libc::WIFSIGNALED(status) {
                panic!("child terminated by signal {}", libc::WTERMSIG(status));
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    if !exited_ok {
        let _ = child.kill();
    }
    // Already reaped above unless it was killed here.
    let _ = child.wait();
    assert!(exited_ok, "suspend mask child timed out after {stops} stops");
    assert_eq!(stops, 2, "expected child to stop twice (handler + SIG_DFL)");
}
