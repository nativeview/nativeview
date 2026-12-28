//! Zero-allocation [`ProgressThrottle`] and independent [`NativeReleaseIdentity`].

use nativeview_abi::TimestampMs;

use crate::policy::{PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThrottleIntervalMs(u64);

/// Zero-allocation progress event throttle governed by `UPDATER_POLICY::{PROGRESS_MIN_INTERVAL_MS,
/// PROGRESS_MIN_BYTES_DELTA}`.
#[derive(Debug, Clone, Copy)]
pub struct ProgressThrottle {
    last_emit_ms: Option<TimestampMs>,
    last_emit_bytes: u64,
    min_interval_ms: ThrottleIntervalMs,
    min_bytes_delta: u64,
}

impl Default for ProgressThrottle {
    fn default() -> Self {
        Self::new(0)
    }
}

impl ProgressThrottle {
    /// Creates a new [`ProgressThrottle`] starting at `initial_bytes`.
    #[must_use]
    pub const fn new(initial_bytes: u64) -> Self {
        Self {
            last_emit_ms: None,
            last_emit_bytes: initial_bytes,
            min_interval_ms: ThrottleIntervalMs(PROGRESS_MIN_INTERVAL_MS as u64),
            min_bytes_delta: PROGRESS_MIN_BYTES_DELTA as u64,
        }
    }

    /// Returns the last emitted cumulative byte offset.
    #[must_use]
    #[inline]
    pub const fn last_emit_bytes(&self) -> u64 {
        self.last_emit_bytes
    }

    /// Resets the throttle state for a new or restarted download.
    #[inline]
    pub fn reset(&mut self, initial_bytes: u64) {
        self.last_emit_ms = None;
        self.last_emit_bytes = initial_bytes;
    }

    /// Evaluates whether a progress update at `(now_ms, current_bytes)` should be emitted.
    ///
    /// Performs pure integer comparisons with zero heap allocations.
    #[inline]
    pub fn should_emit_at(&mut self, now_ms: u64, current_bytes: u64, force: bool) -> bool {
        let elapsed_ok = self
            .last_emit_ms
            .is_none_or(|prev| now_ms.saturating_sub(prev.0) >= self.min_interval_ms.0);
        let bytes_ok = current_bytes.saturating_sub(self.last_emit_bytes) >= self.min_bytes_delta;
        if force || elapsed_ok || bytes_ok {
            self.last_emit_ms = Some(TimestampMs(now_ms));
            self.last_emit_bytes = current_bytes;
            true
        } else {
            false
        }
    }
}

/// Independent native binary release identity tracked separately from OTA slot version/sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReleaseIdentity {
    /// Application identifier scoping native & OTA update state.
    pub app_id: String,
    /// Release channel scoping native update checks.
    pub channel: String,
    /// Optional independent release channel for OTA update checks (defaults to `channel`).
    pub ota_channel: Option<String>,
    /// Installed native host semantic version (e.g. `"1.0.0"`).
    pub native_version: String,
    /// Installed native host monotonic sequence floor (independent from OTA sequence).
    pub native_sequence: u64,
    /// Optional SHA-256 hex digest of the installed native binary/artifact.
    pub native_artifact_sha256: Option<String>,
}
