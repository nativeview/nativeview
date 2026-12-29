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

    linux_perf::execute_with_perf(cmd, timeout)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod linux_perf;
