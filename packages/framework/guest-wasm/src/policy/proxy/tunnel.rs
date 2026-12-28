//! An opaque CONNECT relay. It closes only when both directions have been idle for the
//! idle window, so a one-way stream such as server-sent events or a download stays open.
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_http::{SsrfPolicy, validate_resolved_addrs};
use socket2::{SockRef, TcpKeepalive};

use super::{Resolve, State, reject, request::Request};

/// Probe a silent peer well before the idle window ends, so a vanished peer fails fast.
const KEEPALIVE: Duration = Duration::from_secs(15);
/// A relay thread only copies through a stack buffer.
const RELAY_STACK: usize = 64 * 1024;

impl State {
    pub(super) fn tunnel(
        &self,
        mut client: &TcpStream,
        req: &Request<'_>,
        resolve: Resolve,
    ) -> io::Result<()> {
        let Some(target) = req.authority() else {
            return reject(client, "400 Bad Request");
        };
        let Ok(addrs) = resolve(&target.host, target.port) else {
            return reject(client, "502 Bad Gateway");
        };
        // A development origin is `http://`, its TLS tunnel `https://`: compare the authority.
        // Android does not distinguish an origin's 401 from a proxy challenge. Never allow a
        // TLS origin on the proxy's loopback host there.
        let dev = !cfg!(target_os = "android")
            && self.dev.as_ref().is_some_and(|url| {
                url.port == target.port && url.host.eq_ignore_ascii_case(&target.host)
            });
        let policy = if dev {
            SsrfPolicy::AllowLoopback
        } else {
            SsrfPolicy::BlockNonGlobal
        };
        if validate_resolved_addrs(&target.host, &addrs, policy).is_err() {
            return reject(client, "403 Forbidden");
        }
        for address in addrs.into_iter().take(8) {
            if self.stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            let Ok(server) = TcpStream::connect_timeout(&address, Duration::from_secs(5)) else {
                continue;
            };
            let server = Arc::new(server);
            if !self.track(&server, &self.upstreams) {
                return Ok(());
            }
            client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            // TLS is opaque. The browser continues to own certificate validation, SNI
            // and the original authority. Neither proxy credentials nor headers cross.
            return self.relay_both(client, &server);
        }
        reject(client, "502 Bad Gateway")
    }

    fn relay_both(&self, client: &TcpStream, server: &TcpStream) -> io::Result<()> {
        // Short reads let each direction notice a stop and the shared idle deadline.
        let poll = (self.idle / 4).clamp(Duration::from_millis(10), Duration::from_secs(1));
        for socket in [client, server] {
            socket.set_read_timeout(Some(poll))?;
            socket.set_write_timeout(Some(self.idle))?;
            SockRef::from(socket).set_tcp_keepalive(
                &TcpKeepalive::new()
                    .with_time(KEEPALIVE)
                    .with_interval(Duration::from_secs(5)),
            )?;
        }
        let activity = Activity::new();
        thread::scope(|scope| {
            let send = thread::Builder::new()
                .name("guest-relay".into())
                .stack_size(RELAY_STACK)
                .spawn_scoped(scope, || self.relay(client, server, &activity))?;
            let result = self.relay(server, client, &activity);
            // The upstream finished or failed: end the request direction too.
            let _ = client.shutdown(Shutdown::Both);
            let _ = server.shutdown(Shutdown::Both);
            let _ = send.join();
            result
        })
    }

    fn relay(&self, mut input: &TcpStream, mut output: &TcpStream, activity: &Activity) -> io::Result<()> {
        let mut buf = [0u8; 16 * 1024];
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            match input.read(&mut buf) {
                Ok(0) => {
                    // Half-close: the other direction may still be streaming.
                    let _ = output.shutdown(Shutdown::Write);
                    return Ok(());
                }
                Ok(n) => {
                    activity.touch();
                    output.write_all(&buf[..n])?;
                    activity.touch();
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if activity.idle() >= self.idle {
                        let _ = output.shutdown(Shutdown::Both);
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let _ = output.shutdown(Shutdown::Both);
                    return Err(e);
                }
            }
        }
    }
}

/// The last time either direction moved a byte, shared by both relay threads.
struct Activity {
    epoch: Instant,
    last: AtomicU64,
}

impl Activity {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            last: AtomicU64::new(0),
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn touch(&self) {
        self.last.fetch_max(self.now(), Ordering::AcqRel);
    }

    fn idle(&self) -> Duration {
        Duration::from_millis(self.now().saturating_sub(self.last.load(Ordering::Acquire)))
    }
}
