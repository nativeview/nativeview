//! Live date, countdown, stopwatch, and relative-time text nodes for **Native View Engine**.
//!
//! `nativeview-date-text` defines the sparse [`DateText`] (`nv.date_text`) table, [`DateTextMode`]
//! formatting styles, stack-allocated [`StackTextBuf`] / [`DateText::format_into`] formatters,
//! UTC calendar helpers ([`utc_components`], [`write_iso8601_utc`]), and [`DateTextTickHook`] — a
//! boundary-exact `FrameTickHook` that idles at 0% CPU between displayed ticks and wakes only on
//! the exact millisecond a visible string changes.
//!
//! Most applications access this capability via the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["ui"]`), or depend on `nativeview-date-text` directly in custom
//! backends and SSR pipelines.
//!
//! ![nativeview-date-text Timer, Relative, and Formatted Date Styles](https://nativeview.org/assets/docs/module-date-text.svg)
//!
//! ## Quick Start
//!
//! Format countdowns and timestamps without heap allocations using [`StackTextBuf`]:
//!
//! ```rust
//! use nativeview_date_text::{write_iso8601_utc, DateText, DateTextMode, StackTextBuf};
//!
//! fn main() {
//!     let mut buf = StackTextBuf::new();
//!     DateText::format_into(1_000, 1_095, DateTextMode::BoundedCountdown, "0:00", 1_030, &mut buf);
//!     assert_eq!(buf.as_str(), "1:05");
//!
//!     buf.clear();
//!     write_iso8601_utc(1_709_215_509, &mut buf);
//!     assert_eq!(buf.as_str(), "2024-02-29T14:05:09Z");
//! }
//! ```
//!
//! ## Platforms
//!
//! Supported across Web DOM/SSR (`<time datetime="...">`), Skia Desktop, Apple SwiftUI/WidgetKit
//! (`Text(timerInterval:countsDown:)` / `Text(date, style:)` and CoreText), Android Views &
//! `RemoteViews` (`Chronometer`), Jetpack Compose, Windows Direct2D & Adaptive Cards, Linux GTK4,
//! Qt 6, Dart/Flutter, and deterministic headless tests.
//!
//! ## Guides
//!
//! See the full app-developer guide in `docs/index.mdx` (and the cross-platform showcase in
//! `example/`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod tick_hook;

pub use tick_hook::{DateTextTickHook, next_date_text_change_ms};

use nativeview_store::{NvTable, Str, WordEnum};

/// Stack-allocated 64-byte UTF-8 scratch buffer shared by `nativeview-date-text-web` and
/// `nativeview-date-text-skia` for zero-heap-allocation date/timer/ISO-8601 formatting.
///
/// # Examples
///
/// ```rust
/// use core::fmt::Write;
/// use nativeview_date_text::StackTextBuf;
///
/// let mut buf = StackTextBuf::new();
/// write!(buf, "1:05").unwrap();
/// assert_eq!(buf.as_str(), "1:05");
/// ```
pub struct StackTextBuf {
    bytes: [u8; 64],
    len: usize,
}

