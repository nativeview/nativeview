//! Interruptible listener for the guest route owner. On Unix a private pipe
//! wakes the accept thread without a loopback connection or an idle timer.

use std::io;
#[cfg(unix)]
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::time::Duration;

// Bound retries even when the pending connection keeps the socket readable.
const BACKOFF: Duration = Duration::from_millis(25);

fn transient(error: &io::Error) -> bool {
    match error.raw_os_error() {
        #[cfg(unix)]
        Some(libc::EMFILE | libc::ENFILE | libc::ENOBUFS) => true,
        // Winsock WSAEINTR, WSAEMFILE and WSAENOBUFS lack stable, specific ErrorKinds.
        #[cfg(windows)]
        Some(10004 | 10024 | 10055) => true,
        _ => matches!(
            error.kind(),
            io::ErrorKind::Interrupted
                | io::ErrorKind::WouldBlock
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::OutOfMemory
        ),
    }
}

pub(super) fn connections<T>(
    mut events: impl Iterator<Item = io::Result<T>>,
    mut wait: impl FnMut(Duration) -> bool,
) -> impl Iterator<Item = T> {
    std::iter::from_fn(move || {
        loop {
            match events.next()? {
                Ok(stream) => return Some(stream),
                Err(error) if transient(&error) && wait(BACKOFF) => continue,
                Err(_) => return None,
            }
        }
    })
    .fuse()
}

#[cfg(unix)]
pub(super) fn prepare(listener: &TcpListener) -> io::Result<(io::PipeReader, io::PipeWriter)> {
    // Readiness may be stale by the time we accept (e.g. a client reset).
    listener.set_nonblocking(true)?;
    let (reader, writer) = io::pipe()?;
    // SAFETY: This is a fresh pipe with no other file status flags to preserve.
    if unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok((reader, writer))
}

#[cfg(unix)]
fn poll<const N: usize>(
    fds: [BorrowedFd<'_>; N],
    timeout_ms: i32,
) -> io::Result<[libc::c_short; N]> {
    let mut fds = fds.map(|fd| libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    });
    // SAFETY: All N descriptors are borrowed through the call and the array has N writable entries.
    if unsafe { libc::poll(fds.as_mut_ptr(), N as libc::nfds_t, timeout_ms) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fds.map(|fd| fd.revents))
}

#[cfg(unix)]
pub(super) fn backoff(reader: &io::PipeReader, delay: Duration) -> bool {
    // Poll only the stop pipe. A queued connection may stay readable throughout EMFILE.
    match poll([reader.as_fd()], delay.as_millis() as i32) {
        Ok([stop]) => stop == 0,
        // Even poll can run out of memory. Use the same interruptible wait as
        // blocking platforms in that case, so persistent pressure cannot spin.
        Err(error) if transient(&error) => {
            std::thread::park_timeout(delay);
            true
        }
        Err(_) => false,
    }
}

#[cfg(unix)]
pub(super) fn incoming(
    listener: TcpListener,
    reader: &io::PipeReader,
) -> impl Iterator<Item = io::Result<TcpStream>> {
    std::iter::from_fn(move || {
        let [ready, stop] = match poll([listener.as_fd(), reader.as_fd()], -1) {
            Ok(events) => events,
            Err(error) => return Some(Err(error)),
        };
        // Any stop event (POLLIN, POLLHUP, POLLERR or POLLNVAL) wins over a queued client.
        if stop != 0 || ready & libc::POLLIN == 0 {
            return None;
        }
        Some(listener.accept().and_then(|(stream, _)| {
            // BSD systems inherit nonblocking mode from the listener.
            stream.set_nonblocking(false)?;
            Ok(stream)
        }))
    })
}

#[cfg(unix)]
#[test]
fn cancellation_takes_precedence_over_a_queued_client() -> io::Result<()> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let (reader, cancel) = prepare(&listener)?;
    let mut incoming = incoming(listener, &reader);
    let _queued = TcpStream::connect(address)?;
    drop(cancel);
    assert!(incoming.next().is_none());
    drop(incoming);
    assert!(TcpStream::connect(address).is_err());
    Ok(())
}

#[test]
fn temporary_accept_errors_preserve_the_next_connection() {
    use io::ErrorKind::{ConnectionAborted, ConnectionReset, Interrupted, OutOfMemory, WouldBlock};
    for kind in [
        Interrupted,
        WouldBlock,
        ConnectionAborted,
        ConnectionReset,
        OutOfMemory,
    ] {
        let attempts = [Err(kind.into()), Ok(())];
        assert_eq!(
            connections(attempts.into_iter(), |_| true).next(),
            Some(()),
            "{kind:?}"
        );
    }
}

#[cfg(any(unix, windows))]
#[test]
fn accept_retries_resource_pressure_but_exits_on_an_invalid_listener() {
    #[cfg(unix)]
    let (retry, fatal) = (
        [
            libc::EMFILE,
            libc::ENFILE,
            libc::ENOBUFS,
            libc::ENOMEM,
            libc::ECONNABORTED,
            libc::EINTR,
            libc::EWOULDBLOCK,
        ],
        [libc::EBADF, libc::EINVAL],
    );
    #[cfg(windows)]
    let (retry, fatal) = ([10024, 10055, 10053, 10004, 10035], [10009, 10022]);
    for code in retry.into_iter().chain(fatal) {
        let error = || Err(io::Error::from_raw_os_error(code));
        let attempts = [error(), error(), Ok(())];
        let mut waits = 0;
        let next = connections(attempts.into_iter(), |delay| {
            assert!(!delay.is_zero() && delay <= Duration::from_millis(100));
            waits += 1;
            true
        })
        .next();
        let expected = if retry.contains(&code) {
            (Some(()), 2)
        } else {
            (None, 0)
        };
        assert_eq!((next, waits), expected, "OS error {code}");
    }
}

#[cfg(unix)]
#[test]
fn stop_byte_interrupts_accept_backoff_without_waiting_for_eof() -> io::Result<()> {
    use std::io::Write;
    use std::time::Instant;

    let (reader, mut writer) = io::pipe()?;
    let (start, ready) = std::sync::mpsc::sync_channel(0);
    let waiter = std::thread::spawn(move || {
        let attempts = [Err(io::Error::from_raw_os_error(libc::EMFILE)), Ok(())];
        connections(attempts.into_iter(), |_| {
            start.send(()).unwrap();
            backoff(&reader, Duration::from_millis(500))
        })
        .next()
    });
    ready.recv().unwrap();
    let start = Instant::now();
    writer.write_all(&[1])?;
    assert!(waiter.join().unwrap().is_none());
    assert!(start.elapsed() < Duration::from_millis(50));
    Ok(())
}
