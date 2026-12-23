//! Interruptible TCP connection dialer that polls cancellation and deadlines in short slices
//! so cancelling or dropping an engine does not stall on blackholed IPs.

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::framing::wrap_http_io_err;

/// Connects a `TcpStream` to `addr` within `min(connect_timeout, deadline - now)` while
/// polling `cancel` in short slices (`<= 50 ms` on Unix via non-blocking `connect` + `poll`).
#[cfg(unix)]
pub(crate) fn connect_interruptible(
    addr: SocketAddr,
    connect_timeout: Duration,
    deadline: Instant,
    cancel: &AtomicBool,
) -> io::Result<TcpStream> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    if cancel.load(Ordering::Acquire) {
        return Err(wrap_http_io_err(HttpError::Cancelled));
    }
    let now = Instant::now();
    if now >= deadline {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "HTTP connect deadline exceeded",
        ));
    }
    let attempt_deadline = now
        .checked_add(connect_timeout)
        .map_or(deadline, |d| d.min(deadline));

    let domain = match addr {
        SocketAddr::V4(_) => libc::AF_INET,
        SocketAddr::V6(_) => libc::AF_INET6,
    };

    // SAFETY: Standard POSIX `socket(2)` call returning a fresh fd or `-1` on error.
    let raw_fd = unsafe { libc::socket(domain, libc::SOCK_STREAM, 0) };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw_fd` is a newly created valid file descriptor owned exclusively here.
    let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let fd = owned.as_raw_fd();

    // Mark close-on-exec and non-blocking for interruptible connect.
    // SAFETY: `fd` is owned and valid for the duration of these `fcntl(2)` calls.
    unsafe {
        let _ = libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
    }

    let connect_rc = match addr {
        SocketAddr::V4(v4) => {
            // SAFETY: Zeroed `sockaddr_in` initializes any platform-specific fields (e.g. `sin_len`).
            let mut sa: libc::sockaddr_in = unsafe { core::mem::zeroed() };
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_port = v4.port().to_be();
            sa.sin_addr = libc::in_addr {
                s_addr: u32::from_ne_bytes(v4.ip().octets()),
            };
            // SAFETY: `sa` is initialized and lives across the `connect(2)` call.
            unsafe {
                libc::connect(
                    fd,
                    (&raw const sa).cast::<libc::sockaddr>(),
                    size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            }
        }
        SocketAddr::V6(v6) => {
            // SAFETY: Zeroed `sockaddr_in6` initializes any platform-specific fields (e.g. `sin6_len`).
            let mut sa: libc::sockaddr_in6 = unsafe { core::mem::zeroed() };
            sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
            sa.sin6_port = v6.port().to_be();
            sa.sin6_flowinfo = v6.flowinfo();
            sa.sin6_addr = libc::in6_addr {
                s6_addr: v6.ip().octets(),
            };
            sa.sin6_scope_id = v6.scope_id();
            // SAFETY: `sa` is initialized and lives across the `connect(2)` call.
            unsafe {
                libc::connect(
                    fd,
                    (&raw const sa).cast::<libc::sockaddr>(),
                    size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                )
            }
        }
    };

    if connect_rc < 0 {
        let err = io::Error::last_os_error();
        let in_progress = matches!(
            err.raw_os_error(),
            Some(code) if code == libc::EINPROGRESS || code == libc::EINTR
        );
        if !in_progress {
            return Err(err);
        }

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(wrap_http_io_err(HttpError::Cancelled));
            }
            let Some(rem) = attempt_deadline.checked_duration_since(Instant::now()) else {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "TCP connect timed out",
                ));
            };
            let slice_ms = rem
                .min(Duration::from_millis(50))
                .as_millis()
                .clamp(1, i32::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            // SAFETY: `pfd` points to a valid 1-element `pollfd` array for `fd`.
            let rc = unsafe { libc::poll(&raw mut pfd, 1, slice_ms) };
            if rc == 0 {
                continue;
            }
            if rc < 0 {
                let poll_err = io::Error::last_os_error();
                if poll_err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(poll_err);
            }
            let mut so_err: libc::c_int = 0;
            let mut len = size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: `so_err` and `len` are valid out-pointers matching `SO_ERROR` (`c_int`).
            let opt_rc = unsafe {
                libc::getsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    (&raw mut so_err).cast::<libc::c_void>(),
                    &raw mut len,
                )
            };
            if opt_rc < 0 {
                return Err(io::Error::last_os_error());
            }
            if so_err != 0 {
                return Err(io::Error::from_raw_os_error(so_err));
            }
            break;
        }
    }

    // Restore blocking mode before handing ownership to `TcpStream`.
    // SAFETY: `fd` is owned and valid for `fcntl(2)`.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(TcpStream::from(owned))
}

/// Non-Unix fallback (e.g. Windows): caps each `TcpStream::connect_timeout` slice and checks
/// `cancel` between slices so cancellation and `Drop` do not stall for 10s per blackholed IP.
#[cfg(not(unix))]
pub(crate) fn connect_interruptible(
    addr: SocketAddr,
    connect_timeout: Duration,
    deadline: Instant,
    cancel: &AtomicBool,
) -> io::Result<TcpStream> {
    const SLICE: Duration = Duration::from_millis(500);
    let now = Instant::now();
    let attempt_deadline = now
        .checked_add(connect_timeout)
        .map_or(deadline, |d| d.min(deadline));

    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(wrap_http_io_err(HttpError::Cancelled));
        }
        let Some(rem) = attempt_deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "TCP connect timed out",
            ));
        };
        let wait = rem.min(SLICE).max(Duration::from_millis(1));
        match TcpStream::connect_timeout(&addr, wait) {
            Ok(stream) => return Ok(stream),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if Instant::now() >= attempt_deadline {
                    return Err(err);
                }
            }
            Err(err) => return Err(err),
        }
    }
}
