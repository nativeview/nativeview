//! Bounded ring-buffer HTTP trace recorder and fault-injection controls.

use std::collections::VecDeque;
use std::sync::Mutex;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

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
    pub latency_ms: u32,
    /// When `Some(code)`, short-circuits requests with a synthetic response carrying `code`.
    pub force_status: Option<u16>,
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
    pub duration_ms: u32,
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
    pub timestamp_ms: u64,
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
    pub duration_ms: u32,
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
    pub timestamp_ms: u64,
    /// Optional per-phase timing and transfer metrics populated by the HTTP engine.
    pub metrics: Option<HttpTransactionMetrics>,
}

struct RecorderState {
    capacity: usize,
    next_id: u64,
    revision: u64,
    entries: VecDeque<HttpTraceEntry>,
    fault: HttpFaultConfig,
}

/// Thread-safe bounded ring-buffer recorder and fault-injection controller for HTTP DevTools.
pub struct HttpDevToolsRecorder {
    state: Mutex<RecorderState>,
}

impl Default for HttpDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for HttpDevToolsRecorder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("HttpDevToolsRecorder")
            .field("capacity", &st.capacity)
            .field("len", &st.entries.len())
            .field("fault", &st.fault)
            .finish()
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
        let cap = capacity.max(1);
        Self {
            state: Mutex::new(RecorderState {
                capacity: cap,
                next_id: 1,
                revision: 0,
                entries: VecDeque::with_capacity(cap.min(256)),
                fault: HttpFaultConfig::default(),
            }),
        }
    }

    /// Returns the maximum number of entries retained by the ring buffer.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capacity
    }

    /// Returns the current number of stored trace entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no trace entries are currently stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns a monotonic revision bumped on every recorded entry, clear, or fault change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }

    /// Appends a trace entry to the bounded ring buffer, evicting the oldest entry when full, and
    /// returns its assigned monotonic `id`.
    pub fn record(&self, input: HttpTraceInput) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = st.next_id;
        st.next_id = st.next_id.wrapping_add(1).max(1);
        if st.entries.len() >= st.capacity {
            st.entries.pop_front();
        }
        let timestamp_ms = if input.timestamp_ms == 0 {
            now_epoch_ms()
        } else {
            input.timestamp_ms
        };
        st.entries.push_back(HttpTraceEntry {
            id,
            kind: input.kind,
            method: input.method,
            url_or_proc: input.url_or_proc,
            status: input.status,
            duration_ms: input.duration_ms,
            req_bytes: input.req_bytes,
            resp_bytes: input.resp_bytes,
            headers_summary: truncate_utf8(&input.headers_summary, MAX_PREVIEW_BYTES).to_owned(),
            body_preview: truncate_utf8(&input.body_preview, MAX_PREVIEW_BYTES).to_owned(),
            error: input.error,
            timestamp_ms,
            metrics: input.metrics,
        });
        st.revision = st.revision.wrapping_add(1);
        id
    }

    /// Returns a snapshot of all stored entries in chronological order (oldest first).
    #[must_use]
    pub fn entries(&self) -> Vec<HttpTraceEntry> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }

    /// Removes all recorded entries from the ring buffer.
    pub fn clear(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.entries.clear();
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns a snapshot of the active [`HttpFaultConfig`].
    #[must_use]
    pub fn fault_config(&self) -> HttpFaultConfig {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).fault
    }

    /// Returns whether offline simulation is currently enabled.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        self.fault_config().offline
    }

    /// Enables or disables offline simulation.
    pub fn set_offline(&self, offline: bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.offline = offline;
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns the active artificial latency in milliseconds.
    #[must_use]
    pub fn latency_ms(&self) -> u32 {
        self.fault_config().latency_ms
    }

    /// Sets artificial response latency in milliseconds (clamped to [`MAX_SIMULATED_LATENCY_MS`]).
    pub fn set_latency_ms(&self, latency_ms: u32) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.latency_ms = latency_ms.min(MAX_SIMULATED_LATENCY_MS);
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns the active forced HTTP status override, if any.
    #[must_use]
    pub fn force_status(&self) -> Option<u16> {
        self.fault_config().force_status
    }

    /// Sets or clears a forced HTTP response status override (`100..=599`).
    pub fn set_force_status(&self, status: Option<u16>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.force_status = status.filter(|&c| (100..=599).contains(&c));
        st.revision = st.revision.wrapping_add(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(target_arch = "wasm32")]
fn now_epoch_ms() -> u64 {
    0
}
