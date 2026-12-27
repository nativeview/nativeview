//! Locale-aware date, time, and zoned date-time range formatting
//! (`"Mar 15 – 20, 2026"`, `"15.–20. März 2026"`, `"2:30 – 4:15 PM"`, `"14:30–16:15"`).

#[cfg(feature = "builtin-fallback")]
use crate::format::calendar::{
    CalendarDate, CalendarTime, DateStyle, NameWidth, TimeStyle, builtin_format_date,
    builtin_format_time, effective_hour_cycle, month_name,
};
#[cfg(feature = "builtin-fallback")]
use crate::locale::{LocaleId, UnicodeHourCycle};
#[cfg(feature = "builtin-fallback")]
use crate::tz::ZonedDateTime;

/// Formats a range between two [`CalendarDate`] values, deduplicating shared year and month
/// fields according to CLDR interval conventions.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_date_range(
    locale: &LocaleId,
    start: CalendarDate,
    end: CalendarDate,
    style: DateStyle,
) -> String {
    if start == end {
        return builtin_format_date(locale, start, style);
    }

    let lang = locale.language();
    let region = locale.region();
    let dash = range_separator(lang);

    if style == DateStyle::Short {
        let a = builtin_format_date(locale, start, style);
        let b = builtin_format_date(locale, end, style);
        return format!("{a}{dash}{b}");
    }

    let width = if style == DateStyle::Long {
        NameWidth::Wide
    } else {
        NameWidth::Abbreviated
    };

    if start.year == end.year && start.month == end.month {
        let m = month_name(locale, start.month, width);
        let y = start.year;
        return match (lang, region) {
            ("en", Some("US") | None) => format!("{m} {} – {}, {y}", start.day, end.day),
            ("de", _) => format!("{}.–{}. {m} {y}", start.day, end.day),
            ("fr" | "it" | "nl" | "sv" | "pl" | "cs" | "sk", _) => {
                format!("{}–{} {m} {y}", start.day, end.day)
            }
            ("es" | "pt", _) => format!("{}–{} de {m} de {y}", start.day, end.day),
            ("ja" | "zh", _) => format!("{y}年{}月{}日～{}日", start.month, start.day, end.day),
            ("ko", _) => format!("{y}년 {}월 {}일 ~ {}일", start.month, start.day, end.day),
            _ => format!("{}–{} {m} {y}", start.day, end.day),
        };
    }

    if start.year == end.year {
        let m1 = month_name(locale, start.month, width);
        let m2 = month_name(locale, end.month, width);
        let y = start.year;
        return match (lang, region) {
            ("en", Some("US") | None) => format!("{m1} {} – {m2} {}, {y}", start.day, end.day),
            ("de", _) => format!("{}. {m1} – {}. {m2} {y}", start.day, end.day),
            ("ja" | "zh", _) => {
                format!("{y}年{}月{}日～{}月{}日", start.month, start.day, end.month, end.day)
            }
            ("ko", _) => {
                format!("{y}년 {}월 {}일 ~ {}월 {}일", start.month, start.day, end.month, end.day)
            }
            _ => format!("{} {m1} – {} {m2} {y}", start.day, end.day),
        };
    }

    let a = builtin_format_date(locale, start, style);
    let b = builtin_format_date(locale, end, style);
    format!("{a}{dash}{b}")
}

/// Formats a wall-clock time range, deduplicating shared AM/PM period markers in 12-hour locales.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_time_range(
    locale: &LocaleId,
    start: CalendarTime,
    end: CalendarTime,
    style: TimeStyle,
) -> String {
    if start == end {
        return builtin_format_time(locale, start, style);
    }

    let hc = effective_hour_cycle(locale);
    let same_period = (start.hour < 12) == (end.hour < 12);
    if same_period && matches!(hc, UnicodeHourCycle::H11 | UnicodeHourCycle::H12) {
        let fmt_no_meridiem = |t: CalendarTime| {
            let h = match hc {
                UnicodeHourCycle::H11 => t.hour % 12,
                _ => match t.hour % 12 {
                    0 => 12,
                    n => n,
                },
            };
            match style {
                TimeStyle::Short => format!("{h}:{:02}", t.minute),
                TimeStyle::Medium => format!("{h}:{:02}:{:02}", t.minute, t.second),
            }
        };
        let suffix = if end.hour >= 12 { "PM" } else { "AM" };
        return format!(
            "{} – {} {suffix}",
            fmt_no_meridiem(start),
            fmt_no_meridiem(end)
        );
    }

    let a = builtin_format_time(locale, start, style);
    let b = builtin_format_time(locale, end, style);
    let sep = if matches!(hc, UnicodeHourCycle::H23 | UnicodeHourCycle::H24) {
        "–"
    } else {
        " – "
    };
    format!("{a}{sep}{b}")
}

/// Formats a range between two [`ZonedDateTime`] instants (sharing the date when on the same local day).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_zoned_date_time_range(
    locale: &LocaleId,
    start: &ZonedDateTime,
    end: &ZonedDateTime,
    date_style: DateStyle,
    time_style: TimeStyle,
) -> String {
    if start.date() == end.date() && start.offset_seconds() == end.offset_seconds() {
        let d = builtin_format_date(locale, start.date(), date_style);
        let tr = builtin_format_time_range(locale, start.time(), end.time(), time_style);
        return format!("{d}, {tr} {}", start.abbreviation());
    }
    let a_d = builtin_format_date(locale, start.date(), date_style);
    let a_t = builtin_format_time(locale, start.time(), time_style);
    let b_d = builtin_format_date(locale, end.date(), date_style);
    let b_t = builtin_format_time(locale, end.time(), time_style);
    format!(
        "{a_d}, {a_t} {} – {b_d}, {b_t} {}",
        start.abbreviation(),
        end.abbreviation()
    )
}

#[cfg(feature = "builtin-fallback")]
fn range_separator(lang: &str) -> &'static str {
    match lang {
        "ja" | "zh" => "～",
        "ko" => " ~ ",
        _ => " – ",
    }
}
