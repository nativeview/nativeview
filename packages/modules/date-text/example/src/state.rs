//! Deterministic reference epochs, `DateTextMode` metadata, and timestamp presets for the
//! standalone `DateText` showcase.

use nativeview_date_text::{DateText, DateTextMode, StackTextBuf, write_iso8601_utc};

/// Default deterministic reference epoch (`2024-02-29T14:05:09Z` — leap day UTC).
pub const EPOCH_LEAP_DAY_2024: i64 = 1_709_215_509;
/// Future reference epoch (`2030-06-21T12:00:00Z`).
pub const EPOCH_SOLSTICE_2030: i64 = 1_908_273_600;
/// Pre-Unix-epoch reference timestamp (`1969-12-31T23:59:59Z`).
pub const EPOCH_PRE_1970: i64 = -1;

/// Alias for the default deterministic reference clock used by headless Skia and browser tests.
pub const REFERENCE_EPOCH_S: i64 = EPOCH_LEAP_DAY_2024;

/// Step applied by the `-60s` / `+60s` interactive target nudge controls.
pub const NUDGE_STEP_S: i64 = 60;

/// Every [`DateTextMode`] variant in display order.
pub const ALL_MODES: [DateTextMode; 6] = [
    DateTextMode::Timer,
    DateTextMode::BoundedCountdown,
    DateTextMode::Relative,
    DateTextMode::Offset,
    DateTextMode::Time,
    DateTextMode::Date,
];

/// Human-readable toolbar label for `mode`.
#[must_use]
pub const fn mode_label(mode: DateTextMode) -> &'static str {
    match mode {
        DateTextMode::Timer => "Timer",
        DateTextMode::BoundedCountdown => "Countdown",
        DateTextMode::Relative => "Relative",
        DateTextMode::Offset => "Offset",
        DateTextMode::Time => "UTC Time",
        DateTextMode::Date => "UTC Date",
    }
}

/// Stable `test_id` for the toolbar button selecting `mode`.
#[must_use]
pub const fn mode_test_id(mode: DateTextMode) -> &'static str {
    match mode {
        DateTextMode::Timer => "mode-btn-timer",
        DateTextMode::BoundedCountdown => "mode-btn-bounded-countdown",
        DateTextMode::Relative => "mode-btn-relative",
        DateTextMode::Offset => "mode-btn-offset",
        DateTextMode::Time => "mode-btn-time",
        DateTextMode::Date => "mode-btn-date",
    }
}

/// Stable `test_id` for the live side-by-side comparison `DateText` node of `mode`.
#[must_use]
pub const fn compare_test_id(mode: DateTextMode) -> &'static str {
    match mode {
        DateTextMode::Timer => "compare-date-text-timer",
        DateTextMode::BoundedCountdown => "compare-date-text-bounded-countdown",
        DateTextMode::Relative => "compare-date-text-relative",
        DateTextMode::Offset => "compare-date-text-offset",
        DateTextMode::Time => "compare-date-text-time",
        DateTextMode::Date => "compare-date-text-date",
    }
}

/// Concise factual description of `mode`.
#[must_use]
pub const fn mode_description(mode: DateTextMode) -> &'static str {
    match mode {
        DateTextMode::Timer => "Elapsed stopwatch or unsigned distance to/from target",
        DateTextMode::BoundedCountdown => "Countdown clamped to 0:00 once target is reached",
        DateTextMode::Relative => "Unsigned compact relative duration (s / m / h / d)",
        DateTextMode::Offset => "Signed relative offset (+future / -past / now)",
        DateTextMode::Time => "Static UTC wall-clock time (HH:MM)",
        DateTextMode::Date => "Static UTC calendar date (YYYY-MM-DD)",
    }
}

/// Timestamp scenario presets exercising future targets, past targets, elapsed stopwatches,
/// and unset fallback text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampPreset {
    SoonFuture,
    LongFuture,
    RecentPast,
    ElapsedStopwatch,
    UnsetFallback,
}

impl TimestampPreset {
    pub const ALL: [Self; 5] = [
        Self::SoonFuture,
        Self::LongFuture,
        Self::RecentPast,
        Self::ElapsedStopwatch,
        Self::UnsetFallback,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SoonFuture => "+2m 30s",
            Self::LongFuture => "+2h 15m",
            Self::RecentPast => "-45m",
            Self::ElapsedStopwatch => "Stopwatch",
            Self::UnsetFallback => "Fallback",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::SoonFuture => "preset-btn-soon",
            Self::LongFuture => "preset-btn-long",
            Self::RecentPast => "preset-btn-past",
            Self::ElapsedStopwatch => "preset-btn-stopwatch",
            Self::UnsetFallback => "preset-btn-fallback",
        }
    }
}

