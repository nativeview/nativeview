//! Bounded ring-buffer HTTP trace recorder and fault-injection controls.

use nativeview_abi::{
    DurationMs, RingRecorder, RingRecorderState, TimestampMs, now_epoch_ms, valid_http_status,
};
use nativeview_codec::truncate_utf8;

use crate::spec::HttpTransactionMetrics;

/// Default ring-buffer capacity for [`HttpDevToolsRecorder`].
pub const DEFAULT_RECORDER_CAPACITY: usize = 256;

/// Maximum UTF-8 byte length kept for `headers_summary` and `body_preview` per trace entry.
pub(super) const MAX_PREVIEW_BYTES: usize = 256;

/// Maximum simulated latency accepted by [`HttpDevToolsRecorder::set_latency_ms`] (60 seconds).
pub const MAX_SIMULATED_LATENCY_MS: u32 = 60_000;

/// Active network fault-injection controls shared by [`HttpDevToolsRecorder`] and
/// [`super::DevToolsHttpClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HttpFaultConfig {
    /// When `true`, requests fail immediately with a simulated offline error.
    pub offline: bool,
    /// Artificial delay in milliseconds injected on each request (`0` = disabled).
    pub latency_ms: DurationMs,
    /// When `Some(code)`, short-circuits requests with a synthetic response carrying `code`.
    pub force_status: Option<u16>,
}

impl HttpFaultConfig {
    pub(crate) fn badge_label(self) -> String {
        if self.offline {
            "OFFLINE".to_owned()
        } else if let Some(code) = self.force_status {
            format!("FORCE {code}")
        } else if self.latency_ms.0 > 0 {
            format!("+{}ms", self.latency_ms)
        } else {
            "Online".to_owned()
        }
    }
}

/// One recorded outbound HTTP or RPC-over-HTTP trace entry stored in [`HttpDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpTraceEntry {
    /// Monotonic 1-based sequence identifier within the owning recorder.
    pub id: u64,
    /// Traffic classification (`"http"` or `"rpc"`).
    pub kind: String,
    /// Uppercase HTTP method token (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Target URL or RPC procedure path.
    pub url_or_proc: String,
    /// HTTP status code if a response was received (`None` on transport/offline errors).
    pub status: Option<u16>,
    /// Elapsed request duration in milliseconds.
    pub duration_ms: DurationMs,
    /// Request body length in bytes.
    pub req_bytes: usize,
    /// Response body length in bytes.
    pub resp_bytes: usize,
    /// Bounded human-readable summary of key headers.
    pub headers_summary: String,
    /// Bounded UTF-8 preview of the response payload (or binary size marker).
    pub body_preview: String,
    /// Optional error message if the request failed or timed out.
    pub error: Option<String>,
    /// Unix-epoch timestamp in milliseconds (or `0` on targets without wall clocks).
    pub timestamp_ms: TimestampMs,
    /// Optional per-phase timing and transfer metrics populated by the HTTP engine.
    pub metrics: Option<HttpTransactionMetrics>,
}

impl HttpTraceEntry {
    /// Returns `true` when this entry represents an HTTP 4xx/5xx response or transport error.
    #[must_use]
    #[inline]
    pub fn is_error(&self) -> bool {
        self.error.is_some() || self.status.is_some_and(|code| code >= 400)
    }
}

/// Unassigned trace payload passed to [`HttpDevToolsRecorder::record`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpTraceInput {
    /// Traffic classification (`"http"` or `"rpc"`).
    pub kind: String,
    /// Uppercase HTTP method token (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Target URL or RPC procedure path.
    pub url_or_proc: String,
    /// HTTP status code if a response was received.
    pub status: Option<u16>,
    /// Elapsed request duration in milliseconds.
    pub duration_ms: DurationMs,
    /// Request body length in bytes.
    pub req_bytes: usize,
    /// Response body length in bytes.
    pub resp_bytes: usize,
    /// Bounded summary of key headers.
    pub headers_summary: String,
    /// Bounded UTF-8 response body preview.
    pub body_preview: String,
    /// Optional error message.
    pub error: Option<String>,
    /// Timestamp in milliseconds (`0` auto-fills current wall-clock ms).
    pub timestamp_ms: TimestampMs,
    /// Optional per-phase timing and transfer metrics populated by the HTTP engine.
    pub metrics: Option<HttpTransactionMetrics>,
}

