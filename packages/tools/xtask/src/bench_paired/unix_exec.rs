//! Unix child process execution with `wait4` resource accounting (peak RSS + CPU time),
//! process-group `SIGKILL` timeout enforcement, and Linux/Android `perf_event_open` attachment.

use std::ffi::{c_int, c_long};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use super::metrics::normalize_maxrss_to_bytes;
use super::perf::{PerfCounterStatus, PerfReading};
use super::runner::{ExecOutcome, drain_stdio};

const SIGKILL: c_int = 9;
const P_PID: u32 = 1;
const WEXITED: c_int = 0x0000_0004;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
const WNOWAIT: c_int = 0x0000_0020;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
const WNOWAIT: c_int = 0x0100_0000;

/// Aligned 128-byte buffer satisfying POSIX `siginfo_t` layout on macOS/BSD (104 B) and
/// Linux/Android (`__SI_MAX_SIZE = 128` B) when only waiting on exit without inspecting fields.
#[repr(C, align(16))]
struct SiginfoBuf([u64; 16]);

#[repr(C)]
struct Timeval {
    tv_sec: c_long,
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    tv_usec: i32,
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    )))]
    tv_usec: c_long,
}

#[repr(C)]
struct Rusage {
    ru_utime: Timeval,
    ru_stime: Timeval,
    ru_maxrss: c_long,
    ru_ixrss: c_long,
    ru_idrss: c_long,
    ru_isrss: c_long,
    ru_minflt: c_long,
    ru_majflt: c_long,
    ru_nswap: c_long,
    ru_inblock: c_long,
    ru_oublock: c_long,
    ru_msgsnd: c_long,
    ru_msgrcv: c_long,
    ru_nsignals: c_long,
    ru_nvcsw: c_long,
    ru_nivcsw: c_long,
}

// SAFETY: Standard POSIX / BSD C library symbols (`wait4`, `waitid`, `setpgid`, `kill`) with
// ABI-verified signatures matching Unix targets.
unsafe extern "C" {
    fn wait4(pid: c_int, status: *mut c_int, options: c_int, rusage: *mut Rusage) -> c_int;
    #[cfg_attr(
        all(target_os = "macos", target_arch = "x86_64"),
        link_name = "waitid$UNIX2003"
    )]
    fn waitid(idtype: u32, id: u32, infop: *mut SiginfoBuf, options: c_int) -> c_int;
    fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

struct Wait4Outcome {
    exit_code: Option<i32>,
    term_signal: Option<i32>,
    cpu_time_ns: Option<u64>,
    peak_rss_bytes: Option<u64>,
}

struct NotifyDone<'a> {
    state: &'a (Mutex<bool>, Condvar),
}

impl Drop for NotifyDone<'_> {
    fn drop(&mut self) {
        let mut done = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.state.1.notify_all();
    }
}

fn timeval_to_ns(tv: &Timeval) -> u64 {
    #[cfg(target_pointer_width = "64")]
    let sec: i64 = tv.tv_sec;
    #[cfg(not(target_pointer_width = "64"))]
    let sec: i64 = i64::from(tv.tv_sec);

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    let usec: i64 = i64::from(tv.tv_usec);
    #[cfg(all(
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd"
        )),
        target_pointer_width = "64"
    ))]
    let usec: i64 = tv.tv_usec;
    #[cfg(all(
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd"
        )),
        not(target_pointer_width = "64")
    ))]
    let usec: i64 = i64::from(tv.tv_usec);

    let sec_ns = u64::try_from(sec).unwrap_or(0).saturating_mul(1_000_000_000);
    let usec_ns = u64::try_from(usec).unwrap_or(0).saturating_mul(1_000);
    sec_ns.saturating_add(usec_ns)
}

