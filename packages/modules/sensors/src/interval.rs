//! Sampling interval validation, clamping, and multi-subscriber power aggregation.

use nativeview_abi::NvModStatus;

/// Minimum allowed sampling interval in milliseconds (1000 Hz upper bound).
pub const MIN_INTERVAL_MS: u32 = 1;

/// Maximum allowed sampling interval in milliseconds (1 sample per minute).
pub const MAX_INTERVAL_MS: u32 = 60_000;

/// Default sampling interval when callers pass `0` (50 Hz).
pub const DEFAULT_INTERVAL_MS: u32 = 20;

/// Resolve `0` to [`DEFAULT_INTERVAL_MS`] and validate that the interval is within supported bounds.
pub fn normalize_interval_ms(interval_ms: u32) -> Result<u32, NvModStatus> {
    if interval_ms == 0 {
        return Ok(DEFAULT_INTERVAL_MS);
    }
    if interval_ms > MAX_INTERVAL_MS {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(interval_ms.max(MIN_INTERVAL_MS))
}

/// Clamp any interval into `[MIN_INTERVAL_MS, MAX_INTERVAL_MS]`, mapping `0` to [`DEFAULT_INTERVAL_MS`].
#[must_use]
pub const fn clamp_interval_ms(interval_ms: u32) -> u32 {
    if interval_ms == 0 {
        DEFAULT_INTERVAL_MS
    } else if interval_ms < MIN_INTERVAL_MS {
        MIN_INTERVAL_MS
    } else if interval_ms > MAX_INTERVAL_MS {
        MAX_INTERVAL_MS
    } else {
        interval_ms
    }
}

/// Convert a sampling interval in milliseconds to frequency in Hertz.
#[must_use]
pub fn interval_ms_to_hz(interval_ms: u32) -> f64 {
    1_000.0 / f64::from(clamp_interval_ms(interval_ms))
}

/// Aggregate concurrent subscriber intervals into the single hardware interval needed to satisfy
/// all subscribers (minimum interval = highest requested rate), or `None` when no subscribers remain.
#[must_use]
pub fn effective_interval_ms(intervals: impl IntoIterator<Item = u32>) -> Option<u32> {
    intervals
        .into_iter()
        .map(clamp_interval_ms)
        .min()
}
