//! Pooled HTTP/1.1 keep-alive connections (`TcpStream` and optional `rustls` TLS) with
//! per-host idle caps, idle TTL eviction, peer liveness checks, and strict SSRF preservation.

use std::collections::{HashMap, VecDeque};
use std::io::{self, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::proxy::ProxyEndpoint;
use crate::ssrf::{SchemePolicy, SsrfPolicy, is_ip_allowed, is_loopback_ip};

/// Default maximum idle connections retained per `(scheme, host, port, tls_key)` origin.
pub const DEFAULT_MAX_IDLE_PER_HOST: usize = 6;
/// Default maximum total idle connections across all origins in one pool.
pub const DEFAULT_MAX_IDLE_TOTAL: usize = 64;
/// Default idle TTL for pooled HTTP/1.1 keep-alive connections (`60 s`).
pub const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(60);

/// Pool lookup key isolating plaintext/TLS, host, port, TLS configuration, and proxy.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PoolKey {
    pub is_https: bool,
    pub host_lower: String,
    pub port: u16,
    pub tls_cfg_key: u64,
    pub proxy: Option<ProxyEndpoint>,
}

impl PoolKey {
    #[must_use]
    pub(crate) fn new(
        is_https: bool,
        host: &str,
        port: u16,
        tls_cfg_key: u64,
        proxy: Option<ProxyEndpoint>,
    ) -> Self {
        Self {
            is_https,
            host_lower: crate::url::lowercase_key(host),
            port,
            tls_cfg_key,
            proxy,
        }
    }
}

/// Owned HTTP/1.1 transport stream (plaintext TCP or `rustls` TLS over TCP) that can be
/// parked inside [`ConnectionPool`] across keep-alive requests without lifetime coupling.
pub(crate) enum TransportStream {
    Plain(TcpStream),
    #[cfg(feature = "https")]
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl TransportStream {
    pub(crate) fn tcp_ref(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            #[cfg(feature = "https")]
            Self::Tls(tls) => &tls.sock,
        }
    }

    /// Returns `true` when TLS ALPN negotiated HTTP/2 (`"h2"`).
    pub(crate) fn negotiated_h2(&self) -> bool {
        match self {
            Self::Plain(_) => false,
            #[cfg(feature = "https")]
            Self::Tls(tls) => tls.conn.alpn_protocol() == Some(b"h2"),
        }
    }

    /// Returns `true` when the TLS layer has buffered outbound records ready to flush.
    pub(crate) fn wants_write(&self) -> bool {
        match self {
            Self::Plain(_) => false,
            #[cfg(feature = "https")]
            Self::Tls(tls) => tls.conn.wants_write(),
        }
    }

    /// Reads decrypted bytes without blocking; drains buffered TLS plaintext before reading from the socket.
    pub(crate) fn read_nonblocking(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            #[cfg(feature = "https")]
            Self::Tls(tls) => loop {
                match tls.conn.reader().read(buf) {
                    Ok(n) => return Ok(n),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e),
                }
                match tls.conn.read_tls(&mut tls.sock) {
                    Ok(0) => {
                        tls.conn
                            .process_new_packets()
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                        return match tls.conn.reader().read(buf) {
                            Ok(n) => Ok(n),
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(io::Error::new(
                                io::ErrorKind::UnexpectedEof,
                                "TLS peer closed connection without close_notify",
                            )),
                            Err(e) => Err(e),
                        };
                    }
                    Ok(_) => {
                        tls.conn
                            .process_new_packets()
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    }
                    Err(e) => return Err(e),
                }
            },
        }
    }

    /// Writes bytes without blocking, flushing pending TLS ciphertext first for backpressure.
    pub(crate) fn write_nonblocking(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            #[cfg(feature = "https")]
            Self::Tls(tls) => {
                if tls.conn.wants_write() {
                    flush_tls_nonblocking(tls)?;
                }
                let n = tls.conn.writer().write(buf)?;
                let _ = flush_tls_nonblocking(tls);
                Ok(n)
            }
        }
    }

    /// Flushes any buffered TLS ciphertext to the non-blocking socket.
    pub(crate) fn flush_nonblocking(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            #[cfg(feature = "https")]
            Self::Tls(tls) => flush_tls_nonblocking(tls),
        }
    }

    /// Checks whether the underlying TCP socket is still open (not closed/reset by peer).
    pub(crate) fn is_socket_alive(&self) -> bool {
        let tcp = self.tcp_ref();
        let _ = tcp.set_nonblocking(true);
        let mut probe = [0u8; 1];
        let alive = match tcp.peek(&mut probe) {
            Ok(0) => false, // Graceful EOF from peer.
            Ok(_) => {
                // Plaintext idle sockets should not have unsolicited unread bytes; TLS 1.3 may
                // carry a NewSessionTicket post-handshake message.
                !matches!(self, Self::Plain(_))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => true,
            Err(_) => false,
        };
        let _ = tcp.set_nonblocking(false);
        alive
    }
}

#[cfg(feature = "https")]
fn flush_tls_nonblocking(
    tls: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
) -> io::Result<()> {
    while tls.conn.wants_write() {
        match tls.conn.write_tls(&mut tls.sock) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "TLS socket closed while flushing",
                ));
            }
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

impl Read for TransportStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            #[cfg(feature = "https")]
            Self::Tls(tls) => tls.read(buf),
        }
    }
}

impl Write for TransportStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            #[cfg(feature = "https")]
            Self::Tls(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            #[cfg(feature = "https")]
            Self::Tls(tls) => tls.flush(),
        }
    }
}

