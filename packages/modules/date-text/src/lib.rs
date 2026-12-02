//! Standalone live date/timer text capability (`packages/modules/date-text`).
//!
//! Pure-spec root crate with zero backend, Dioxus, or `nve-ui` dependencies: defines
//! [`DateTextMode`] (`#[derive(WordEnum)]`), [`DateText`] (`#[derive(NveTable)]`, `nve.date_text`),
//! [`DateTextRow`], and deterministic pure-Rust formatting (`format_at`, `write_iso8601_utc`)
//! shared by SSR, Skia, and static hosts.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_store::{NodeId, NveTable, Str, Transaction, WordEnum};

/// Formatting mode of a [`DateText`] node.
///
/// Wire discriminants `0..=5` are mirrored into foreign host headers via `nve codegen abi`.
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

/// Live date / countdown / timer text node table (`nve.date_text`).
#[derive(NveTable)]
#[nve_table(name = "nve.date_text", storage = "sparse", flags = "publish")]
pub struct DateText {
    #[effect(paint)]
    pub start_epoch_s: i64,
    #[effect(paint)]
    pub target_epoch_s: i64,
    #[effect(paint)]
    pub mode: DateTextMode,
    #[effect(paint)]
    pub fallback: Str,
}

/// Converts Unix `epoch_s` into UTC `(year, month, day, hour, minute, second)` using Howard
/// Hinnant's exact civil-from-days integer algorithm (handles leap years and negative epochs).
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

    /// Formats this struct's fields (without `fallback` string) at `now_epoch_s` into `buf`.
    #[inline]
    pub fn format_at(&self, now_epoch_s: i64, buf: &mut String) {
        Self::format_into(
            self.start_epoch_s,
            self.target_epoch_s,
            self.mode,
            "",
            now_epoch_s,
            buf,
        );
    }
}

impl DateTextRef<'_> {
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

/// Authored values of one [`DateText`] row, compared by value for zero-churn table writes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DateTextRow {
    pub start_epoch_s: i64,
    pub target_epoch_s: i64,
    pub mode: DateTextMode,
    pub fallback: String,
}

impl DateTextRow {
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

    /// Writes `row` into the [`DateText`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<DateText>(node)
            .start_epoch_s(row.start_epoch_s)
            .target_epoch_s(row.target_epoch_s)
            .mode(row.mode)
            .fallback(&row.fallback);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, NodeStore};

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
        let authored = DateTextRow {
            start_epoch_s: 1_700_000_000,
            target_epoch_s: 1_700_000_125,
            mode: DateTextMode::BoundedCountdown,
            fallback: "0:00".to_owned(),
        };
        DateTextRow::write(&mut tx, n, &authored);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<DateText>(n).expect("date_text row");
        assert_eq!(row.start_epoch_s(), 1_700_000_000);
        assert_eq!(row.target_epoch_s(), 1_700_000_125);
        assert_eq!(row.mode(), DateTextMode::BoundedCountdown);
        assert_eq!(row.fallback(), "0:00");
        assert_eq!(row.datetime_epoch_s(), Some(1_700_000_125));

        let mut buf = String::with_capacity(32);
        row.format_at(1_700_000_060, &mut buf);
        assert_eq!(buf, "1:05");
        buf.clear();
        authored.format_at(1_700_000_200, &mut buf);
        assert_eq!(buf, "0:00");
    }
}
