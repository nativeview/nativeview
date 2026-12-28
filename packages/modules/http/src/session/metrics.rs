//! Per-phase [`HttpTransactionMetrics`] timing tracker and W3C `traceparent` / `baggage`
//! distributed tracing header propagation.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::DurationMs;
use nativeview_hash::xxh64;

use crate::spec::{HttpHeader, HttpProtocol, HttpTransactionMetrics};

static TRACE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Accumulates per-phase timings across an HTTP transaction.
#[derive(Debug, Clone)]
pub struct MetricsTracker {
    started_at: Instant,
    dns_ms: DurationMs,
    connect_ms: DurationMs,
    tls_ms: DurationMs,
    request_send_ms: DurationMs,
    ttfb_ms: DurationMs,
    body_read_started: Option<Instant>,
    response_read_ms: DurationMs,
    protocol: HttpProtocol,
    reused_connection: bool,
    proxy_used: bool,
    request_wire_bytes: u64,
    remote_ip: Option<String>,
}

impl Default for MetricsTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsTracker {
    /// Starts timing a new HTTP transaction.
    #[must_use]
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            dns_ms: DurationMs::ZERO,
            connect_ms: DurationMs::ZERO,
            tls_ms: DurationMs::ZERO,
            request_send_ms: DurationMs::ZERO,
            ttfb_ms: DurationMs::ZERO,
            body_read_started: None,
            response_read_ms: DurationMs::ZERO,
            protocol: HttpProtocol::Http11,
            reused_connection: false,
            proxy_used: false,
            request_wire_bytes: 0,
            remote_ip: None,
        }
    }

    pub(crate) fn add_dns_ms(&mut self, ms: u32) {
        self.dns_ms = DurationMs(self.dns_ms.0.saturating_add(ms));
    }

    pub(crate) fn add_connect_ms(&mut self, ms: u32) {
        self.connect_ms = DurationMs(self.connect_ms.0.saturating_add(ms));
    }

    #[cfg(feature = "https")]
    pub(crate) fn add_tls_ms(&mut self, ms: u32) {
        self.tls_ms = DurationMs(self.tls_ms.0.saturating_add(ms));
    }

    pub(crate) fn add_request_send_ms(&mut self, ms: u32) {
        self.request_send_ms = DurationMs(self.request_send_ms.0.saturating_add(ms));
    }

    pub(crate) fn mark_ttfb(&mut self) {
        if self.ttfb_ms.0 == 0 {
            self.ttfb_ms = DurationMs(elapsed_u32(self.started_at));
        }
    }

    pub(crate) fn mark_body_read_start(&mut self) {
        if self.body_read_started.is_none() {
            self.body_read_started = Some(Instant::now());
        }
    }

    pub(crate) fn mark_body_read_end(&mut self) {
        if let Some(start) = self.body_read_started.take() {
            self.response_read_ms = DurationMs(self.response_read_ms.0.saturating_add(elapsed_u32(start)));
        }
    }

    pub(crate) fn set_protocol(&mut self, protocol: HttpProtocol) {
        self.protocol = protocol;
    }

    pub(crate) fn set_reused_connection(&mut self, reused: bool) {
        self.reused_connection = reused;
    }

    pub(crate) fn set_proxy_used(&mut self, used: bool) {
        self.proxy_used = used;
    }

    pub(crate) fn set_remote_addr(&mut self, addr: SocketAddr) {
        self.remote_ip = Some(addr.ip().to_string());
    }

    /// Adds what a platform transport measured during one hop.
    pub(crate) fn add_connection(
        &mut self,
        connection: &crate::platform::Connection,
        proxied: bool,
    ) {
        self.add_dns_ms(connection.dns_ms);
        self.add_connect_ms(connection.connect_ms);
        self.tls_ms = DurationMs(self.tls_ms.0.saturating_add(connection.tls_ms));
        self.reused_connection = connection.reused;
        self.proxy_used = proxied;
        self.remote_ip = connection.peer.map(|peer| peer.ip().to_string());
    }

    pub(crate) fn add_request_wire_bytes(&mut self, n: u64) {
        self.request_wire_bytes = self.request_wire_bytes.saturating_add(n);
    }

    /// Produces a finalized [`HttpTransactionMetrics`] snapshot.
    #[must_use]
    pub fn finish(
        &self,
        response_wire_bytes: u64,
        response_decoded_bytes: u64,
        from_cache: bool,
    ) -> HttpTransactionMetrics {
        let response_read_ms = match self.body_read_started {
            Some(start) => self.response_read_ms.0.saturating_add(elapsed_u32(start)),
            None => self.response_read_ms.0,
        };
        HttpTransactionMetrics {
            dns_ms: self.dns_ms.0,
            connect_ms: self.connect_ms.0,
            tls_ms: self.tls_ms.0,
            request_send_ms: self.request_send_ms.0,
            ttfb_ms: self.ttfb_ms.0,
            response_read_ms,
            total_ms: elapsed_u32(self.started_at),
            protocol: self.protocol,
            reused_connection: self.reused_connection,
            proxy_used: self.proxy_used,
            from_cache,
            request_wire_bytes: self.request_wire_bytes,
            response_wire_bytes,
            response_decoded_bytes,
            remote_ip: self.remote_ip.clone(),
        }
    }
}

#[inline]
pub(crate) fn elapsed_u32(since: Instant) -> u32 {
    u32::try_from(since.elapsed().as_millis()).unwrap_or(u32::MAX)
}

/// Generates a W3C Trace Context `traceparent` header value (`00-<32hex>-<16hex>-01`) with
/// guaranteed non-zero trace-id and parent-id.
#[must_use]
pub fn generate_traceparent() -> String {
    let seq = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1u128, |d| d.as_nanos());
    let mut seed = [0u8; 24];
    seed[..8].copy_from_slice(&seq.to_le_bytes());
    seed[8..24].copy_from_slice(&nanos.to_le_bytes());
    let hi = xxh64(&seed, 0x5733_4354_5241_4345).max(1);
    let lo = xxh64(&seed, 0x5733_4354_5241_4346).max(1);
    let span = xxh64(&seed, 0x5733_4353_5041_4E31).max(1);
    crate::format_traceparent(hi, lo, span)
}

/// Ensures W3C `traceparent` (and optional default `baggage`) headers are present on `headers`
/// when `HttpTracePropagation::W3cTraceContext` is enabled.
pub fn inject_w3c_trace_headers(headers: &mut Vec<HttpHeader>, default_baggage: Option<&str>) {
    if !headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("traceparent"))
    {
        headers.push(HttpHeader {
            name: "traceparent".to_owned(),
            value: generate_traceparent(),
        });
    }
    if let Some(bag) = default_baggage
        && !bag.is_empty()
        && !headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("baggage"))
    {
        headers.push(HttpHeader {
            name: "baggage".to_owned(),
            value: bag.to_owned(),
        });
    }
}