/// One pooled keep-alive connection with its retained `BufReader`, validated peer `SocketAddr`,
/// and last-used timestamp.
pub(crate) struct PooledConn {
    pub reader: BufReader<TransportStream>,
    pub remote_addr: SocketAddr,
    pub parked_at: Instant,
}

impl PooledConn {
    pub(crate) fn new(stream: TransportStream, remote_addr: SocketAddr) -> Self {
        Self {
            reader: BufReader::with_capacity(8192, stream),
            remote_addr,
            parked_at: Instant::now(),
        }
    }

    pub(crate) fn is_usable(&self, ttl: Duration) -> bool {
        if self.parked_at.elapsed() >= ttl {
            return false;
        }
        // Any unread decrypted HTTP bytes remaining in BufReader (Plain or Tls) indicate
        // desynced framing and must never be reused across requests.
        if !self.reader.buffer().is_empty() {
            return false;
        }
        self.reader.get_ref().is_socket_alive()
    }
}

struct PoolInner {
    buckets: HashMap<PoolKey, VecDeque<PooledConn>>,
    total_idle: usize,
    max_idle_per_host: usize,
    max_idle_total: usize,
    idle_ttl: Duration,
}

/// Thread-safe HTTP/1.1 connection pool shared across requests on an [`crate::HttpClient`]
/// or HTTP session.
pub(crate) struct ConnectionPool {
    inner: Mutex<PoolInner>,
}

impl core::fmt::Debug for ConnectionPool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("ConnectionPool")
            .field("origins", &st.buckets.len())
            .field("total_idle", &st.total_idle)
            .field("max_idle_per_host", &st.max_idle_per_host)
            .field("idle_ttl", &st.idle_ttl)
            .finish()
    }
}

impl Default for ConnectionPool {
    fn default() -> Self {
        Self::new(
            DEFAULT_MAX_IDLE_PER_HOST,
            DEFAULT_MAX_IDLE_TOTAL,
            DEFAULT_IDLE_TTL,
        )
    }
}

impl ConnectionPool {
    #[must_use]
    pub(crate) fn new(max_idle_per_host: usize, max_idle_total: usize, idle_ttl: Duration) -> Self {
        Self {
            inner: Mutex::new(PoolInner {
                buckets: HashMap::new(),
                total_idle: 0,
                max_idle_per_host,
                max_idle_total,
                idle_ttl,
            }),
        }
    }

    /// Checks out the freshest healthy idle connection matching `key` whose peer IP satisfies
    /// `ssrf_policy` and `scheme_policy`.
    pub(crate) fn take(
        &self,
        key: &PoolKey,
        ssrf_policy: SsrfPolicy,
        scheme_policy: SchemePolicy,
    ) -> Option<PooledConn> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        let ttl = st.idle_ttl;
        let bucket = st.buckets.get_mut(key)?;
        let mut chosen = None;
        while let Some(conn) = bucket.pop_back() {
            st.total_idle = st.total_idle.saturating_sub(1);
            let ip = conn.remote_addr.ip();
            let ip_ok = is_ip_allowed(ip, ssrf_policy)
                && (key.is_https
                    || scheme_policy != SchemePolicy::HttpsOrLoopbackHttp
                    || is_loopback_ip(ip));
            if ip_ok && conn.is_usable(ttl) {
                chosen = Some(conn);
                break;
            }
        }
        if bucket.is_empty() {
            st.buckets.remove(key);
        }
        chosen
    }

    /// Parks a clean keep-alive connection back into the pool, evicting expired or oldest idle
    /// entries when configured caps are reached.
    pub(crate) fn put(&self, key: PoolKey, mut conn: PooledConn) {
        if !conn.reader.buffer().is_empty() {
            return;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        if st.max_idle_per_host == 0 || st.max_idle_total == 0 {
            return;
        }
        conn.parked_at = Instant::now();
        let ttl = st.idle_ttl;

        // Prune expired entries in this bucket first.
        let max_per_host = st.max_idle_per_host;
        let max_total = st.max_idle_total;
        {
            let bucket = st.buckets.entry(key.clone()).or_default();
            let before = bucket.len();
            bucket.retain(|c| c.parked_at.elapsed() < ttl);
            let pruned = before - bucket.len();
            st.total_idle = st.total_idle.saturating_sub(pruned);
            while bucket.len() >= max_per_host {
                if bucket.pop_front().is_some() {
                    st.total_idle = st.total_idle.saturating_sub(1);
                }
            }
        }

        // Enforce global idle socket ceiling by evicting the oldest entry across buckets.
        while st.total_idle >= max_total {
            let oldest_key = st
                .buckets
                .iter()
                .filter_map(|(k, q)| q.front().map(|c| (k.clone(), c.parked_at)))
                .min_by_key(|(_, ts)| *ts)
                .map(|(k, _)| k);
            let Some(evict_key) = oldest_key else {
                break;
            };
            if let Some(q) = st.buckets.get_mut(&evict_key) {
                if q.pop_front().is_some() {
                    st.total_idle = st.total_idle.saturating_sub(1);
                }
                if q.is_empty() {
                    st.buckets.remove(&evict_key);
                }
            }
        }

        st.buckets.entry(key).or_default().push_back(conn);
        st.total_idle += 1;
    }

    /// Drops all idle connections held by this pool.
    pub(crate) fn clear(&self) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.buckets.clear();
        st.total_idle = 0;
    }

    /// Returns the number of currently parked idle connections.
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn idle_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total_idle
    }
}