/// Reference UTC epoch presets selectable in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpochPreset {
    LeapDay2024,
    Solstice2030,
    Pre1970,
}

impl EpochPreset {
    pub const ALL: [Self; 3] = [Self::LeapDay2024, Self::Solstice2030, Self::Pre1970];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LeapDay2024 => "2024-02-29",
            Self::Solstice2030 => "2030-06-21",
            Self::Pre1970 => "1969-12-31",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::LeapDay2024 => "epoch-btn-leap2024",
            Self::Solstice2030 => "epoch-btn-solstice2030",
            Self::Pre1970 => "epoch-btn-pre1970",
        }
    }

    #[must_use]
    pub const fn epoch_s(self) -> i64 {
        match self {
            Self::LeapDay2024 => EPOCH_LEAP_DAY_2024,
            Self::Solstice2030 => EPOCH_SOLSTICE_2030,
            Self::Pre1970 => EPOCH_PRE_1970,
        }
    }
}

/// Resolved `nv.date_text` row parameters derived from the active preset, anchor epoch, and nudge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTextSpec {
    pub start_epoch_s: i64,
    pub target_epoch_s: i64,
    pub mode: DateTextMode,
    pub fallback: &'static str,
}

impl DateTextSpec {
    /// Resolves `(start_epoch_s, target_epoch_s, fallback)` for `(preset, anchor_epoch_s, nudge_s, mode)`.
    #[must_use]
    pub const fn resolve(
        preset: TimestampPreset,
        anchor_epoch_s: i64,
        nudge_s: i64,
        mode: DateTextMode,
    ) -> Self {
        match preset {
            TimestampPreset::SoonFuture => Self {
                start_epoch_s: anchor_epoch_s.saturating_sub(30),
                target_epoch_s: anchor_epoch_s.saturating_add(150).saturating_add(nudge_s),
                mode,
                fallback: "--",
            },
            TimestampPreset::LongFuture => Self {
                start_epoch_s: anchor_epoch_s,
                target_epoch_s: anchor_epoch_s.saturating_add(8_100).saturating_add(nudge_s),
                mode,
                fallback: "--",
            },
            TimestampPreset::RecentPast => Self {
                start_epoch_s: anchor_epoch_s.saturating_sub(2_700),
                target_epoch_s: anchor_epoch_s.saturating_sub(2_700).saturating_add(nudge_s),
                mode,
                fallback: "--",
            },
            TimestampPreset::ElapsedStopwatch => Self {
                start_epoch_s: anchor_epoch_s.saturating_sub(3_665).saturating_sub(nudge_s),
                target_epoch_s: 0,
                mode,
                fallback: "Idle",
            },
            TimestampPreset::UnsetFallback => Self {
                start_epoch_s: 0,
                target_epoch_s: 0,
                mode,
                fallback: "<no deadline>",
            },
        }
    }

    /// Primary non-zero anchor epoch mirrored to `<time datetime="...">`, matching `DateTextRef::datetime_epoch_s`.
    #[must_use]
    pub const fn datetime_epoch_s(self) -> Option<i64> {
        if self.target_epoch_s != 0 {
            Some(self.target_epoch_s)
        } else if self.start_epoch_s != 0 {
            Some(self.start_epoch_s)
        } else {
            None
        }
    }

    /// Whether formatting depends on wall-clock time rather than staying static.
    #[must_use]
    pub const fn is_time_varying(self) -> bool {
        match self.mode {
            DateTextMode::Timer | DateTextMode::BoundedCountdown => {
                self.target_epoch_s != 0 || self.start_epoch_s != 0
            }
            DateTextMode::Relative | DateTextMode::Offset => {
                self.target_epoch_s != 0 || self.fallback.is_empty()
            }
            DateTextMode::Time | DateTextMode::Date => false,
        }
    }

    /// Formats the deterministic string at `now_epoch_s` into a stack buffer and returns an owned `String`.
    #[must_use]
    pub fn format_preview(self, now_epoch_s: i64) -> String {
        let mut buf = StackTextBuf::new();
        DateText::format_into(
            self.start_epoch_s,
            self.target_epoch_s,
            self.mode,
            self.fallback,
            now_epoch_s,
            &mut buf,
        );
        buf.as_str().to_owned()
    }

    /// Formats the primary ISO-8601 UTC anchor string (or `"none"` when unset).
    #[must_use]
    pub fn iso8601_label(self) -> String {
        let Some(epoch_s) = self.datetime_epoch_s() else {
            return "none".to_owned();
        };
        let mut buf = StackTextBuf::new();
        write_iso8601_utc(epoch_s, &mut buf);
        buf.as_str().to_owned()
    }
}
