//! One hop of a request: over a pooled or fresh socket, or through the platform's HTTP stack.

use std::io::{self, BufRead, Read};
use std::sync::Arc;
use std::time::Duration;

use crate::error::HttpError;
use crate::framing::{
    ExchangeParams, IoGuard, ParsedResponseHead, RawResponse, WireRead, is_idempotent_method,
    read_body, send_and_read_head,
};
use crate::platform::PlatformBody;
use crate::pool::{ConnectionPool, PoolKey, PooledConn};
use crate::session::metrics::MetricsTracker;
use crate::streaming::body::PreparedBody;

use super::HttpClient;
use super::dial::configure_socket_slice;
use super::h2::{self, H2Conn, H2ExchangeError, H2StreamBody};

pub(crate) type UploadProgress<'a> = dyn FnMut(u64, Option<u64>) + 'a;

/// How many new HTTP/2 connections may refuse a request before the refusal is reported.
const MAX_REFUSING_CONNECTIONS: usize = 3;

/// What a response body is read from.
pub(crate) enum Carrier {
    Socket {
        conn: PooledConn,
        pool: Arc<ConnectionPool>,
        key: PoolKey,
    },
    H2(H2StreamBody),
    Platform(PlatformBody),
    /// A response from the HTTP cache.
    Stored(io::Cursor<Vec<u8>>),
}

impl Carrier {
    /// Keeps the connection for later requests. The body must have been read to its end; the
    /// platform and HTTP/2 pools manage their connections themselves.
    pub(crate) fn recycle(self) {
        if let Self::Socket { conn, pool, key } = self {
            pool.put(key, conn);
        }
    }
}

impl Read for Carrier {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Socket { conn, .. } => conn.reader.read(buf),
            Self::H2(body) => body.read(buf),
            Self::Platform(body) => body.read(buf),
            Self::Stored(body) => body.read(buf),
        }
    }
}

impl BufRead for Carrier {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self {
            Self::Socket { conn, .. } => conn.reader.fill_buf(),
            Self::H2(body) => body.fill_buf(),
            Self::Platform(body) => body.fill_buf(),
            Self::Stored(body) => body.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Socket { conn, .. } => conn.reader.consume(amount),
            Self::H2(body) => body.consume(amount),
            Self::Platform(body) => body.consume(amount),
            Self::Stored(body) => body.consume(amount),
        }
    }
}

impl WireRead for Carrier {
    fn read_within(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        match self {
            Self::Socket { conn, .. } => conn.reader.read_within(buf, guard),
            Self::H2(body) => body.read_within(buf, guard),
            Self::Platform(body) => body.read_within(buf, guard),
            Self::Stored(body) => Ok(body.read(buf).unwrap_or(0)),
        }
    }
}

/// Whether the request can be sent again after its connection turned out to be closed.
pub(crate) fn can_repeat(params: &ExchangeParams<'_>) -> bool {
    is_idempotent_method(params.method_str)
        && matches!(params.body, PreparedBody::Empty | PreparedBody::Bytes(_))
}

impl HttpClient {
    /// Sends the request and reads the whole response.
    pub(super) fn hop_buffered(
        &self,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        on_upload_progress: Option<&mut UploadProgress<'_>>,
    ) -> Result<(RawResponse, bool), HttpError> {
        let (head, mut carrier, authenticated) =
            self.hop_head(params, connect_timeout, metrics, on_upload_progress)?;
        let raw = read_body(&mut carrier, head, params, metrics)?;
        if raw.keep_alive && params.keep_alive {
            carrier.recycle();
        }
        Ok((raw, authenticated))
    }

    /// Keep a refused body available on decline. When retrying, drop its unread
    /// connection so no subsequent request can see the previous response.
    pub(super) fn hop_head(
        &self,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        mut on_upload_progress: Option<&mut UploadProgress<'_>>,
    ) -> Result<(ParsedResponseHead, Carrier, bool), HttpError> {
        if let Some(platform) = &self.platform {
            let route = self.route(params.parsed)?;
            let (head, body, authenticated) = platform.exchange(
                params,
                route,
                self.config.scheme_policy,
                connect_timeout,
                metrics,
                on_upload_progress,
            )?;
            return Ok((head, Carrier::Platform(body), authenticated));
        }
        let mut attempts = super::auth::Attempts::new(params);
        loop {
            let request = ExchangeParams {
                headers: &attempts.headers,
                proxy: attempts.proxy.as_deref(),
                ..*params
            };
            let (head, carrier) = self.exchange_on_transport(
                &request,
                connect_timeout,
                metrics,
                on_upload_progress.as_mut().map(|f| &mut **f as _),
            )?;
            if !attempts.retry(&self.auth, params, &head)? {
                return Ok((head, carrier, attempts.authenticated()));
            }
        }
    }

