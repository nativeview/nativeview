//! Live date, countdown, stopwatch, and relative-time text nodes for **Native View Engine**.
//!
//! `nativeview-date-text` defines the sparse [`DateText`] (`nv.date_text`) table, [`DateTextMode`]
//! and [`RelativeTimestampStyle`] formatting styles, stack-allocated [`StackTextBuf`] /
//! [`DateText::format_into`] / [`DateText::format_into_with_options`] /
//! [`DateText::format_tooltip_into`] formatters, timezone & calendar helpers ([`utc_components`],
//! [`zoned_components`], [`resolve_time_zone_offset`], [`write_iso8601_utc`]), and
//! [`DateTextTickHook`] — a boundary-exact `FrameTickHook` that idles at 0% CPU between displayed
//! ticks and wakes only on the exact millisecond a visible string changes.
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

mod natural;
mod tick_hook;
mod tz;
#[cfg(unix)]
mod tz_unix;

pub use natural::{format_natural_relative_into, format_tooltip_into, just_now_label};
pub use tick_hook::{
    DateTextTickHook, next_date_text_change_ms, next_date_text_change_ms_with_options,
};
#[cfg(target_arch = "wasm32")]
pub use tz::{WasmTimeZoneResolver, register_wasm_time_zone_resolver};
pub use tz::{
    ResolvedOffset, classify_intl_dst, is_utc_time_zone, parse_fixed_offset,
    resolve_time_zone_offset, zoned_components,
};

use nativeview_store::{NvTable, Str, WordEnum};

/// Stack-allocated 128-byte UTF-8 scratch buffer shared by `nativeview-date-text-web`,
/// `nativeview-date-text-skia`, and `nativeview-date-text-tui` for zero-heap-allocation
/// date, timer, natural relative, tooltip, and ISO-8601 formatting.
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
    bytes: [u8; 128],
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
            bytes: [0; 128],
            len: 0,
        }
    }

    /// Resets the buffer length to zero without zeroing storage.
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Returns the number of UTF-8 bytes currently written.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when no bytes have been written to the buffer.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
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
    /// Relative duration (`Compact`: `45s`, `5m`, `2h 15m`, `3d`; `Natural`: `just now`, `4m ago`, `2h ago`, `yesterday`, `Mar 15`).
    Relative = 2,
    /// Wall-clock time (`HH:MM`) in `time_zone` (UTC when unset).
    Time = 3,
    /// Calendar date (`YYYY-MM-DD`) in `time_zone` (UTC when unset).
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

/// Presentation style for [`DateTextMode::Relative`] timestamps.
///
/// Wire discriminants `0..=1` are mirrored into foreign host headers via `nv codegen abi`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum RelativeTimestampStyle {
    /// Compact unsigned duration (`45s`, `5m`, `2h 15m`, `3d`).
    #[default]
    Compact = 0,
    /// Natural localized progression: `<60s` `"just now"`, minutes (`"4m ago"`), same-day hours
    /// (`"2h ago"`), local calendar-day `"yesterday"` / `"tomorrow"`, then `"Mar 3"` (same year)
    /// or `"Mar 3, 2025"` (other years).
    Natural = 1,
}

impl RelativeTimestampStyle {
    /// Stable kebab-case style token used in DOM data attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Natural => "natural",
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
    /// Relative formatting style (`Compact` default or `Natural` human-readable progression).
    #[effect(paint)]
    pub relative_style: RelativeTimestampStyle,
    /// Verbatim fallback text rendered when the mode's required epoch anchor(s) are unset (`0`).
    #[effect(paint)]
    pub fallback: Str,
    /// Optional IANA timezone (`"Europe/Berlin"`), fixed offset (`"+02:00"`), `"local"`, or empty (UTC).
    #[effect(paint)]
    pub time_zone: Str,
    /// Optional BCP-47 locale tag (`"en-US"`, `"de-DE"`, `"ar-EG"`, ...); empty defaults to English.
    #[effect(paint)]
    pub locale: Str,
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
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z",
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
    ///
    /// Uses UTC and [`RelativeTimestampStyle::Compact`]; see [`Self::format_into_with_options`]
    /// for timezone, locale, and [`RelativeTimestampStyle::Natural`] formatting.
    #[inline]
    pub fn format_into(
        start_epoch_s: i64,
        target_epoch_s: i64,
        mode: DateTextMode,
        fallback: &str,
        now_epoch_s: i64,
        out: &mut impl core::fmt::Write,
    ) {
        Self::format_into_with_options(
            start_epoch_s,
            target_epoch_s,
            mode,
            RelativeTimestampStyle::Compact,
            "",
            "",
            fallback,
            now_epoch_s,
            out,
        );
    }