fn wait4_child(pid: c_int) -> Result<Wait4Outcome, String> {
    let mut raw_status: c_int = 0;
    let mut usage = std::mem::MaybeUninit::<Rusage>::zeroed();
    loop {
        // SAFETY: `raw_status` and `usage` are valid writable buffers matching Unix `wait4` ABI.
        let rc = unsafe { wait4(pid, &mut raw_status, 0, usage.as_mut_ptr()) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("wait4(pid={pid}) failed: {err}"));
        }
        break;
    }

    // SAFETY: `wait4` succeeded and initialized `usage`.
    let usage = unsafe { usage.assume_init() };
    let is_apple = cfg!(any(target_os = "macos", target_os = "ios"));
    #[cfg(target_pointer_width = "64")]
    let raw_maxrss: i64 = usage.ru_maxrss;
    #[cfg(not(target_pointer_width = "64"))]
    let raw_maxrss: i64 = i64::from(usage.ru_maxrss);
    let peak_rss = normalize_maxrss_to_bytes(raw_maxrss, is_apple);
    let cpu_ns = timeval_to_ns(&usage.ru_utime).saturating_add(timeval_to_ns(&usage.ru_stime));

    // Standard POSIX wait status decoding: low 7 bits hold terminating signal (`0` = normal exit).
    let sig = raw_status & 0x7f;
    let (exit_code, term_signal) = if sig == 0 {
        (Some((raw_status >> 8) & 0xff), None)
    } else {
        (None, Some(sig))
    };

    Ok(Wait4Outcome {
        exit_code,
        term_signal,
        cpu_time_ns: Some(cpu_ns),
        peak_rss_bytes: Some(peak_rss),
    })
}

/// Blocks until child `pid` exits WITHOUT reaping it (`WNOWAIT`), keeping its PID/PGID reserved
/// in the kernel process table so a concurrent watchdog can never signal a recycled PID.
fn waitid_peek_child(pid: c_int) -> Result<(), String> {
    let mut siginfo = SiginfoBuf([0u64; 16]);
    loop {
        // SAFETY: `siginfo` is a valid 16-byte-aligned 128-byte buffer (`>= sizeof(siginfo_t)` on
        // macOS/BSD and Linux/Android); `P_PID` + `WEXITED | WNOWAIT` waits without reaping.
        let rc = unsafe { waitid(P_PID, pid as u32, &mut siginfo, WEXITED | WNOWAIT) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("waitid(pid={pid}, WNOWAIT) failed: {err}"));
        }
        return Ok(());
    }
}

/// Drains child stdout/stderr while reaping `pid` with `wait4` and an optional process-group
/// `SIGKILL` watchdog so hung children or grandchildren holding open pipes never block forever.
///
/// When a timeout is active, `waitid(P_PID, pid, ..., WEXITED | WNOWAIT)` blocks without reaping,
/// then the watchdog is notified and joined to completion BEFORE `wait4` reaps `pid`, eliminating
/// any PID/PGID reuse race.
fn reap_with_stdio_and_timeout(
    mut child: std::process::Child,
    timeout: Option<Duration>,
) -> Result<(Wait4Outcome, Vec<u8>, Vec<u8>, bool), String> {
    let pid = child.id() as c_int;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let state = (Mutex::new(false), Condvar::new());
    let timed_out = AtomicBool::new(false);

    let (waited, stdout, stderr) = std::thread::scope(|scope| {
        let stdio_handle = scope.spawn(move || drain_stdio(stdout_pipe, stderr_pipe));
        let watchdog_handle = timeout.map(|limit| {
            let state_ref = &state;
            let timed_out_ref = &timed_out;
            scope.spawn(move || {
                let guard = state_ref.0.lock().unwrap_or_else(|e| e.into_inner());
                let (guard, wait_res) = state_ref
                    .1
                    .wait_timeout_while(guard, limit, |done| !*done)
                    .unwrap_or_else(|e| e.into_inner());
                if wait_res.timed_out() && !*guard {
                    timed_out_ref.store(true, Ordering::SeqCst);
                    // SAFETY: `wait4` is only called after this watchdog thread is joined, so
                    // `pid` remains an unreaped child (never recycled) for the entire kill call.
                    unsafe {
                        let _ = kill(-pid, SIGKILL);
                        let _ = kill(pid, SIGKILL);
                    }
                }
            })
        });

        let waited = if let Some(handle) = watchdog_handle {
            let peek_res = {
                let _notify = NotifyDone { state: &state };
                waitid_peek_child(pid)
            };
            // Watchdog MUST exit before `wait4` reaps `pid` and releases the PID/PGID.
            let _ = handle.join();
            let reap_res = wait4_child(pid);
            match (peek_res, reap_res) {
                (Ok(()), Ok(w)) => Ok(w),
                (Err(e), _) => Err(e),
                (_, Err(e)) => Err(e),
            }
        } else {
            wait4_child(pid)
        };

        let (out_bytes, err_bytes) = stdio_handle.join().unwrap_or_default();
        (waited, out_bytes, err_bytes)
    });

    Ok((waited?, stdout, stderr, timed_out.load(Ordering::SeqCst)))
}