impl Default for StackTextBuf {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl StackTextBuf {
    /// Creates an empty stack buffer.
    #[inline]
    pub const fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    /// Resets the buffer length to zero without zeroing storage.
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Returns the written UTF-8 contents.
    #[inline]
    pub fn as_str(&self) -> &str {
        // `write_str` only copies valid UTF-8 slices split on char boundaries.
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for StackTextBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let avail = self.bytes.len().saturating_sub(self.len);
        if avail == 0 {
            return Ok(());
        }
        let mut take = s.len().min(avail);
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        self.bytes[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

/// Formatting mode of a [`DateText`] node.
///
/// Wire discriminants `0..=5` are mirrored into foreign host headers via `nv codegen abi`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum DateTextMode {
    /// Live stopwatch / timer counting to and past `target_epoch_s` (or up from `start_epoch_s`).
    #[default]
    Timer = 0,
    /// Countdown clamped strictly to `0:00` once `now_epoch_s >= target_epoch_s`.
    BoundedCountdown = 1,
    /// Unsigned human-readable relative duration (`45s`, `5m`, `2h 15m`, `3d`).
    Relative = 2,
    /// UTC wall-clock time (`HH:MM`).
    Time = 3,
    /// UTC calendar date (`YYYY-MM-DD`).
    Date = 4,
    /// Signed relative offset (`+5m`, `-2h`, `now`).
    Offset = 5,
}

impl DateTextMode {
    /// Stable kebab-case mode token used in DOM data attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Timer => "timer",
            Self::BoundedCountdown => "bounded-countdown",
            Self::Relative => "relative",
            Self::Time => "time",
            Self::Date => "date",
            Self::Offset => "offset",
        }
    }
}

/// Live date / countdown / timer text node table (`nv.date_text`).
///
/// # Examples
///
/// ```rust
/// use nativeview_date_text::{DateText, DateTextMode, StackTextBuf};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let n = tx.create();
/// tx.set_children(NodeId::ROOT, &[n]);
/// tx.edit::<DateText>(n)
///     .start_epoch_s(1_000)
///     .target_epoch_s(1_090)
///     .mode(DateTextMode::BoundedCountdown);
/// tx.commit_into(&mut ChangeSet::default());
///
/// let mut buf = StackTextBuf::new();
/// let row = store.try_row::<DateText>(n).unwrap();
/// assert_eq!(row.resolve_str(1_030, &mut buf), "1:00");
/// ```
#[derive(NvTable)]
#[nv_table(
    name = "nv.date_text",
    storage = "sparse",
    flags = "publish | inherits_typography",
    priority = 80
)]
pub struct DateText {
    /// Optional inclusive start anchor in Unix epoch seconds (`0` = unset).
    #[effect(paint)]
    pub start_epoch_s: i64,
    /// Target or display timestamp in Unix epoch seconds (`0` = unset).
    #[effect(paint)]
    pub target_epoch_s: i64,
    /// Formatting mode selecting timer, countdown, relative, offset, time, or date display.
    #[effect(paint)]
    pub mode: DateTextMode,
    /// Verbatim fallback text rendered when the mode's required epoch anchor(s) are unset (`0`).
    #[effect(paint)]
    pub fallback: Str,
}

/// Converts Unix `epoch_s` into UTC `(year, month, day, hour, minute, second)` using Howard
/// Hinnant's exact civil-from-days integer algorithm (handles leap years and negative epochs).
///
/// # Examples
///
/// ```rust
/// use nativeview_date_text::utc_components;
///
/// assert_eq!(utc_components(1_709_215_509), (2024, 2, 29, 14, 5, 9));
/// assert_eq!(utc_components(-1), (1969, 12, 31, 23, 59, 59));
/// ```
#[inline]
pub fn utc_components(epoch_s: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = epoch_s.div_euclid(86_400);
    let secs_of_day = epoch_s.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let z = i128::from(days) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i128) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = (y + i128::from(u8::from(month <= 2))) as i64;
    (year, month, day, hour, minute, second)
}

/// Formats `epoch_s` as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`) into `out`.
pub fn write_iso8601_utc(epoch_s: i64, out: &mut impl core::fmt::Write) {
    let (year, month, day, hour, minute, second) = utc_components(epoch_s);
    if year < 0 {
        let _ = write!(
            out,
            "-{:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z",
            year.unsigned_abs()
        );
    } else {
        let _ = write!(
            out,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        );
    }
}

fn write_hms(total_secs: u128, out: &mut impl core::fmt::Write) {
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        let _ = write!(out, "{hours}:{mins:02}:{secs:02}");
    } else {
        let _ = write!(out, "{mins}:{secs:02}");
    }
}

fn write_compact_duration(total_secs: u128, out: &mut impl core::fmt::Write) {
    if total_secs == 0 {
        let _ = out.write_str("0s");
    } else if total_secs < 60 {
        let _ = write!(out, "{total_secs}s");
    } else if total_secs < 3_600 {
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        if secs == 0 {
            let _ = write!(out, "{mins}m");
        } else {
            let _ = write!(out, "{mins}m {secs}s");
        }
    } else if total_secs < 86_400 {
        let hours = total_secs / 3_600;
        let mins = (total_secs % 3_600) / 60;
        if mins == 0 {
            let _ = write!(out, "{hours}h");
        } else {
            let _ = write!(out, "{hours}h {mins}m");
        }
    } else {
        let days = total_secs / 86_400;
        let hours = (total_secs % 86_400) / 3_600;
        if hours == 0 {
            let _ = write!(out, "{days}d");
        } else {
            let _ = write!(out, "{days}d {hours}h");
        }
    }
}

