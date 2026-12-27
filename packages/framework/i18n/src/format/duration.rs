//! Localized duration formatting (`Intl.DurationFormat` semantics: `Long`,
//! `Short`, `Narrow`, and `Digital` styles with CLDR plural rules).

#[cfg(feature = "builtin-fallback")]
use crate::format::number::builtin_format_integer;
#[cfg(feature = "builtin-fallback")]
use crate::locale::LocaleId;
#[cfg(feature = "builtin-fallback")]
use crate::plural::{PluralCategory, PluralKind, PluralOperands, builtin_plural_category};

/// Display style for localized duration formatting (`Intl.DurationFormat`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DurationStyle {
    /// Full unit words (`"2 hours, 15 minutes"`).
    #[default]
    Long = 0,
    /// Abbreviated unit labels (`"2 hr, 15 min"`).
    Short = 1,
    /// Compact unit symbols (`"2h 15m"`).
    Narrow = 2,
    /// Clock-style digital display (`"2:15:00"`).
    Digital = 3,
}

impl DurationStyle {
    /// Returns the `Intl.DurationFormat` `style` option string.
    #[inline]
    pub const fn as_intl_str(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Short => "short",
            Self::Narrow => "narrow",
            Self::Digital => "digital",
        }
    }
}

/// Component breakdown of a duration for localized formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DurationParts {
    /// Whole years.
    pub years: u64,
    /// Whole months.
    pub months: u64,
    /// Whole weeks.
    pub weeks: u64,
    /// Whole days.
    pub days: u64,
    /// Whole hours.
    pub hours: u64,
    /// Whole minutes.
    pub minutes: u64,
    /// Whole seconds.
    pub seconds: u64,
    /// Whole milliseconds.
    pub milliseconds: u64,
}

impl DurationParts {
    /// Creates an all-zero [`DurationParts`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            years: 0,
            months: 0,
            weeks: 0,
            days: 0,
            hours: 0,
            minutes: 0,
            seconds: 0,
            milliseconds: 0,
        }
    }

    /// Decomposes total seconds into `(days, hours, minutes, seconds)`.
    #[inline]
    pub const fn from_total_seconds(total_seconds: u64) -> Self {
        let days = total_seconds / 86_400;
        let rem = total_seconds % 86_400;
        let hours = rem / 3_600;
        let rem = rem % 3_600;
        let minutes = rem / 60;
        let seconds = rem % 60;
        Self {
            years: 0,
            months: 0,
            weeks: 0,
            days,
            hours,
            minutes,
            seconds,
            milliseconds: 0,
        }
    }

    /// Sets `years`.
    #[inline]
    pub const fn with_years(mut self, years: u64) -> Self {
        self.years = years;
        self
    }

    /// Sets `months`.
    #[inline]
    pub const fn with_months(mut self, months: u64) -> Self {
        self.months = months;
        self
    }

    /// Sets `weeks`.
    #[inline]
    pub const fn with_weeks(mut self, weeks: u64) -> Self {
        self.weeks = weeks;
        self
    }

    /// Sets `days`.
    #[inline]
    pub const fn with_days(mut self, days: u64) -> Self {
        self.days = days;
        self
    }

    /// Sets `hours`.
    #[inline]
    pub const fn with_hours(mut self, hours: u64) -> Self {
        self.hours = hours;
        self
    }

    /// Sets `minutes`.
    #[inline]
    pub const fn with_minutes(mut self, minutes: u64) -> Self {
        self.minutes = minutes;
        self
    }

    /// Sets `seconds`.
    #[inline]
    pub const fn with_seconds(mut self, seconds: u64) -> Self {
        self.seconds = seconds;
        self
    }

    /// Sets `milliseconds`.
    #[inline]
    pub const fn with_milliseconds(mut self, milliseconds: u64) -> Self {
        self.milliseconds = milliseconds;
        self
    }
}