    /// Full pure-Rust formatter supporting [`RelativeTimestampStyle::Natural`], IANA/offset/local
    /// `time_zone`, and BCP-47 `locale` with zero heap allocations on fixed/cached timezones.
    #[allow(clippy::too_many_arguments)]
    pub fn format_into_with_options(
        start_epoch_s: i64,
        target_epoch_s: i64,
        mode: DateTextMode,
        relative_style: RelativeTimestampStyle,
        time_zone: &str,
        locale: &str,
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
                match relative_style {
                    RelativeTimestampStyle::Compact => {
                        let delta =
                            (i128::from(target_epoch_s) - i128::from(now_epoch_s)).unsigned_abs();
                        write_compact_duration(delta, out);
                    }
                    RelativeTimestampStyle::Natural => {
                        format_natural_relative_into(
                            target_epoch_s,
                            now_epoch_s,
                            time_zone,
                            locale,
                            out,
                        );
                    }
                }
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
                let (_, _, _, hour, minute, _) = tz::zoned_civil_components(target_epoch_s, time_zone);
                let _ = write!(out, "{hour:02}:{minute:02}");
            }
            DateTextMode::Date => {
                if target_epoch_s == 0 && !fallback.is_empty() {
                    let _ = out.write_str(fallback);
                    return;
                }
                let (year, month, day, _, _, _) = tz::zoned_civil_components(target_epoch_s, time_zone);
                if year < 0 {
                    let _ = write!(out, "-{:04}-{month:02}-{day:02}", year.unsigned_abs());
                } else {
                    let _ = write!(out, "{year:04}-{month:02}-{day:02}");
                }
            }
        }
    }

    /// Formats the hover tooltip displaying exact local time in `time_zone` and exact UTC time.
    #[inline]
    pub fn format_tooltip_into(
        epoch_s: i64,
        time_zone: &str,
        locale: &str,
        out: &mut impl core::fmt::Write,
    ) {
        format_tooltip_into(epoch_s, time_zone, locale, out);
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
    /// active (preventing truncation of fallbacks > 128 B), otherwise formats into `buf`.
    #[inline]
    pub fn resolve_str<'b>(&'b self, now_epoch_s: i64, buf: &'b mut StackTextBuf) -> &'b str {
        if let Some(fb) = self.active_fallback() {
            return fb;
        }
        buf.clear();
        self.format_into_writer(now_epoch_s, buf);
        buf.as_str()
    }

    /// Resolves the hover tooltip text (exact local + UTC time) into `buf`, or `None` when
    /// no anchor epoch is set on this row.
    #[inline]
    pub fn resolve_tooltip_str<'b>(&self, buf: &'b mut StackTextBuf) -> Option<&'b str> {
        let epoch_s = self.datetime_epoch_s()?;
        buf.clear();
        DateText::format_tooltip_into(epoch_s, self.time_zone(), self.locale(), buf);
        Some(buf.as_str())
    }

    /// Formats this [`DateText`] row deterministically at `now_epoch_s` into `buf`.
    #[inline]
    pub fn format_at(&self, now_epoch_s: i64, buf: &mut String) {
        self.format_into_writer(now_epoch_s, buf);
    }

    /// Formats this [`DateText`] row into any [`core::fmt::Write`] buffer (e.g. a stack buffer).
    #[inline]
    pub fn format_into_writer(&self, now_epoch_s: i64, out: &mut impl core::fmt::Write) {
        DateText::format_into_with_options(
            self.start_epoch_s(),
            self.target_epoch_s(),
            self.mode(),
            self.relative_style(),
            self.time_zone(),
            self.locale(),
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
        DateText::format_into_with_options(
            self.start_epoch_s,
            self.target_epoch_s,
            self.mode,
            self.relative_style,
            &self.time_zone,
            &self.locale,
            &self.fallback,
            now_epoch_s,
            buf,
        );
    }
}

#[cfg(test)]
mod tests;

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    struct Index;
}