    /// Runs one HTTP/2 or HTTP/1.1 exchange on a pooled or freshly dialed connection.
    fn exchange_on_transport(
        &self,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        mut on_upload_progress: Option<&mut UploadProgress<'_>>,
    ) -> Result<(ParsedResponseHead, Carrier), HttpError> {
        let target = params.parsed;
        let key = PoolKey::new(
            target.is_https,
            &target.host,
            target.port,
            self.tls_config_key(),
            params.proxy.cloned(),
        );
        let h1_carrier = |conn, key| Carrier::Socket {
            conn,
            pool: Arc::clone(&self.pool),
            key,
        };

        // 1. Reuse an active multiplexed HTTP/2 connection if available.
        if let Some(h2_conn) =
            self.h2_pool
                .get(&key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            metrics.set_reused_connection(true);
            metrics.set_remote_addr(h2_conn.remote_addr());
            match h2::exchange_head(
                &h2_conn,
                params,
                metrics,
                on_upload_progress.as_mut().map(|f| &mut **f as _),
            ) {
                Ok((head, body)) => return Ok((head, Carrier::H2(body))),
                Err(H2ExchangeError::Refused(_)) => {}
                // The connection broke, as it does after the device slept.
                Err(H2ExchangeError::Failed(HttpError::Io(_)))
                    if can_repeat(params) && !h2_conn.is_alive() => {}
                Err(err) => return Err(err.into()),
            }
        }

        // 2. Reuse an idle HTTP/1.1 keep-alive connection if available.
        if let Some(mut pooled) =
            self.pool
                .take(&key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), params.guard);
            metrics.set_reused_connection(true);
            metrics.set_remote_addr(pooled.remote_addr);
            match send_and_read_head(
                &mut pooled.reader,
                params,
                metrics,
                on_upload_progress.as_mut().map(|f| &mut **f as _),
            ) {
                Ok(result) => return Ok((result, h1_carrier(pooled, key))),
                Err(err) if can_repeat(params) && is_stale_pool_error(&err) => {}
                Err(err) => return Err(err),
            }
        }

        // 3. Dial a fresh connection; upgrade to multiplexed HTTP/2 when TLS ALPN negotiated "h2".
        let mut refusals = 0;
        loop {
            let (mut fresh, resolved_proxy) =
                self.dial_connection(target, params.proxy, connect_timeout, params.guard, metrics)?;
            let pool_key = PoolKey::new(
                target.is_https,
                &target.host,
                target.port,
                self.tls_config_key(),
                resolved_proxy,
            );
            metrics.set_reused_connection(false);
            metrics.set_remote_addr(fresh.remote_addr);
            if !fresh.reader.get_ref().negotiated_h2() {
                let head = send_and_read_head(
                    &mut fresh.reader,
                    params,
                    metrics,
                    on_upload_progress.as_mut().map(|f| &mut **f as _),
                )?;
                return Ok((head, h1_carrier(fresh, pool_key)));
            }
            let remote_addr = fresh.remote_addr;
            let transport = fresh.reader.into_inner();
            let h2_conn = H2Conn::connect(transport, remote_addr, self.config.pool_idle_ttl)?;
            if params.keep_alive {
                self.h2_pool.insert(pool_key, Arc::clone(&h2_conn));
            }
            match h2::exchange_head(
                &h2_conn,
                params,
                metrics,
                on_upload_progress.as_mut().map(|f| &mut **f as _),
            ) {
                Ok((head, body)) => return Ok((head, Carrier::H2(body))),
                Err(H2ExchangeError::Refused(_)) if refusals + 1 < MAX_REFUSING_CONNECTIONS => {
                    refusals += 1;
                }
                Err(err) => return Err(err.into()),
            }
        }
    }
}

fn is_stale_pool_error(err: &HttpError) -> bool {
    matches!(err, HttpError::Io(_))
        || matches!(err, HttpError::MalformedResponse(msg) if msg.contains("empty HTTP response"))
}