/// Formats `parts` using pure-Rust CLDR duration rules and locale plural forms.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_duration(
    locale: &LocaleId,
    parts: DurationParts,
    style: DurationStyle,
) -> String {
    if style == DurationStyle::Digital {
        return format_digital(locale, parts);
    }

    let entries: [(usize, u64); 8] = [
        (0, parts.years),
        (1, parts.months),
        (2, parts.weeks),
        (3, parts.days),
        (4, parts.hours),
        (5, parts.minutes),
        (6, parts.seconds),
        (7, parts.milliseconds),
    ];

    let mut rendered: Vec<String> = Vec::with_capacity(4);
    for (idx, val) in entries {
        if val > 0 {
            rendered.push(format_unit(locale, idx, val, style));
        }
    }
    if rendered.is_empty() {
        rendered.push(format_unit(locale, 6, 0, style));
    }

    let sep = match (locale.language(), style) {
        ("ja" | "zh", DurationStyle::Narrow) => "",
        ("ar", DurationStyle::Long) => " و",
        (_, DurationStyle::Narrow) => " ",
        _ => ", ",
    };
    rendered.join(sep)
}

#[cfg(feature = "builtin-fallback")]
fn format_digital(locale: &LocaleId, parts: DurationParts) -> String {
    let mut prefix: Vec<String> = Vec::new();
    for (idx, val) in [
        (0, parts.years),
        (1, parts.months),
        (2, parts.weeks),
        (3, parts.days),
    ] {
        if val > 0 {
            prefix.push(format_unit(locale, idx, val, DurationStyle::Short));
        }
    }
    let clock = if parts.milliseconds > 0 {
        format!(
            "{}:{:02}:{:02}.{:03}",
            parts.hours, parts.minutes, parts.seconds, parts.milliseconds
        )
    } else {
        format!("{}:{:02}:{:02}", parts.hours, parts.minutes, parts.seconds)
    };
    if prefix.is_empty() {
        clock
    } else {
        format!("{}, {clock}", prefix.join(", "))
    }
}