impl DateText {
    /// Deterministic pure-Rust formatter writing into any [`core::fmt::Write`] sink (zero heap
    /// allocations when writing to a stack buffer or pre-sized `String`).
    pub fn format_into(
        start_epoch_s: i64,
        target_epoch_s: i64,
        mode: DateTextMode,
        fallback: &str,
        now_epoch_s: i64,
        out: &mut impl core::fmt::Write,
    ) {
        match mode {
            DateTextMode::Timer => {
                if target_epoch_s != 0 {
                    let delta = (i128::from(target_epoch_s) - i128::from(now_epoch_s)).unsigned_abs();
                    write_hms(delta, out);
                } else if start_epoch_s != 0 {
                    let elapsed = (i128::from(now_epoch_s) - i128::from(start_epoch_s)).max(0) as u128;
                    write_hms(elapsed, out);
                } else if !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                } else {
                    let _ = out.write_str("0:00");
                }
            }
            DateTextMode::BoundedCountdown => {
                if target_epoch_s == 0 && start_epoch_s == 0 {
                    if !fallback.is_empty() {
                        let _ = out.write_str(fallback);
                    } else {
                        let _ = out.write_str("0:00");
                    }
                    return;
                }
                let effective_now = if start_epoch_s != 0 && now_epoch_s < start_epoch_s {
                    start_epoch_s
                } else {
                    now_epoch_s
                };
                let remaining = (i128::from(target_epoch_s) - i128::from(effective_now)).max(0) as u128;
                write_hms(remaining, out);
            }
            DateTextMode::Relative => {
                if target_epoch_s == 0 && !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                    return;
                }
                let delta = (i128::from(target_epoch_s) - i128::from(now_epoch_s)).unsigned_abs();
                write_compact_duration(delta, out);
            }
            DateTextMode::Offset => {
                if target_epoch_s == 0 && !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                    return;
                }
                let diff = i128::from(target_epoch_s) - i128::from(now_epoch_s);
                if diff == 0 {
                    let _ = out.write_str("now");
                } else {
                    let _ = out.write_char(if diff > 0 { '+' } else { '-' });
                    write_compact_duration(diff.unsigned_abs(), out);
                }
            }
            DateTextMode::Time => {
                if target_epoch_s == 0 && !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                    return;
                }
                let (_, _, _, hour, minute, _) = utc_components(target_epoch_s);
                let _ = write!(out, "{hour:02}:{minute:02}");
            }
            DateTextMode::Date => {
                if target_epoch_s == 0 && !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                    return;
                }
                let (year, month, day, _, _, _) = utc_components(target_epoch_s);
                if year < 0 {
                    let _ = write!(out, "-{:04}-{month:02}-{day:02}", year.unsigned_abs());
                } else {
                    let _ = write!(out, "{year:04}-{month:02}-{day:02}");
                }
            }
        }
    }

}

impl DateTextRef<'_> {
    /// Returns `Some(fallback)` when this row selects its authored `fallback` string verbatim
    /// rather than formatting a live/anchor timestamp.
    #[inline]
    pub fn active_fallback(&self) -> Option<&str> {
        let fb = self.fallback();
        if fb.is_empty() {
            return None;
        }
        let use_fb = match self.mode() {
            DateTextMode::Timer | DateTextMode::BoundedCountdown => {
                self.target_epoch_s() == 0 && self.start_epoch_s() == 0
            }
            DateTextMode::Relative
            | DateTextMode::Offset
            | DateTextMode::Time
            | DateTextMode::Date => self.target_epoch_s() == 0,
        };
        use_fb.then_some(fb)
    }

    /// Returns `true` when formatting this row depends on the live wall clock (`now_epoch_s`)
    /// rather than producing static output (`Time`, `Date`, or empty-anchor fallback).
    #[inline]
    pub fn is_time_varying(&self) -> bool {
        match self.mode() {
            DateTextMode::Timer | DateTextMode::BoundedCountdown => {
                self.target_epoch_s() != 0 || self.start_epoch_s() != 0
            }
            DateTextMode::Relative | DateTextMode::Offset => {
                self.target_epoch_s() != 0 || self.fallback().is_empty()
            }
            DateTextMode::Time | DateTextMode::Date => false,
        }
    }

    /// Resolves formatted text with zero heap allocations: borrows `fallback` directly when
    /// active (preventing truncation of fallbacks > 64 B), otherwise formats into `buf`.
    #[inline]
    pub fn resolve_str<'b>(&'b self, now_epoch_s: i64, buf: &'b mut StackTextBuf) -> &'b str {
        if let Some(fb) = self.active_fallback() {
            return fb;
        }
        buf.clear();
        self.format_into_writer(now_epoch_s, buf);
        buf.as_str()
    }

    /// Formats this [`DateText`] row deterministically at `now_epoch_s` into `buf`.
    #[inline]
    pub fn format_at(&self, now_epoch_s: i64, buf: &mut String) {
        self.format_into_writer(now_epoch_s, buf);
    }

    /// Formats this [`DateText`] row into any [`core::fmt::Write`] buffer (e.g. a stack buffer).
    #[inline]
    pub fn format_into_writer(&self, now_epoch_s: i64, out: &mut impl core::fmt::Write) {
        DateText::format_into(
            self.start_epoch_s(),
            self.target_epoch_s(),
            self.mode(),
            self.fallback(),
            now_epoch_s,
            out,
        );
    }

    /// Returns the primary non-zero anchor epoch for `<time datetime="...">`, if any.
    #[inline]
    pub fn datetime_epoch_s(&self) -> Option<i64> {
        if self.target_epoch_s() != 0 {
            Some(self.target_epoch_s())
        } else if self.start_epoch_s() != 0 {
            Some(self.start_epoch_s())
        } else {
            None
        }
    }
}

