//! Shared contract validation for [`AppLifecycleSpec`](crate::AppLifecycleSpec).
//!
//! Enforces uniform bounds and syntax rules for unload-guard reasons, background task identifiers,
//! scheduling intervals, and execution handles across Rust and every native/Web host.

use nativeview_abi::NvModStatus;

use crate::spec::{
    AppLifecycleContract, BackgroundTaskOutcome, BackgroundTaskRequest, LifecycleSnapshot,
};

/// Maximum UTF-8 byte length for an unload-guard reason string.
pub const MAX_UNLOAD_REASON_BYTES: usize = 256;
/// Maximum ASCII byte length for a background task identifier.
pub const MAX_TASK_ID_BYTES: usize = 128;
/// Minimum non-zero periodic interval in seconds (15 minutes, matching Android `WorkManager`
/// `MIN_PERIODIC_INTERVAL_MILLIS` and Apple `BGAppRefreshTask` guidance).
pub const MIN_PERIODIC_INTERVAL_SECS: u32 = 900;
/// Maximum supported scheduling delay or period in seconds (30 days).
pub const MAX_SCHEDULE_SECS: u32 = 30 * 24 * 3600;

#[inline]
const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_unicode_disallowed_control_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        '\u{0080}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Validates an unload-guard reason string (empty allowed; `<= 256` UTF-8 bytes; zero control or
/// Bidi override characters).
#[inline]
pub fn validate_unload_reason(reason: &str) -> Result<(), NvModStatus> {
    if reason.len() > MAX_UNLOAD_REASON_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if reason.is_ascii() {
        if reason.bytes().any(is_ascii_control) {
            return Err(NvModStatus::InvalidArg);
        }
        return Ok(());
    }
    if reason.chars().any(|ch| {
        (ch.is_ascii() && is_ascii_control(ch as u8)) || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a background task identifier (`1..=128` ASCII bytes, leading alphanumeric,
/// `[A-Za-z0-9._-]`, no `".."` traversal sequences).
#[inline]
pub fn validate_task_id(task_id: &str) -> Result<(), NvModStatus> {
    let bytes = task_id.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_TASK_ID_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(NvModStatus::InvalidArg);
    }
    let mut prev_dot = false;
    for &b in bytes {
        let ok = b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
        if !ok {
            return Err(NvModStatus::InvalidArg);
        }
        if b == b'.' && prev_dot {
            return Err(NvModStatus::InvalidArg);
        }
        prev_dot = b == b'.';
    }
    if bytes[bytes.len() - 1] == b'.' {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a [`BackgroundTaskRequest`] with zero heap allocations.
#[inline]
pub fn validate_background_task_request(req: &BackgroundTaskRequest) -> Result<(), NvModStatus> {
    validate_task_id(&req.task_id)?;
    if req.earliest_begin_delay_secs > MAX_SCHEDULE_SECS {
        return Err(NvModStatus::InvalidArg);
    }
    if req.periodic_interval_secs != 0
        && (req.periodic_interval_secs < MIN_PERIODIC_INTERVAL_SECS
            || req.periodic_interval_secs > MAX_SCHEDULE_SECS)
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Contract implementation wired into [`AppLifecycleSpec`](crate::AppLifecycleSpec).
pub struct AppLifecycleRules;

impl AppLifecycleContract for AppLifecycleRules {
    fn register_unload_guard(
        reason: &str,
        mut next: impl FnMut(&str) -> Result<u64, NvModStatus>,
    ) -> Result<u64, NvModStatus> {
        validate_unload_reason(reason)?;
        let guard_id = next(reason)?;
        if guard_id == 0 {
            return Err(NvModStatus::IoError);
        }
        Ok(guard_id)
    }

    fn unregister_unload_guard(
        guard_id: u64,
        mut next: impl FnMut(u64) -> Result<bool, NvModStatus>,
    ) -> Result<bool, NvModStatus> {
        if guard_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        next(guard_id)
    }

    fn schedule_background_task(
        request: BackgroundTaskRequest,
        mut next: impl FnMut(BackgroundTaskRequest) -> Result<bool, NvModStatus>,
    ) -> Result<bool, NvModStatus> {
        validate_background_task_request(&request)?;
        next(request)
    }

    fn cancel_background_task(
        task_id: &str,
        mut next: impl FnMut(&str) -> Result<bool, NvModStatus>,
    ) -> Result<bool, NvModStatus> {
        validate_task_id(task_id)?;
        next(task_id)
    }

    fn complete_background_task(
        execution_id: u64,
        outcome: BackgroundTaskOutcome,
        mut next: impl FnMut(u64, BackgroundTaskOutcome) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        if execution_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        next(execution_id, outcome)
    }

    fn state(
        mut next: impl FnMut() -> Result<LifecycleSnapshot, NvModStatus>,
    ) -> Result<LifecycleSnapshot, NvModStatus> {
        let snapshot = next()?;
        if snapshot.has_unload_guard != (snapshot.active_guard_count > 0) {
            return Err(NvModStatus::IoError);
        }
        Ok(snapshot)
    }
}
