//! Interruptible listener for the guest route owner. Closing the writer wakes
//! the accept thread without opening another TCP connection or polling on a timer.

use std::io;
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsFd, AsRawFd};

pub(super) fn cancellable(
    listener: TcpListener,
) -> io::Result<(impl Iterator<Item = io::Result<TcpStream>>, io::PipeWriter)> {
    // Readiness may be stale by the time we accept (e.g. a client reset).
    listener.set_nonblocking(true)?;
    let (reader, writer) = io::pipe()?;
    let incoming = std::iter::from_fn(move || loop {
        let mut fds = [listener.as_fd(), reader.as_fd()].map(|fd| libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: Both descriptors belong to this closure for the duration of poll.
        // The array has exactly the number of writable entries passed to libc.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            return Some(Err(io::Error::last_os_error()));
        }
        // A hung-up pipe wins over a simultaneously readable listen socket.
        if fds[1].revents != 0 || fds[0].revents & libc::POLLIN == 0 {
            return None;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                // BSD systems inherit nonblocking mode from the listener.
                return Some(stream.set_nonblocking(false).map(|()| stream));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Some(Err(error)),
        }
    });
    Ok((incoming, writer))
}

#[test]
fn cancellation_takes_precedence_over_a_queued_client() -> io::Result<()> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let (mut incoming, cancel) = cancellable(listener)?;
    let _queued = TcpStream::connect(address)?;
    drop(cancel);
    assert!(incoming.next().is_none());
    drop(incoming);
    assert!(TcpStream::connect(address).is_err());
    Ok(())
}