impl DateTextValue {
    /// Formats this row deterministically at `now_epoch_s` into `buf`.
    #[inline]
    pub fn format_at(&self, now_epoch_s: i64, buf: &mut String) {
        DateText::format_into(
            self.start_epoch_s,
            self.target_epoch_s,
            self.mode,
            &self.fallback,
            now_epoch_s,
            buf,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    nativeview_test_support::install_counting_allocator!();

    fn fmt(start: i64, target: i64, mode: DateTextMode, fallback: &str, now: i64) -> String {
        let mut s = String::new();
        DateText::format_into(start, target, mode, fallback, now, &mut s);
        s
    }

    #[test]
    fn date_text_mode_discriminants_and_labels() {
        assert_eq!(DateTextMode::Timer as u8, 0);
        assert_eq!(DateTextMode::BoundedCountdown as u8, 1);
        assert_eq!(DateTextMode::Relative as u8, 2);
        assert_eq!(DateTextMode::Time as u8, 3);
        assert_eq!(DateTextMode::Date as u8, 4);
        assert_eq!(DateTextMode::Offset as u8, 5);
        assert_eq!(DateTextMode::BoundedCountdown.as_str(), "bounded-countdown");
    }

    #[test]
    fn formatter_covers_bounded_countdown_timer_relative_offset_time_date_and_fallback() {
        // Bounded countdown clamps cleanly at 0:00 and respects start bound.
        assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 900), "1:35");
        assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 1030), "1:05");
        assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 1095), "0:00");
        assert_eq!(fmt(1000, 1095, DateTextMode::BoundedCountdown, "--", 2000), "0:00");
        assert_eq!(fmt(0, 0, DateTextMode::BoundedCountdown, "Done", 2000), "Done");

        // Timer counts elapsed from start_epoch_s or distance to/from target_epoch_s.
        assert_eq!(fmt(1000, 0, DateTextMode::Timer, "--", 4665), "1:01:05");
        assert_eq!(fmt(0, 1060, DateTextMode::Timer, "--", 1000), "1:00");
        assert_eq!(fmt(0, 1060, DateTextMode::Timer, "--", 1075), "0:15");
        assert_eq!(fmt(0, 0, DateTextMode::Timer, "Idle", 1000), "Idle");

        // Relative and signed offset.
        assert_eq!(fmt(0, 1045, DateTextMode::Relative, "", 1000), "45s");
        assert_eq!(fmt(0, 1300, DateTextMode::Relative, "", 1000), "5m");
        assert_eq!(fmt(0, 9100, DateTextMode::Relative, "", 1000), "2h 15m");
        assert_eq!(fmt(0, 1000 + 3 * 86_400, DateTextMode::Relative, "", 1000), "3d");
        assert_eq!(fmt(0, 1000, DateTextMode::Offset, "", 1000), "now");
        assert_eq!(fmt(0, 1300, DateTextMode::Offset, "", 1000), "+5m");
        assert_eq!(fmt(0, 700, DateTextMode::Offset, "", 1000), "-5m");

        // UTC Time & Date (including leap day 2024-02-29T14:05:09Z = 1709215509).
        assert_eq!(fmt(0, 1_709_215_509, DateTextMode::Time, "", 0), "14:05");
        assert_eq!(fmt(0, 1_709_215_509, DateTextMode::Date, "", 0), "2024-02-29");
        let mut iso = String::new();
        write_iso8601_utc(1_709_215_509, &mut iso);
        assert_eq!(iso, "2024-02-29T14:05:09Z");
        // Pre-1970 negative epoch (1969-12-31T23:59:59Z = -1).
        iso.clear();
        write_iso8601_utc(-1, &mut iso);
        assert_eq!(iso, "1969-12-31T23:59:59Z");
    }

    #[test]
    fn date_text_table_roundtrip_and_zero_alloc_buffer_reuse() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        let authored = DateTextValue {
            start_epoch_s: 1_700_000_000,
            target_epoch_s: 1_700_000_125,
            mode: DateTextMode::BoundedCountdown,
            fallback: "0:00".to_owned(),
        };
        authored.write(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<DateText>(n).expect("date_text row");
        assert_eq!(row.start_epoch_s(), 1_700_000_000);
        assert_eq!(row.target_epoch_s(), 1_700_000_125);
        assert_eq!(row.mode(), DateTextMode::BoundedCountdown);
        assert_eq!(row.fallback(), "0:00");
        assert_eq!(row.datetime_epoch_s(), Some(1_700_000_125));

        let mut buf = String::with_capacity(64);
        let (_, allocs_row) = nativeview_test_support::count_allocs(|| {
            buf.clear();
            row.format_at(1_700_000_060, &mut buf);
            buf.clear();
            authored.format_at(1_700_000_200, &mut buf);
        });
        assert_eq!(allocs_row, 0, "format_into / format_at buffer reuse must be 0-alloc");
        assert_eq!(buf, "0:00");

        let mut stack = StackTextBuf::new();
        let (resolved, allocs_stack) = nativeview_test_support::count_allocs(|| {
            row.resolve_str(1_700_000_060, &mut stack).len()
        });
        assert_eq!(allocs_stack, 0);
        assert_eq!(resolved, "1:05".len());
        assert_eq!(stack.as_str(), "1:05");
    }

    #[test]
    fn handles_i64_extremes_negative_years_and_untruncated_long_fallback() {
        // Negative years: 0000-01-01T00:00:00Z = -62_167_219_200; one second earlier is -0001-12-31.
        let mut iso = StackTextBuf::new();
        write_iso8601_utc(-62_167_219_200, &mut iso);
        assert_eq!(iso.as_str(), "0000-01-01T00:00:00Z");
        iso.clear();
        write_iso8601_utc(-62_167_219_201, &mut iso);
        assert_eq!(iso.as_str(), "-0001-12-31T23:59:59Z");
        assert_eq!(fmt(0, -62_167_219_201, DateTextMode::Date, "", 0), "-0001-12-31");

        // i64::MIN / i64::MAX must never panic or overflow across any mode or ISO-8601 output.
        for epoch in [i64::MIN, i64::MAX] {
            let (year, month, day, hour, minute, second) = utc_components(epoch);
            assert!((1..=12).contains(&month));
            assert!((1..=31).contains(&day));
            assert!(hour < 24 && minute < 60 && second < 60);
            if epoch == i64::MIN {
                assert!(year < 0);
            } else {
                assert!(year > 0);
            }
            iso.clear();
            write_iso8601_utc(epoch, &mut iso);
            assert!(iso.as_str().ends_with('Z'), "{}", iso.as_str());
        }
        assert!(!fmt(i64::MIN, i64::MAX, DateTextMode::Timer, "", 0).is_empty());
        assert!(!fmt(i64::MIN, i64::MAX, DateTextMode::BoundedCountdown, "", i64::MIN).is_empty());
        assert_eq!(
            fmt(i64::MIN, i64::MAX, DateTextMode::BoundedCountdown, "", i64::MAX),
            "0:00"
        );
        assert!(fmt(0, i64::MAX, DateTextMode::Offset, "", i64::MIN).starts_with('+'));
        assert!(fmt(0, i64::MIN, DateTextMode::Offset, "", i64::MAX).starts_with('-'));
        assert!(!fmt(0, i64::MAX, DateTextMode::Relative, "", i64::MIN).is_empty());

        // Long fallback (> 64 B) is borrowed verbatim without truncation or heap allocation.
        let long_fb = "A".repeat(80) + "_TAIL_MARKER";
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<DateText>(n)
            .mode(DateTextMode::Timer)
            .fallback(&long_fb);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        let row = store.try_row::<DateText>(n).expect("row");
        assert!(!row.is_time_varying());
        let mut stack = StackTextBuf::new();
        let (len, allocs) = nativeview_test_support::count_allocs(|| {
            let s = row.resolve_str(1000, &mut stack);
            assert_eq!(s, long_fb);
            s.len()
        });
        assert_eq!(len, long_fb.len());
        assert_eq!(allocs, 0);
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    struct Index;
}
