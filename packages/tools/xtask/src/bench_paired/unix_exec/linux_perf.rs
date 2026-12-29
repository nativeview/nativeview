//! Linux/Android `perf_event_open(enable_on_exec)` synchronized child spawn.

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
