//! Wall-clock seconds helpers, zero-allocation ISO/display formatting and parsing, and
//! [`TimePickerEvent`] ABI for [`crate::TimePicker`].

use nativeview_abi::{EventEnum, NvAbi};

/// Sentinel value indicating no time is selected (`-1`).
pub const TIME_NONE: i32 = -1;

/// Maximum valid wall-clock time in seconds since midnight (`23:59:59` = `86_399`).
pub const MAX_TIME_SECONDS: i32 = 86_399;

/// Default step interval in seconds (`60` = 1 minute).
pub const DEFAULT_STEP_SECONDS: u32 = 60;

/// Inline payload word representing [`TIME_NONE`] (`u32::MAX`, keeping `0` valid for `00:00:00`).
pub const TIME_PAYLOAD_NONE: u32 = u32::MAX;

/// Events emitted by the [`crate::TimePicker`] table (`nv.time_picker`).
///
/// Inline payload word `payload[0]` carries seconds since midnight (`0..=86_399`) or
/// [`TIME_PAYLOAD_NONE`] (`u32::MAX`) for cleared / unset, encoded via [`encode_time_payload`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvTimePickerEvent", c_prefix = "NV_TIME_PICKER_EVENT_")]
pub enum TimePickerEvent {
    /// Selected time changed or cleared ([`TIME_NONE`]).
    Change = 0,
}

/// Normalizes `step_seconds`, replacing `0` with [`DEFAULT_STEP_SECONDS`] (`60`).
#[inline]
pub const fn normalize_step_seconds(step_seconds: u32) -> u32 {
    if step_seconds == 0 {
        DEFAULT_STEP_SECONDS
    } else {
        step_seconds
    }
}

/// Returns `true` when `step_seconds` implies seconds-level granularity (`normalized % 60 != 0`).
#[inline]
pub const fn shows_seconds(step_seconds: u32) -> bool {
    !normalize_step_seconds(step_seconds).is_multiple_of(60)
}

/// Packs a validated wall-clock time `(hour, minute, second)` into seconds since midnight
/// (`0..=86_399`), returning `None` if `hour >= 24`, `minute >= 60`, or `second >= 60`.
#[inline]
pub const fn pack_time(hour: u8, minute: u8, second: u8) -> Option<i32> {
    if hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    Some((hour as i32) * 3600 + (minute as i32) * 60 + (second as i32))
}

/// Unpacks seconds since midnight (`0..=86_399`) into `(hour, minute, second)`, rejecting
/// [`TIME_NONE`] (`-1`) and out-of-range integers.
#[inline]
pub const fn unpack_time(secs: i32) -> Option<(u8, u8, u8)> {
    if secs < 0 || secs > MAX_TIME_SECONDS {
        return None;
    }
    let hour = (secs / 3600) as u8;
    let minute = ((secs % 3600) / 60) as u8;
    let second = (secs % 60) as u8;
    Some((hour, minute, second))
}

/// Normalizes `(min, max)` into valid ordered bounds `(lo, hi)`, replacing invalid values with
/// [`TIME_NONE`] (`-1` = unbounded) and swapping inverted bounds.
#[inline]
pub const fn normalize_time_bounds(min: i32, max: i32) -> (i32, i32) {
    let lo = if unpack_time(min).is_some() { min } else { TIME_NONE };
    let hi = if unpack_time(max).is_some() { max } else { TIME_NONE };
    if lo != TIME_NONE && hi != TIME_NONE && lo > hi {
        (hi, lo)
    } else {
        (lo, hi)
    }
}

/// Clamps `secs` to normalized `[min, max]` bounds, returning [`TIME_NONE`] if `secs` is unset or
/// invalid.
#[inline]
pub const fn clamp_time(secs: i32, min: i32, max: i32) -> i32 {
    if unpack_time(secs).is_none() {
        return TIME_NONE;
    }
    let (lo, hi) = normalize_time_bounds(min, max);
    let mut out = secs;
    if lo != TIME_NONE && out < lo {
        out = lo;
    }
    if hi != TIME_NONE && out > hi {
        out = hi;
    }
    out
}

