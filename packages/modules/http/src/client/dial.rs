//! DNS resolution, SSRF validation, interruptible TCP dialing, TLS handshake, and socket slicing.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::connect::connect_interruptible;
use crate::error::HttpError;
use crate::framing::downcast_http_io_err;
use crate::pool::{PooledConn, TransportStream};
use crate::session::metrics::{MetricsTracker, elapsed_u32};
use crate::ssrf::{SchemePolicy, is_loopback_ip, validate_resolved_addrs};
use crate::url::ParsedUrl;

use super::HttpClient;

impl HttpClient {
    pub(super) fn dial_connection(
        &self,
        parsed: &ParsedUrl,
        connect_timeout: Duration,
        read_timeout: Option<Duration>,
        deadline: Instant,
        cancel: &AtomicBool,
        metrics: &mut MetricsTracker,
    ) -> Result<PooledConn, HttpError> {
        let (tcp, remote_addr) = self.resolve_and_connect(
            parsed,
            connect_timeout,
            read_timeout,
            deadline,
            cancel,
            metrics,
        )?;
        let transport = if parsed.is_https {
            self.wrap_tls(tcp, &parsed.host, deadline, cancel, metrics)?
        } else {
            TransportStream::Plain(tcp)
        };
        Ok(PooledConn::new(transport, remote_addr))
    }

    fn resolve_and_connect(
        &self,
        parsed: &ParsedUrl,
        connect_timeout: Duration,
        read_timeout: Option<Duration>,
        deadline: Instant,
        cancel: &AtomicBool,
        metrics: &mut MetricsTracker,
    ) -> Result<(TcpStream, SocketAddr), HttpError> {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let dns_start = Instant::now();
        let addrs: Vec<SocketAddr> = (parsed.host.as_str(), parsed.port)
            .to_socket_addrs()
            .map_err(|e| HttpError::Io(format!("DNS resolution failed for '{}': {e}", parsed.host)))?
            .collect();
        metrics.add_dns_ms(elapsed_u32(dns_start));

        validate_resolved_addrs(&parsed.host, &addrs, self.config.ssrf_policy)?;
        if !parsed.is_https && self.config.scheme_policy == SchemePolicy::HttpsOrLoopbackHttp {
            for addr in &addrs {
                if !is_loopback_ip(addr.ip()) {
                    return Err(HttpError::SchemeBlocked(format!(
                        "plaintext http:// resolved '{}' to non-loopback address {}",
                        parsed.host,
                        addr.ip()
                    )));
                }
            }
        }

        let mut last_err = None;
        for addr in addrs {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(HttpError::Timeout("HTTP connect deadline exceeded".into()));
            }
            let conn_start = Instant::now();
            match connect_interruptible(addr, connect_timeout, deadline, cancel) {
                Ok(stream) => {
                    metrics.add_connect_ms(elapsed_u32(conn_start));
                    let _ = stream.set_nodelay(true);
                    configure_tcp_slice(&stream, deadline, read_timeout);
                    return Ok((stream, addr));
                }
                Err(err) => {
                    if let Some(http_err) = downcast_http_io_err(&err) {
                        return Err(http_err);
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Err(HttpError::Cancelled);
                    }
                    last_err = Some(err);
                }
            }
        }

        if let Some(err) = last_err {
            if matches!(
                err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) {
                return Err(HttpError::Timeout(format!(
                    "TCP connect to {}:{} timed out: {err}",
                    parsed.host, parsed.port
                )));
            }
            return Err(HttpError::Io(format!(
                "TCP connect to {}:{} failed: {err}",
                parsed.host, parsed.port
            )));
        }
        Err(HttpError::Io(format!(
            "TCP connect to {}:{} failed: no resolved addresses",
            parsed.host, parsed.port
        )))
    }

    #[cfg(feature = "https")]
    fn wrap_tls(
        &self,
        tcp: TcpStream,
        host: &str,
        deadline: Instant,
        cancel: &AtomicBool,
        metrics: &mut MetricsTracker,
    ) -> Result<TransportStream, HttpError> {
        use std::sync::Arc;
        let tls_start = Instant::now();
        let cfg = match self.config.tls_config {
            Some(ref custom) => Arc::clone(custom),
            None => super::tls::default_tls_config()?,
        };
        let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
            .map_err(|_| HttpError::InvalidUrl(format!("invalid TLS SNI host '{host}'")))?;
        let mut conn = rustls::ClientConnection::new(cfg, server_name)
            .map_err(|e| HttpError::Io(format!("TLS init failed: {e}")))?;
        let mut tcp = tcp;
        while conn.is_handshaking() {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(HttpError::Timeout("TLS handshake deadline exceeded".into()));
            }
            match conn.complete_io(&mut tcp) {
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(HttpError::Io(format!("TLS handshake failed: {e}"))),
            }
        }
        metrics.add_tls_ms(elapsed_u32(tls_start));
        Ok(TransportStream::Tls(Box::new(rustls::StreamOwned::new(
            conn, tcp,
        ))))
    }

    #[cfg(not(feature = "https"))]
    fn wrap_tls(
        &self,
        _tcp: TcpStream,
        _host: &str,
        _deadline: Instant,
        _cancel: &AtomicBool,
        _metrics: &mut MetricsTracker,
    ) -> Result<TransportStream, HttpError> {
        Err(HttpError::UnsupportedHttps)
    }
}

pub(super) fn configure_socket_slice(
    stream: &TransportStream,
    deadline: Instant,
    read_timeout: Option<Duration>,
) {
    configure_tcp_slice(stream.tcp_ref(), deadline, read_timeout);
}

fn configure_tcp_slice(tcp: &TcpStream, deadline: Instant, read_timeout: Option<Duration>) {
    let rem = deadline
        .checked_duration_since(Instant::now())
        .unwrap_or(Duration::from_millis(1));
    let max_slice = read_timeout.map_or(Duration::from_millis(100), |rt| {
        rt.min(Duration::from_millis(100))
    });
    let slice = rem.min(max_slice).max(Duration::from_millis(1));
    let _ = tcp.set_read_timeout(Some(slice));
    let _ = tcp.set_write_timeout(Some(slice));
}