#[cfg(feature = "builtin-fallback")]
fn format_unit(locale: &LocaleId, unit_idx: usize, value: u64, style: DurationStyle) -> String {
    let num = i64::try_from(value)
        .map(|v| builtin_format_integer(locale, v))
        .unwrap_or_else(|_| value.to_string());
    let op = PluralOperands::from_u64(value);
    let cat = builtin_plural_category(locale, PluralKind::Cardinal, op);
    let lang = locale.language();

    match style {
        DurationStyle::Narrow => {
            const EN: [&str; 8] = ["y", "mo", "w", "d", "h", "m", "s", "ms"];
            const DE: [&str; 8] = ["J", "M", "W", "T", "Std.", "Min.", "Sek.", "ms"];
            const FR: [&str; 8] = ["a", "m", "sem.", "j", "h", "min", "s", "ms"];
            const JA: [&str; 8] = ["年", "か月", "週間", "日", "時間", "分", "秒", "ミリ秒"];
            const ZH: [&str; 8] = ["年", "个月", "周", "天", "小时", "分钟", "秒", "毫秒"];
            const KO: [&str; 8] = ["년", "개월", "주", "일", "시간", "분", "초", "밀리초"];
            const AR: [&str; 8] = ["سنة", "شهر", "أسبوع", "يوم", "س", "د", "ث", "م.ث"];
            let u = match lang {
                "de" => DE[unit_idx],
                "fr" => FR[unit_idx],
                "ja" => JA[unit_idx],
                "zh" => ZH[unit_idx],
                "ko" => KO[unit_idx],
                "ar" => AR[unit_idx],
                _ => EN[unit_idx],
            };
            if matches!(lang, "de" | "ar") {
                format!("{num}\u{00A0}{u}")
            } else {
                format!("{num}{u}")
            }
        }
        DurationStyle::Short => {
            const EN: [&str; 8] = ["yr", "mth", "wk", "day", "hr", "min", "sec", "ms"];
            const EN_PL: [&str; 8] = ["yrs", "mths", "wks", "days", "hrs", "mins", "secs", "ms"];
            const DE: [&str; 8] = ["J.", "Mon.", "Wo.", "Tg.", "Std.", "Min.", "Sek.", "ms"];
            const FR: [&str; 8] = ["an", "mois", "sem.", "j", "h", "min", "s", "ms"];
            const ES: [&str; 8] = ["a", "m", "sem.", "d", "h", "min", "s", "ms"];
            const JA: [&str; 8] = ["年", "か月", "週間", "日", "時間", "分", "秒", "ミリ秒"];
            const ZH: [&str; 8] = ["年", "个月", "周", "天", "小时", "分钟", "秒", "毫秒"];
            const KO: [&str; 8] = ["년", "개월", "주", "일", "시간", "분", "초", "밀리초"];
            const AR: [&str; 8] = ["سنة", "شهر", "أسبوع", "يوم", "ساعة", "دقيقة", "ثانية", "ملي ثانية"];
            let u = match lang {
                "de" => DE[unit_idx],
                "fr" => FR[unit_idx],
                "es" => ES[unit_idx],
                "ja" => JA[unit_idx],
                "zh" => ZH[unit_idx],
                "ko" => KO[unit_idx],
                "ar" => AR[unit_idx],
                _ => {
                    if cat == PluralCategory::One {
                        EN[unit_idx]
                    } else {
                        EN_PL[unit_idx]
                    }
                }
            };
            if matches!(lang, "ja" | "zh" | "ko") {
                format!("{num}{u}")
            } else {
                format!("{num} {u}")
            }
        }
        DurationStyle::Long | DurationStyle::Digital => {
            const EN_ONE: [&str; 8] = [
                "year", "month", "week", "day", "hour", "minute", "second", "millisecond",
            ];
            const EN_OTHER: [&str; 8] = [
                "years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds",
            ];
            const DE_ONE: [&str; 8] = [
                "Jahr", "Monat", "Woche", "Tag", "Stunde", "Minute", "Sekunde", "Millisekunde",
            ];
            const DE_OTHER: [&str; 8] = [
                "Jahre", "Monate", "Wochen", "Tage", "Stunden", "Minuten", "Sekunden", "Millisekunden",
            ];
            const FR_ONE: [&str; 8] = [
                "an", "mois", "semaine", "jour", "heure", "minute", "seconde", "milliseconde",
            ];
            const FR_OTHER: [&str; 8] = [
                "ans", "mois", "semaines", "jours", "heures", "minutes", "secondes", "millisecondes",
            ];
            const ES_ONE: [&str; 8] = [
                "año", "mes", "semana", "día", "hora", "minuto", "segundo", "milisegundo",
            ];
            const ES_OTHER: [&str; 8] = [
                "años", "meses", "semanas", "días", "horas", "minutos", "segundos", "milisegundos",
            ];
            const JA: [&str; 8] = ["年", "か月", "週間", "日", "時間", "分", "秒", "ミリ秒"];
            const ZH: [&str; 8] = ["年", "个月", "周", "天", "小时", "分钟", "秒钟", "毫秒"];
            const KO: [&str; 8] = ["년", "개월", "주", "일", "시간", "분", "초", "밀리초"];
            const AR_ONE: [&str; 8] = [
                "سنة", "شهر", "أسبوع", "يوم", "ساعة", "دقيقة", "ثانية", "ملي ثانية",
            ];
            const AR_TWO: [&str; 8] = [
                "سنتان", "شهران", "أسبوعان", "يومان", "ساعتان", "دقيقتان", "ثانيتان", "ملي ثانيتين",
            ];
            const AR_FEW: [&str; 8] = [
                "سنوات", "أشهر", "أسابيع", "أيام", "ساعات", "دقائق", "ثوانٍ", "ملي ثانية",
            ];
            match lang {
                "de" => {
                    let u = if cat == PluralCategory::One { DE_ONE[unit_idx] } else { DE_OTHER[unit_idx] };
                    format!("{num} {u}")
                }
                "fr" => {
                    let u = if cat == PluralCategory::One { FR_ONE[unit_idx] } else { FR_OTHER[unit_idx] };
                    format!("{num} {u}")
                }
                "es" => {
                    let u = if cat == PluralCategory::One { ES_ONE[unit_idx] } else { ES_OTHER[unit_idx] };
                    format!("{num} {u}")
                }
                "ja" => format!("{num}{}", JA[unit_idx]),
                "zh" => format!("{num}{}", ZH[unit_idx]),
                "ko" => format!("{num}{}", KO[unit_idx]),
                "ar" => match cat {
                    PluralCategory::One => AR_ONE[unit_idx].to_owned(),
                    PluralCategory::Two => AR_TWO[unit_idx].to_owned(),
                    PluralCategory::Few => format!("{num} {}", AR_FEW[unit_idx]),
                    _ => format!("{num} {}", AR_ONE[unit_idx]),
                },
                _ => {
                    let u = if cat == PluralCategory::One { EN_ONE[unit_idx] } else { EN_OTHER[unit_idx] };
                    format!("{num} {u}")
                }
            }
        }
    }
}
