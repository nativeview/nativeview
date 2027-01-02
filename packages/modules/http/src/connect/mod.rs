//! Opens a TCP connection to the first address of a host that answers, and gives up at once when the
//! request is cancelled.

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};

use crate::error::HttpError;
use crate::framing::wrap_http_io_err;

/// How long one address is tried alone before the next one joins (RFC 8305, section 5).
const ATTEMPT_DELAY: Duration = Duration::from_millis(250);
/// How long a cancelled request may still wait.
const CANCEL_SLICE: Duration = Duration::from_millis(50);

/// Connects to one of `addrs` within `min(connect_timeout, deadline - now)`. An address that does not
/// answer, such as IPv6 in a network without it, delays the next one only by [`ATTEMPT_DELAY`].
pub(crate) fn connect_any(
    addrs: &[SocketAddr],
    connect_timeout: Duration,
    deadline: Instant,
    cancel: &AtomicBool,
) -> io::Result<(TcpStream, SocketAddr)> {
    connect_any_with(addrs, connect_timeout, deadline, cancel, Instant::now, settled)
}

fn check_limits(
    cancel: &AtomicBool,
    deadline: Instant,
    now_fn: &mut impl FnMut() -> Instant,
) -> io::Result<Instant> {
    if cancel.load(Ordering::Acquire) {
        return Err(wrap_http_io_err(HttpError::Cancelled));
    }
    let now = now_fn();
    if now >= deadline {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "TCP connect timed out"));
    }
    Ok(now)
}

fn connect_any_with(
    addrs: &[SocketAddr],
    connect_timeout: Duration,
    deadline: Instant,
    cancel: &AtomicBool,
    mut now_fn: impl FnMut() -> Instant,
    mut poll_ready: impl FnMut(&[(Socket, SocketAddr)], Duration) -> io::Result<Vec<usize>>,
) -> io::Result<(TcpStream, SocketAddr)> {
    let started = now_fn();
    let deadline = started.checked_add(connect_timeout).map_or(deadline, |d| d.min(deadline));
    let mut untried = families_in_turn(addrs).into_iter().peekable();
    let mut attempts: Vec<(Socket, SocketAddr)> = Vec::new();
    let mut next_attempt = started;
    let mut last_error = io::Error::new(io::ErrorKind::AddrNotAvailable, "no resolved addresses");
    loop {
        let now = check_limits(cancel, deadline, &mut now_fn)?;
        if (attempts.is_empty() || now >= next_attempt)
            && let Some(addr) = untried.next()
        {
            match begin(addr) {
                Ok(socket) => attempts.push((socket, addr)),
                Err(error) => {
                    last_error = error;
                    continue;
                }
            }
            next_attempt = now + ATTEMPT_DELAY;
        }
        if attempts.is_empty() {
            return Err(last_error);
        }
        let mut wait = CANCEL_SLICE.min(deadline - now);
        if untried.peek().is_some() {
            wait = wait.min(next_attempt.saturating_duration_since(now));
        }
        let ready = poll_ready(&attempts, wait)?;
        let now = check_limits(cancel, deadline, &mut now_fn)?;
        for at in ready.into_iter().rev() {
            let (socket, addr) = attempts.remove(at);
            match socket.take_error()? {
                None => {
                    let _ = check_limits(cancel, deadline, &mut now_fn)?;
                    socket.set_nonblocking(false)?;
                    return Ok((socket.into(), addr));
                }
                Some(error) => {
                    last_error = error;
                    next_attempt = now;
                }
            }
        }
    }
}

/// `addrs` in their order, but IPv6 and IPv4 in turn: when a whole family does not answer, the second
/// attempt already tries the other one.
fn families_in_turn(addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let first_is_v6 = addrs.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<SocketAddr>, Vec<SocketAddr>) =
        addrs.iter().partition(|addr| addr.is_ipv6() == first_is_v6);
    let (mut first, mut second) = (first.into_iter(), second.into_iter());
    let mut out = Vec::with_capacity(addrs.len());
    while out.len() < addrs.len() {
        out.extend(first.next());
        out.extend(second.next());
    }
    out
}

/// Starts to connect, without waiting for the answer.
fn begin(addr: SocketAddr) -> io::Result<Socket> {
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    socket.set_nonblocking(true)?;
    match socket.connect(&addr.into()) {
        Err(error) if !is_on_its_way(&error) => Err(error),
        _ => Ok(socket),
    }
}

#[cfg(unix)]
fn is_on_its_way(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EINPROGRESS | libc::EINTR))
}

#[cfg(windows)]
fn is_on_its_way(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock
}

/// Waits up to `wait` for an answer to one of `attempts`, good or bad. Returns which ones have it.
fn settled(attempts: &[(Socket, SocketAddr)], wait: Duration) -> io::Result<Vec<usize>> {
    let wait_ms = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX).max(1);
    let mut polled: Vec<PollFd> = attempts.iter().map(|(socket, _)| poll_fd(socket)).collect();
    // SAFETY: `polled` is a slice of initialized entries whose sockets `attempts` keeps open.
    let count = unsafe { poll(polled.as_mut_ptr(), polled.len() as _, wait_ms) };
    if count < 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted { Ok(Vec::new()) } else { Err(error) };
    }
    Ok(polled.iter().enumerate().filter(|(_, entry)| entry.revents != 0).map(|(at, _)| at).collect())
}

#[cfg(unix)]
use libc::{poll, pollfd as PollFd};
#[cfg(windows)]
use windows_sys::Win32::Networking::WinSock::{WSAPOLLFD as PollFd, WSAPoll as poll};

#[cfg(unix)]
fn poll_fd(socket: &Socket) -> PollFd {
    use std::os::fd::AsRawFd;
    PollFd { fd: socket.as_raw_fd(), events: libc::POLLOUT, revents: 0 }
}

#[cfg(windows)]
fn poll_fd(socket: &Socket) -> PollFd {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{POLLWRNORM, SOCKET};
    PollFd { fd: socket.as_raw_socket() as SOCKET, events: POLLWRNORM, revents: 0 }
}

#[cfg(test)]
mod tests;
