//! One hop of a request: over a pooled or fresh socket, or through the platform's HTTP stack.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::time::Duration;

use crate::error::HttpError;
use crate::framing::{
    ExchangeParams, IoGuard, ParsedResponseHead, RawResponse, WireRead, is_idempotent_method,
    read_body, send_and_read_head,
};
use crate::platform::PlatformBody;
use crate::pool::{ConnectionPool, PoolKey, PooledConn, TransportStream};
use crate::session::metrics::MetricsTracker;
use crate::streaming::body::PreparedBody;

use super::HttpClient;
use super::dial::configure_socket_slice;

pub(crate) type UploadProgress<'a> = dyn FnMut(u64, Option<u64>) + 'a;

/// What a response body is read from.
pub(crate) enum Carrier {
    Socket {
        conn: PooledConn,
        pool: Arc<ConnectionPool>,
        key: PoolKey,
    },
    Platform(PlatformBody),
    /// A response from the HTTP cache.
    Stored(io::Cursor<Vec<u8>>),
}

impl Carrier {
    /// Keeps the connection for later requests. The body must have been read to its end; the
    /// platform manages its connections itself.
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
            Self::Platform(body) => body.read(buf),
            Self::Stored(body) => body.read(buf),
        }
    }
}

impl BufRead for Carrier {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self {
            Self::Socket { conn, .. } => conn.reader.fill_buf(),
            Self::Platform(body) => body.fill_buf(),
            Self::Stored(body) => body.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Socket { conn, .. } => conn.reader.consume(amount),
            Self::Platform(body) => body.consume(amount),
            Self::Stored(body) => body.consume(amount),
        }
    }
}

impl WireRead for Carrier {
    fn read_within(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        match self {
            Self::Socket { conn, .. } => conn.reader.read_within(buf, guard),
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
            let (head, carrier) =
                self.on_socket(&request, connect_timeout, metrics, |reader, metrics| {
                    let progress = on_upload_progress.as_mut().map(|f| &mut **f as _);
                    send_and_read_head(reader, &request, metrics, progress)
                })?;
            if !attempts.retry(&self.auth, params, &head)? {
                return Ok((head, carrier, attempts.authenticated()));
            }
        }
    }

    /// Runs `exchange` on a pooled connection, or on a fresh one when there is none or the server
    /// had closed it.
    fn on_socket<T>(
        &self,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        mut exchange: impl FnMut(
            &mut BufReader<TransportStream>,
            &mut MetricsTracker,
        ) -> Result<T, HttpError>,
    ) -> Result<(T, Carrier), HttpError> {
        let target = params.parsed;
        let key = PoolKey::new(
            target.is_https,
            &target.host,
            target.port,
            self.tls_config_key(),
            params.proxy.cloned(),
        );
        let carrier = |conn, key| Carrier::Socket {
            conn,
            pool: Arc::clone(&self.pool),
            key,
        };
        if let Some(mut pooled) =
            self.pool
                .take(&key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), params.guard);
            metrics.set_reused_connection(true);
            metrics.set_remote_addr(pooled.remote_addr);
            match exchange(&mut pooled.reader, metrics) {
                Ok(result) => return Ok((result, carrier(pooled, key))),
                Err(err) if can_repeat(params) && is_stale_pool_error(&err) => {}
                Err(err) => return Err(err),
            }
        }
        let mut fresh =
            self.dial_connection(target, params.proxy, connect_timeout, params.guard, metrics)?;
        metrics.set_reused_connection(false);
        metrics.set_remote_addr(fresh.remote_addr);
        let result = exchange(&mut fresh.reader, metrics)?;
        Ok((result, carrier(fresh, key)))
    }
}

fn is_stale_pool_error(err: &HttpError) -> bool {
    matches!(err, HttpError::Io(_))
        || matches!(err, HttpError::MalformedResponse(msg) if msg.contains("empty HTTP response"))
}