/// Thread-safe bounded ring-buffer recorder and fault-injection controller for HTTP DevTools.
pub struct HttpDevToolsRecorder {
    ring: RingRecorder<HttpTraceEntry, HttpFaultConfig>,
}

impl Default for HttpDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for HttpDevToolsRecorder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.ring.debug_fmt("HttpDevToolsRecorder", f)
    }
}

impl HttpDevToolsRecorder {
    /// Creates a new recorder with [`DEFAULT_RECORDER_CAPACITY`] (`256`) slots.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_RECORDER_CAPACITY)
    }

    /// Creates a new recorder retaining at most `capacity` entries (clamped to `>= 1`).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ring: RingRecorder::with_capacity(capacity, DEFAULT_RECORDER_CAPACITY),
        }
    }

    /// Returns the maximum number of entries retained by the ring buffer.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    /// Returns the current number of stored trace entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ring.len()
    }

    /// Returns `true` when no trace entries are currently stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    /// Borrows recorder state under the internal lock without allocating or cloning entries.
    #[inline]
    pub(super) fn with_state<R>(
        &self,
        f: impl FnOnce(&RingRecorderState<HttpTraceEntry, HttpFaultConfig>) -> R,
    ) -> R {
        self.ring.with_state(f)
    }

    /// Returns `(total, ok_count, error_count)` across retained entries without allocating.
    #[must_use]
    pub fn summary_counts(&self) -> (usize, usize, usize) {
        self.ring.counts(HttpTraceEntry::is_error)
    }

    /// Returns a monotonic revision bumped on every recorded entry, clear, or fault change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.ring.revision()
    }

    /// Appends a trace entry to the bounded ring buffer, evicting the oldest entry when full, and
    /// returns its assigned monotonic `id`.
    pub fn record(&self, input: HttpTraceInput) -> u64 {
        let timestamp_ms = if input.timestamp_ms.0 == 0 {
            TimestampMs(now_epoch_ms())
        } else {
            input.timestamp_ms
        };
        let headers_summary = truncate_utf8(&input.headers_summary, MAX_PREVIEW_BYTES).to_owned();
        let body_preview = truncate_utf8(&input.body_preview, MAX_PREVIEW_BYTES).to_owned();
        self.ring.record_with(|id| HttpTraceEntry {
            id,
            kind: input.kind,
            method: input.method,
            url_or_proc: input.url_or_proc,
            status: input.status,
            duration_ms: input.duration_ms,
            req_bytes: input.req_bytes,
            resp_bytes: input.resp_bytes,
            headers_summary,
            body_preview,
            error: input.error,
            timestamp_ms,
            metrics: input.metrics,
        })
    }

    /// Returns a snapshot of all stored entries in chronological order (oldest first).
    #[must_use]
    pub fn entries(&self) -> Vec<HttpTraceEntry> {
        self.ring.entries()
    }

    /// Removes all recorded entries from the ring buffer.
    pub fn clear(&self) {
        self.ring.clear();
    }

    /// Returns a snapshot of the active [`HttpFaultConfig`].
    #[must_use]
    pub fn fault_config(&self) -> HttpFaultConfig {
        self.ring.fault()
    }

    /// Returns whether offline simulation is currently enabled.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        self.fault_config().offline
    }

    /// Enables or disables offline simulation.
    pub fn set_offline(&self, offline: bool) {
        self.ring.update_fault(|f| f.offline = offline);
    }

    /// Returns the active artificial latency in milliseconds.
    #[must_use]
    pub fn latency_ms(&self) -> u32 {
        self.fault_config().latency_ms.0
    }

    /// Sets artificial response latency in milliseconds (clamped to [`MAX_SIMULATED_LATENCY_MS`]).
    pub fn set_latency_ms(&self, latency_ms: u32) {
        self.ring.update_fault(|f| {
            f.latency_ms = DurationMs(latency_ms.min(MAX_SIMULATED_LATENCY_MS));
        });
    }

    /// Returns the active forced HTTP status override, if any.
    #[must_use]
    pub fn force_status(&self) -> Option<u16> {
        self.fault_config().force_status
    }

    /// Sets or clears a forced HTTP response status override (`100..=599`).
    pub fn set_force_status(&self, status: Option<u16>) {
        self.ring
            .update_fault(|f| f.force_status = valid_http_status(status));
    }
}