fn attach_process_group(cmd: &mut Command) {
    let hook = || -> std::io::Result<()> {
        // SAFETY: Runs in the forked child before `execve`; `setpgid(0, 0)` is async-signal-safe
        // and places the child in its own process group (`pgid = pid`).
        unsafe {
            let _ = setpgid(0, 0);
        }
        Ok(())
    };
    // SAFETY: `hook` invokes only async-signal-safe `setpgid(0, 0)` with zero allocation or locks.
    unsafe {
        cmd.pre_exec(hook);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) fn execute_command_unix(
    mut cmd: Command,
    enable_perf: bool,
    timeout: Option<Duration>,
) -> Result<ExecOutcome, String> {
    attach_process_group(&mut cmd);
    let t0 = Instant::now();
    let child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn benchmark command: {e}"))?;
    let (waited, stdout, stderr, timed_out) = reap_with_stdio_and_timeout(child, timeout)?;
    let wall_time_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);

    let status = if enable_perf {
        PerfCounterStatus::UnsupportedPlatform {
            os: std::env::consts::OS.to_owned(),
        }
    } else {
        PerfCounterStatus::DisabledByUser
    };

    Ok(ExecOutcome {
        wall_time_ns,
        cpu_time_ns: waited.cpu_time_ns,
        peak_rss_bytes: waited.peak_rss_bytes,
        perf: PerfReading::none(status),
        stdout,
        stderr,
        exit_code: waited.exit_code,
        term_signal: waited.term_signal,
        timed_out,
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn execute_command_unix(
    mut cmd: Command,
    enable_perf: bool,
    timeout: Option<Duration>,
) -> Result<ExecOutcome, String> {
    if !enable_perf {
        attach_process_group(&mut cmd);
        let t0 = Instant::now();
        let child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn benchmark command: {e}"))?;
        let (waited, stdout, stderr, timed_out) = reap_with_stdio_and_timeout(child, timeout)?;
        let wall_time_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
        return Ok(ExecOutcome {
            wall_time_ns,
            cpu_time_ns: waited.cpu_time_ns,
            peak_rss_bytes: waited.peak_rss_bytes,
            perf: PerfReading::none(PerfCounterStatus::DisabledByUser),
            stdout,
            stderr,
            exit_code: waited.exit_code,
            term_signal: waited.term_signal,
            timed_out,
        });
    }

    linux_perf_spawn::execute_with_perf(cmd, timeout)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod linux_perf_spawn {
    use std::ffi::{c_int, c_void};
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::{ExecOutcome, reap_with_stdio_and_timeout, setpgid};
    use crate::bench_paired::perf::linux::ChildPerfCounters;
    use crate::bench_paired::perf::{PerfCounterStatus, PerfReading};

    const EINTR: c_int = 4;
    const O_CLOEXEC: c_int = 0o2000000;

    // SAFETY: Standard Linux/Android libc symbols with ABI-verified POSIX/Linux signatures.
    unsafe extern "C" {
        fn pipe2(fds: *mut c_int, flags: c_int) -> c_int;
        fn getpid() -> c_int;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
        #[cfg(target_os = "linux")]
        fn __errno_location() -> *mut c_int;
        #[cfg(target_os = "android")]
        fn __errno() -> *mut c_int;
    }

    #[inline]
    unsafe fn raw_errno() -> c_int {
        #[cfg(target_os = "linux")]
        // SAFETY: `__errno_location()` always returns a valid thread-local `c_int` pointer.
        unsafe {
            *__errno_location()
        }
        #[cfg(target_os = "android")]
        // SAFETY: `__errno()` always returns a valid thread-local `c_int` pointer on Bionic.
        unsafe {
            *__errno()
        }
    }

    struct OwnedRawFd(c_int);

    impl OwnedRawFd {
        fn raw(&self) -> c_int {
            self.0
        }
    }

    impl Drop for OwnedRawFd {
        fn drop(&mut self) {
            if self.0 >= 0 {
                // SAFETY: `self.0` is an owned pipe file descriptor.
                let _ = unsafe { close(self.0) };
            }
        }
    }

    fn create_cloexec_pipe() -> Result<(OwnedRawFd, OwnedRawFd), String> {
        let mut fds = [-1 as c_int; 2];
        // SAFETY: `fds` points to a valid 2-element `c_int` array; `O_CLOEXEC` atomically sets
        // close-on-exec on both descriptors with no race window.
        if unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
            return Err(format!(
                "pipe2(O_CLOEXEC) failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok((OwnedRawFd(fds[0]), OwnedRawFd(fds[1])))
    }

    /// Spawns `cmd` on Linux/Android with atomic `perf_event_open(enable_on_exec)` attachment.
    ///
    /// A scoped helper thread receives the child's PID right after `fork()` (before `execve()`),
    /// attaches hardware counters, and releases the child via `go_pipe`. `pre_exec` invokes only
    /// raw async-signal-safe syscalls (`setpgid`, `close`, `getpid`, `write`, `read`, raw errno).
    pub(super) fn execute_with_perf(
        mut cmd: Command,
        timeout: Option<Duration>,
    ) -> Result<ExecOutcome, String> {
        let (pid_r, pid_w) = create_cloexec_pipe()?;
        let (go_r, go_w) = create_cloexec_pipe()?;

        let pid_r_raw = pid_r.raw();
        let pid_w_raw = pid_w.raw();
        let go_r_raw = go_r.raw();
        let go_w_raw = go_w.raw();

        let hook = move || -> std::io::Result<()> {
            // SAFETY: Runs in the forked child before `execve` using strictly async-signal-safe
            // raw syscalls (`setpgid`, `close`, `getpid`, `write`, `read`) and raw thread-local
            // errno on valid inherited pipe fds and stack buffers with zero allocation or locks.
            unsafe {
                let _ = setpgid(0, 0);
                let _ = close(pid_r_raw);
                let _ = close(go_w_raw);

                let child_pid: i32 = getpid();
                let bytes = child_pid.to_ne_bytes();
                let mut written = 0usize;
                while written < bytes.len() {
                    let rc = write(
                        pid_w_raw,
                        bytes.as_ptr().add(written).cast::<c_void>(),
                        bytes.len() - written,
                    );
                    if rc < 0 {
                        if raw_errno() == EINTR {
                            continue;
                        }
                        break;
                    }
                    if rc == 0 {
                        break;
                    }
                    written += rc as usize;
                }
                let _ = close(pid_w_raw);

                let mut byte = [0u8; 1];
                loop {
                    let rc = read(go_r_raw, byte.as_mut_ptr().cast::<c_void>(), 1);
                    if rc < 0 {
                        if raw_errno() == EINTR {
                            continue;
                        }
                        break;
                    }
                    break;
                }
                let _ = close(go_r_raw);
            }
            Ok(())
        };
        // SAFETY: `hook` is strictly async-signal-safe (raw POSIX syscalls only, no heap/locks).
        unsafe {
            cmd.pre_exec(hook);
        }

        let (spawn_res, helper_res) = std::thread::scope(|scope| {
            let helper = scope.spawn(move || {
                let mut buf = [0u8; 4];
                let mut got = 0usize;
                while got < buf.len() {
                    // SAFETY: `buf` is valid writable memory and `pid_r` is owned by this thread.
                    let rc = unsafe {
                        read(
                            pid_r.raw(),
                            buf.as_mut_ptr().add(got).cast::<c_void>(),
                            buf.len() - got,
                        )
                    };
                    if rc < 0 {
                        let err = std::io::Error::last_os_error();
                        if err.kind() == std::io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if rc == 0 {
                        break;
                    }
                    got += rc as usize;
                }
                let attached = if got == 4 {
                    let child_pid = i32::from_ne_bytes(buf);
                    Some(ChildPerfCounters::attach_to_child(child_pid))
                } else {
                    None
                };
                // Drop `go_w` to signal EOF on `go_r`, immediately releasing child to `execve`.
                drop(go_w);
                let t_release = Instant::now();
                drop(pid_r);
                (attached, t_release)
            });

            let spawn_res = cmd.spawn();
            // Closing parent's `pid_w` ensures `helper` sees EOF even if `fork()` failed.
            drop(pid_w);
            drop(go_r);

            let helper_res = helper.join().ok();
            (spawn_res, helper_res)
        });

        let child = spawn_res.map_err(|e| format!("failed to spawn benchmark command: {e}"))?;
        let (attached, t0) = match helper_res {
            Some((counters, t_release)) => (counters, t_release),
            None => (None, Instant::now()),
        };

        let (waited, stdout, stderr, timed_out) = reap_with_stdio_and_timeout(child, timeout)?;
        let wall_time_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);

        let perf = match attached {
            Some(counters) => counters.read_and_close(),
            None => PerfReading::none(PerfCounterStatus::Unavailable {
                errno: 0,
                reason: "failed to synchronize perf attachment before exec".to_owned(),
            }),
        };

        Ok(ExecOutcome {
            wall_time_ns,
            cpu_time_ns: waited.cpu_time_ns,
            peak_rss_bytes: waited.peak_rss_bytes,
            perf,
            stdout,
            stderr,
            exit_code: waited.exit_code,
            term_signal: waited.term_signal,
            timed_out,
        })
    }
}