/// Steps `current` by `delta_steps * normalize_step_seconds(step_seconds)` clamped to `[min, max]`
/// (and `[0, 86_399]`).
///
/// When `current` is unset ([`TIME_NONE`] or invalid) and `delta_steps != 0`, seeds to `min` (if
/// set), else `max` (if set), else `0` (`00:00:00`). Returns `None` when `delta_steps == 0` or the
/// clamped result equals `current`.
#[inline]
pub const fn step_time_seconds(
    current: i32,
    min: i32,
    max: i32,
    step_seconds: u32,
    delta_steps: i32,
) -> Option<i32> {
    if delta_steps == 0 {
        return None;
    }
    let (lo, hi) = normalize_time_bounds(min, max);
    let eff_lo = if lo != TIME_NONE { lo } else { 0 };
    let eff_hi = if hi != TIME_NONE { hi } else { MAX_TIME_SECONDS };
    if unpack_time(current).is_none() {
        let seed = if lo != TIME_NONE {
            lo
        } else if hi != TIME_NONE {
            hi
        } else {
            0
        };
        return Some(clamp_time(seed, lo, hi));
    }
    let step = normalize_step_seconds(step_seconds) as i64;
    let base = clamp_time(current, lo, hi) as i64;
    let delta = (delta_steps as i64).saturating_mul(step);
    let raw = base.saturating_add(delta);
    let clamped = if raw < eff_lo as i64 {
        eff_lo
    } else if raw > eff_hi as i64 {
        eff_hi
    } else {
        raw as i32
    };
    if clamped == current {
        None
    } else {
        Some(clamped)
    }
}

/// Formats valid seconds since midnight into `buf` as ISO-8601 `"HH:MM"` or `"HH:MM:SS"` with
/// zero heap allocations, returning `None` when `secs` is unset (`-1`) or invalid.
#[inline]
pub fn format_iso_time(secs: i32, include_seconds: bool, buf: &mut [u8; 8]) -> Option<&str> {
    let (h, m, s) = unpack_time(secs)?;
    buf[0] = b'0' + (h / 10);
    buf[1] = b'0' + (h % 10);
    buf[2] = b':';
    buf[3] = b'0' + (m / 10);
    buf[4] = b'0' + (m % 10);
    let len = if include_seconds {
        buf[5] = b':';
        buf[6] = b'0' + (s / 10);
        buf[7] = b'0' + (s % 10);
        8
    } else {
        5
    };
    core::str::from_utf8(&buf[..len]).ok()
}

/// Formats valid seconds since midnight for display into `buf` in 24-hour (`"HH:MM"` /
/// `"HH:MM:SS"`) or 12-hour (`"H:MM AM"` / `"HH:MM:SS PM"`) form with zero heap allocations.
#[inline]
pub fn format_display_time(
    secs: i32,
    use_24h: bool,
    include_seconds: bool,
    buf: &mut [u8; 11],
) -> Option<&str> {
    let (h, m, s) = unpack_time(secs)?;
    let mut len = 0usize;
    if use_24h {
        buf[len] = b'0' + (h / 10);
        len += 1;
        buf[len] = b'0' + (h % 10);
        len += 1;
    } else {
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        if h12 >= 10 {
            buf[len] = b'0' + (h12 / 10);
            len += 1;
        }
        buf[len] = b'0' + (h12 % 10);
        len += 1;
    }
    buf[len] = b':';
    len += 1;
    buf[len] = b'0' + (m / 10);
    len += 1;
    buf[len] = b'0' + (m % 10);
    len += 1;
    if include_seconds {
        buf[len] = b':';
        len += 1;
        buf[len] = b'0' + (s / 10);
        len += 1;
        buf[len] = b'0' + (s % 10);
        len += 1;
    }
    if !use_24h {
        buf[len] = b' ';
        len += 1;
        buf[len] = if h >= 12 { b'P' } else { b'A' };
        len += 1;
        buf[len] = b'M';
        len += 1;
    }
    core::str::from_utf8(&buf[..len]).ok()
}

/// Parses a strict ISO-8601 `"HH:MM"` or `"HH:MM:SS"` string into seconds since midnight
/// (`0..=86_399`) with zero heap allocations.
#[inline]
pub fn parse_iso_time(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    if (b.len() != 5 && b.len() != 8) || b[2] != b':' {
        return None;
    }
    let digit = |idx: usize| -> Option<u8> {
        let c = b[idx];
        c.is_ascii_digit().then(|| c - b'0')
    };
    let hour = digit(0)? * 10 + digit(1)?;
    let minute = digit(3)? * 10 + digit(4)?;
    let second = if b.len() == 8 {
        if b[5] != b':' {
            return None;
        }
        digit(6)? * 10 + digit(7)?
    } else {
        0
    };
    pack_time(hour, minute, second)
}

/// Encodes seconds since midnight into an inline event payload word (`0..=86_399`, or
/// [`TIME_PAYLOAD_NONE`] for unset/invalid values).
#[inline]
pub const fn encode_time_payload(secs: i32) -> u32 {
    if unpack_time(secs).is_some() {
        secs as u32
    } else {
        TIME_PAYLOAD_NONE
    }
}

/// Decodes an inline event payload word into `Some(TIME_NONE)` (cleared), `Some(0..=86_399)` (valid
/// wall-clock seconds), or `None` (corrupt payload word).
#[inline]
pub const fn decode_time_payload(word: u32) -> Option<i32> {
    if word == TIME_PAYLOAD_NONE {
        Some(TIME_NONE)
    } else if word <= MAX_TIME_SECONDS as u32 {
        Some(word as i32)
    } else {
        None
    }
}
