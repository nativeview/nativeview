//! DNS resolution, SSRF validation, interruptible TCP dialing, TLS handshake, and socket slicing.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::connect::connect_interruptible;
use crate::error::HttpError;
use crate::framing::{IoGuard, downcast_http_io_err};
use crate::pool::{PooledConn, TransportStream};
use crate::proxy::{ProxyEndpoint, ProxyProtocol, open_tunnel};
use crate::session::metrics::{MetricsTracker, elapsed_u32};
use crate::ssrf::{SchemePolicy, is_loopback_ip, validate_resolved_addrs};
use crate::url::ParsedUrl;

use super::HttpClient;

impl HttpClient {
    pub(super) fn dial_connection(
        &self,
        parsed: &ParsedUrl,
        proxy: Option<&ProxyEndpoint>,
        connect_timeout: Duration,
        guard: IoGuard<'_>,
        metrics: &mut MetricsTracker,
    ) -> Result<(PooledConn, Option<ProxyEndpoint>), HttpError> {
        // Handshakes are part of connecting, so a silent peer fails within that budget even when
        // the request itself has no total deadline.
        let handshake = || IoGuard {
            deadline: guard.deadline.min(Instant::now() + connect_timeout),
            ..guard
        };
        let (tcp, remote_addr, resolved_proxy) = match proxy {
            None => {
                let (tcp, addr) = self.connect_to(
                    &parsed.host,
                    parsed.port,
                    Some(parsed),
                    connect_timeout,
                    guard,
                    metrics,
                )?;
                (tcp, addr, None)
            }
            Some(original) => {
                let mut proxy = std::borrow::Cow::Borrowed(original);
                let mut attempts = 0;
                loop {
                    let (mut tcp, addr) = self.connect_to(
                        &proxy.host,
                        proxy.port,
                        None,
                        connect_timeout,
                        guard,
                        metrics,
                    )?;
                    if (parsed.is_https || proxy.protocol == ProxyProtocol::Socks5)
                        && let Some(headers) = open_tunnel(&mut tcp, &proxy, parsed, handshake())?
                    {
                        drop(tcp);
                        let Some(c) = self.auth.answer(
                            crate::platform::Asker::Proxy,
                            (&proxy.host, proxy.port),
                            &headers,
                            &mut attempts,
                            guard,
                        )?
                        else {
                            return Err(crate::proxy::refused("HTTP 407"));
                        };
                        proxy.to_mut().credentials = Some((c.username, c.password));
                        continue;
                    }
                    break (tcp, addr, Some(proxy.into_owned()));
                }
            }
        };
        let transport = if parsed.is_https {
            self.wrap_tls(tcp, &parsed.host, handshake(), metrics)?
        } else {
            TransportStream::Plain(tcp)
        };
        Ok((PooledConn::new(transport, remote_addr), resolved_proxy))
    }

    /// Connects to `host:port`, applying the address policies when it is the request's `target`
    /// rather than a proxy.
    fn connect_to(
        &self,
        host: &str,
        port: u16,
        target: Option<&ParsedUrl>,
        connect_timeout: Duration,
        guard: IoGuard<'_>,
        metrics: &mut MetricsTracker,
    ) -> Result<(TcpStream, SocketAddr), HttpError> {
        guard.check()?;
        let dns_start = Instant::now();
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| HttpError::Io(format!("DNS resolution failed for '{host}': {e}")))?
            .collect();
        metrics.add_dns_ms(elapsed_u32(dns_start));

        if let Some(target) = target {
            validate_resolved_addrs(host, &addrs, self.config.ssrf_policy)?;
            if !target.is_https && self.config.scheme_policy == SchemePolicy::HttpsOrLoopbackHttp {
                for addr in &addrs {
                    if !is_loopback_ip(addr.ip()) {
                        return Err(HttpError::SchemeBlocked(format!(
                            "plaintext http:// resolved '{host}' to non-loopback address {}",
                            addr.ip()
                        )));
                    }
                }
            }
        }

        let mut last_err = None;
        for addr in addrs {
            guard.check()?;
            let conn_start = Instant::now();
            match connect_interruptible(addr, connect_timeout, guard.deadline, guard.cancel) {
                Ok(stream) => {
                    metrics.add_connect_ms(elapsed_u32(conn_start));
                    let _ = stream.set_nodelay(true);
                    configure_tcp_slice(&stream, guard);
                    return Ok((stream, addr));
                }
                Err(err) => {
                    if let Some(http_err) = downcast_http_io_err(&err) {
                        return Err(http_err);
                    }
                    if guard.cancel.load(Ordering::Acquire) {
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
                    host, port
                )));
            }
            return Err(HttpError::Io(format!(
                "TCP connect to {}:{} failed: {err}",
                host, port
            )));
        }
        Err(HttpError::Io(format!(
            "TCP connect to {}:{} failed: no resolved addresses",
            host, port
        )))
    }

    #[cfg(feature = "https")]
    fn wrap_tls(
        &self,
        tcp: TcpStream,
        host: &str,
        guard: IoGuard<'_>,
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
            guard
                .retry(|| {
                    conn.complete_io(&mut tcp).map_err(|io_err| {
                        if let Some(pin_host) = super::tls::extract_pin_mismatch(&io_err) {
                            crate::framing::wrap_http_io_err(HttpError::CertificatePinMismatch {
                                host: pin_host,
                            })
                        } else {
                            io_err
                        }
                    })
                })
                .map_err(|err| match err {
                    HttpError::Io(e) => HttpError::Io(format!("TLS handshake failed: {e}")),
                    other => other,
                })?;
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
        _guard: IoGuard<'_>,
        _metrics: &mut MetricsTracker,
    ) -> Result<TransportStream, HttpError> {
        Err(HttpError::UnsupportedHttps)
    }
}

pub(super) fn configure_socket_slice(stream: &TransportStream, guard: IoGuard<'_>) {
    configure_tcp_slice(stream.tcp_ref(), guard);
}

/// Bounds blocking socket calls so [`IoGuard::retry`] regularly observes its limits.
fn configure_tcp_slice(tcp: &TcpStream, guard: IoGuard<'_>) {
    const MAX_SLICE: Duration = Duration::from_millis(100);
    let slice = guard
        .deadline
        .saturating_duration_since(Instant::now())
        .min(guard.idle_timeout.unwrap_or(MAX_SLICE))
        .clamp(Duration::from_millis(1), MAX_SLICE);
    let _ = tcp.set_read_timeout(Some(slice));
    let _ = tcp.set_write_timeout(Some(slice));
}
