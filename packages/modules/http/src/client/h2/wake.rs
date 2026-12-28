//! Cross-platform non-blocking wakeups and socket readiness polling for the HTTP/2 driver.

#[cfg(unix)]
mod imp {
    use std::io;
    use std::net::TcpStream;
    use std::os::unix::io::AsRawFd;
    use std::sync::Mutex;

    use crate::error::HttpError;

    pub(in crate::client::h2) struct Waker {
        write_fd: Mutex<Option<libc::c_int>>,
    }

    pub(in crate::client::h2) struct WakeReader {
        read_fd: libc::c_int,
    }

    pub(in crate::client::h2) fn wake_pair() -> Result<(Waker, WakeReader), HttpError> {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` is a valid 2-element array for `pipe(2)`.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(HttpError::Io(format!(
                "failed to create HTTP/2 wake pipe: {}",
                io::Error::last_os_error()
            )));
        }
        for fd in fds {
            // SAFETY: `fd` is a freshly created valid pipe descriptor.
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
                let fd_flags = libc::fcntl(fd, libc::F_GETFD);
                if fd_flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
                }
            }
        }
        Ok((
            Waker {
                write_fd: Mutex::new(Some(fds[1])),
            },
            WakeReader { read_fd: fds[0] },
        ))
    }

    impl Waker {
        pub(in crate::client::h2) fn wake(&self) {
            let guard = self.write_fd.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(fd) = *guard {
                let b = [1u8];
                // SAFETY: `fd` is open and non-blocking while held under `self.write_fd`.
                unsafe {
                    let _ = libc::write(fd, b.as_ptr().cast(), 1);
                }
            }
        }

        pub(in crate::client::h2) fn close(&self) {
            let fd = self
                .write_fd
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(fd) = fd {
                // SAFETY: `fd` is exclusively owned and closed at most once.
                unsafe {
                    libc::close(fd);
                }
            }
        }
    }

    impl Drop for Waker {
        fn drop(&mut self) {
            self.close();
        }
    }

    impl WakeReader {
        pub(in crate::client::h2) fn drain(&self) {
            let mut buf = [0u8; 64];
            loop {
                // SAFETY: `self.read_fd` is exclusively owned by `WakeReader` and non-blocking.
                let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
            }
        }

        pub(in crate::client::h2) fn poll_socket(
            &self,
            tcp: &TcpStream,
            want_write: bool,
            timeout_ms: i32,
        ) {
            let sock_events = if want_write {
                libc::POLLIN | libc::POLLOUT
            } else {
                libc::POLLIN
            };
            let mut pfds = [
                libc::pollfd {
                    fd: tcp.as_raw_fd(),
                    events: sock_events,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.read_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: `pfds` points to 2 valid `pollfd` entries with live file descriptors.
            unsafe {
                let _ = libc::poll(pfds.as_mut_ptr(), 2, timeout_ms);
            }
        }
    }

    impl Drop for WakeReader {
        fn drop(&mut self) {
            // SAFETY: `self.read_fd` is exclusively owned by `WakeReader`.
            unsafe {
                libc::close(self.read_fd);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::AsRawSocket;
    use std::sync::Mutex;

    use crate::error::HttpError;

    const POLLRDNORM: i16 = 0x0100;
    const POLLWRNORM: i16 = 0x0010;

    #[repr(C)]
    struct WsaPollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fdarray: *mut WsaPollFd, fds: u32, timeout: i32) -> i32;
    }

    pub(in crate::client::h2) struct Waker {
        writer: Mutex<Option<TcpStream>>,
    }

    pub(in crate::client::h2) struct WakeReader {
        reader: TcpStream,
    }

    pub(in crate::client::h2) fn wake_pair() -> Result<(Waker, WakeReader), HttpError> {
        const MAX_ACCEPT_RETRIES: usize = 16;
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| HttpError::Io(format!("failed to bind HTTP/2 wake listener: {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| HttpError::Io(format!("failed to read HTTP/2 wake addr: {e}")))?;
        let writer = TcpStream::connect(addr)
            .map_err(|e| HttpError::Io(format!("failed to connect HTTP/2 wake pair: {e}")))?;
        let expected_peer = writer
            .local_addr()
            .map_err(|e| HttpError::Io(format!("failed to read HTTP/2 wake writer addr: {e}")))?;
        let mut reader = None;
        for _ in 0..MAX_ACCEPT_RETRIES {
            let (candidate, peer) = listener
                .accept()
                .map_err(|e| HttpError::Io(format!("failed to accept HTTP/2 wake pair: {e}")))?;
            if peer == expected_peer {
                reader = Some(candidate);
                break;
            }
            drop(candidate);
        }
        let Some(reader) = reader else {
            return Err(HttpError::Io(
                "failed to match loopback peer for HTTP/2 wake pair".into(),
            ));
        };
        let _ = writer.set_nodelay(true);
        let _ = reader.set_nodelay(true);
        writer
            .set_nonblocking(true)
            .map_err(|e| HttpError::Io(format!("failed to set wake writer nonblocking: {e}")))?;
        reader
            .set_nonblocking(true)
            .map_err(|e| HttpError::Io(format!("failed to set wake reader nonblocking: {e}")))?;
        Ok((
            Waker {
                writer: Mutex::new(Some(writer)),
            },
            WakeReader { reader },
        ))
    }

    impl Waker {
        pub(in crate::client::h2) fn wake(&self) {
            let mut guard = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref mut sock) = *guard {
                let _ = sock.write(&[1u8]);
            }
        }

        pub(in crate::client::h2) fn close(&self) {
            let _ = self
                .writer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
        }
    }

    impl Drop for Waker {
        fn drop(&mut self) {
            self.close();
        }
    }

    impl WakeReader {
        pub(in crate::client::h2) fn drain(&self) {
            let mut buf = [0u8; 64];
            let mut sock = &self.reader;
            loop {
                match sock.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }

        pub(in crate::client::h2) fn poll_socket(
            &self,
            tcp: &TcpStream,
            want_write: bool,
            timeout_ms: i32,
        ) {
            let sock_events = if want_write {
                POLLRDNORM | POLLWRNORM
            } else {
                POLLRDNORM
            };
            let mut pfds = [
                WsaPollFd {
                    fd: tcp.as_raw_socket() as usize,
                    events: sock_events,
                    revents: 0,
                },
                WsaPollFd {
                    fd: self.reader.as_raw_socket() as usize,
                    events: POLLRDNORM,
                    revents: 0,
                },
            ];
            // SAFETY: `pfds` points to 2 valid `WSAPOLLFD` entries backed by live Winsock handles.
            unsafe {
                let _ = WSAPoll(pfds.as_mut_ptr(), 2, timeout_ms);
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::net::TcpStream;
    use std::time::Duration;

    use crate::error::HttpError;

    pub(in crate::client::h2) struct Waker;
    pub(in crate::client::h2) struct WakeReader;

    pub(in crate::client::h2) fn wake_pair() -> Result<(Waker, WakeReader), HttpError> {
        Ok((Waker, WakeReader))
    }

    impl Waker {
        pub(in crate::client::h2) fn wake(&self) {}
        pub(in crate::client::h2) fn close(&self) {}
    }

    impl WakeReader {
        pub(in crate::client::h2) fn drain(&self) {}
        pub(in crate::client::h2) fn poll_socket(
            &self,
            _tcp: &TcpStream,
            _want_write: bool,
            timeout_ms: i32,
        ) {
            let sleep_ms = u64::try_from(timeout_ms.clamp(1, 5)).unwrap_or(1);
            std::thread::sleep(Duration::from_millis(sleep_ms));
        }
    }
}

pub(super) use imp::{WakeReader, Waker, wake_pair};
