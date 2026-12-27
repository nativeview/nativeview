//! Relative-time formatting (`"2 hours ago"`, `"in 3 days"`, `"vor 2 Stunden"`, ...),
//! reusing CLDR cardinal plural rules and locale integer formatting.

#[cfg(feature = "builtin-fallback")]
use crate::format::calendar::{
    CalendarDate, DateStyle, NameWidth, TimeStyle, builtin_format_date, builtin_format_time,
    month_name,
};
#[cfg(feature = "builtin-fallback")]
use crate::format::number::builtin_format_integer;
#[cfg(feature = "builtin-fallback")]
use crate::locale::LocaleId;
#[cfg(feature = "builtin-fallback")]
use crate::plural::{PluralCategory, PluralKind, PluralOperands, builtin_plural_category};
#[cfg(feature = "builtin-fallback")]
use crate::tz::ZonedDateTime;

/// Presentation style for relative timestamps.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RelativeTimestampStyle {
    /// Compact duration form (`45s`, `5m`, `2h 15m`, `3d`).
    #[default]
    Compact = 0,
    /// Natural localized progression: `<60s` `"just now"`, minutes (`"4m ago"`), same-day hours
    /// (`"2h ago"`), local calendar-day `"yesterday"` / `"tomorrow"`, then `"Mar 3"` (same year)
    /// or `"Mar 3, 2025"` (other years).
    Natural = 1,
}

/// Unit for relative-time formatting.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelativeUnit {
    /// Seconds (`"2 seconds ago"`, `"in 5 seconds"`).
    Second = 0,
    /// Minutes (`"1 minute ago"`, `"in 10 minutes"`).
    Minute = 1,
    /// Hours (`"2 hours ago"`, `"in 3 hours"`).
    Hour = 2,
    /// Days (`"1 day ago"`, `"in 4 days"`).
    Day = 3,
    /// Weeks (`"2 weeks ago"`, `"in 1 week"`).
    Week = 4,
    /// Months (`"3 months ago"`, `"in 6 months"`).
    Month = 5,
    /// Years (`"1 year ago"`, `"in 2 years"`).
    Year = 6,
}

impl RelativeUnit {
    /// Returns the `Intl.RelativeTimeFormat` unit identifier (`"second"`, `"hour"`, `"day"`, ...).
    pub const fn as_intl_str(self) -> &'static str {
        match self {
            Self::Second => "second",
            Self::Minute => "minute",
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    #[cfg(feature = "builtin-fallback")]
    const fn index(self) -> usize {
        self as usize
    }
}

/// Formats a relative time offset using CLDR pluralization and locale integer
/// formatting (`value < 0` = past, `value >= 0` = future).
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_relative_time(
    locale: &LocaleId,
    value: i64,
    unit: RelativeUnit,
) -> String {
    let past = value < 0;
    let abs_u64 = value.unsigned_abs();
    let op = PluralOperands::from_u64(abs_u64);
    let cat = builtin_plural_category(locale, PluralKind::Cardinal, op);
    let num = if let Ok(v) = i64::try_from(abs_u64) {
        builtin_format_integer(locale, v)
    } else {
        abs_u64.to_string()
    };

    match locale.language() {
        "de" => {
            // German dative plural for `vor`/`in`: Sekunden, Minuten, Stunden, Tagen, Wochen, Monaten, Jahren
            const ONE: [&str; 7] = ["Sekunde", "Minute", "Stunde", "Tag", "Woche", "Monat", "Jahr"];
            const MANY: [&str; 7] = ["Sekunden", "Minuten", "Stunden", "Tagen", "Wochen", "Monaten", "Jahren"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("vor {num} {u}") } else { format!("in {num} {u}") }
        }
        "fr" => {
            const ONE: [&str; 7] = ["seconde", "minute", "heure", "jour", "semaine", "mois", "an"];
            const MANY: [&str; 7] = ["secondes", "minutes", "heures", "jours", "semaines", "mois", "ans"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("il y a {num} {u}") } else { format!("dans {num} {u}") }
        }
        "es" => {
            const ONE: [&str; 7] = ["segundo", "minuto", "hora", "día", "semana", "mes", "año"];
            const MANY: [&str; 7] = ["segundos", "minutos", "horas", "días", "semanas", "meses", "años"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("hace {num} {u}") } else { format!("dentro de {num} {u}") }
        }
        "it" => {
            const ONE: [&str; 7] = ["secondo", "minuto", "ora", "giorno", "settimana", "mese", "anno"];
            const MANY: [&str; 7] = ["secondi", "minuti", "ore", "giorni", "settimane", "mesi", "anni"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("{num} {u} fa") } else { format!("tra {num} {u}") }
        }
        "pt" => {
            const ONE: [&str; 7] = ["segundo", "minuto", "hora", "dia", "semana", "mês", "ano"];
            const MANY: [&str; 7] = ["segundos", "minutos", "horas", "dias", "semanas", "meses", "anos"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("há {num} {u}") } else { format!("em {num} {u}") }
        }
        "nl" => {
            const ONE: [&str; 7] = ["seconde", "minuut", "uur", "dag", "week", "maand", "jaar"];
            const MANY: [&str; 7] = ["seconden", "minuten", "uur", "dagen", "weken", "maanden", "jaar"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("{num} {u} geleden") } else { format!("over {num} {u}") }
        }
        "sv" => {
            const ONE: [&str; 7] = ["sekund", "minut", "timme", "dag", "vecka", "månad", "år"];
            const MANY: [&str; 7] = ["sekunder", "minuter", "timmar", "dagar", "veckor", "månader", "år"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("för {num} {u} sedan") } else { format!("om {num} {u}") }
        }
        "pl" => {
            const ONE: [&str; 7] = ["sekundę", "minutę", "godzinę", "dzień", "tydzień", "miesiąc", "rok"];
            const FEW: [&str; 7] = ["sekundy", "minuty", "godziny", "dni", "tygodnie", "miesiące", "lata"];
            const MANY: [&str; 7] = ["sekund", "minut", "godzin", "dni", "tygodni", "miesięcy", "lat"];
            let u = match cat {
                PluralCategory::One => ONE[unit.index()],
                PluralCategory::Few => FEW[unit.index()],
                _ => MANY[unit.index()],
            };
            if past { format!("{num} {u} temu") } else { format!("za {num} {u}") }
        }
        "ru" => {
            const ONE: [&str; 7] = ["секунду", "минуту", "час", "день", "неделю", "месяц", "год"];
            const FEW: [&str; 7] = ["секунды", "минуты", "часа", "дня", "недели", "месяца", "года"];
            const MANY: [&str; 7] = ["секунд", "минут", "часов", "дней", "недель", "месяцев", "лет"];
            let u = match cat {
                PluralCategory::One => ONE[unit.index()],
                PluralCategory::Few => FEW[unit.index()],
                _ => MANY[unit.index()],
            };
            if past { format!("{num} {u} назад") } else { format!("через {num} {u}") }
        }
        "ar" => {
            const ONE: [&str; 7] = ["ثانية", "دقيقة", "ساعة", "يوم", "أسبوع", "شهر", "سنة"];
            const TWO: [&str; 7] = ["ثانيتين", "دقيقتين", "ساعتين", "يومين", "أسبوعين", "شهرين", "سنتين"];
            const FEW: [&str; 7] = ["ثوانٍ", "دقائق", "ساعات", "أيام", "أسابيع", "أشهر", "سنوات"];
            let prefix = if past { "قبل" } else { "خلال" };
            match cat {
                PluralCategory::One => format!("{prefix} {}", ONE[unit.index()]),
                PluralCategory::Two => format!("{prefix} {}", TWO[unit.index()]),
                PluralCategory::Few => format!("{prefix} {num} {}", FEW[unit.index()]),
                _ => format!("{prefix} {num} {}", ONE[unit.index()]),
            }
        }
        "he" | "iw" => {
            const ONE: [&str; 7] = ["שנייה", "דקה", "שעה", "יום", "שבוע", "חודש", "שנה"];
            const TWO: [&str; 7] = ["שתי שניות", "שתי דקות", "שעתיים", "יומיים", "שבועיים", "חודשיים", "שנתיים"];
            const MANY: [&str; 7] = ["שניות", "דקות", "שעות", "ימים", "שבועות", "חודשים", "שנים"];
            let prefix = if past { "לפני" } else { "בעוד" };
            match abs_u64 {
                1 => format!("{prefix} {}", ONE[unit.index()]),
                2 => format!("{prefix} {}", TWO[unit.index()]),
                _ => format!("{prefix} {num} {}", MANY[unit.index()]),
            }
        }
        "ja" => {
            const UNITS: [&str; 7] = ["秒", "分", "時間", "日", "週間", "か月", "年"];
            let u = UNITS[unit.index()];
            if past { format!("{num}{u}前") } else { format!("{num}{u}後") }
        }
        "zh" => {
            const UNITS: [&str; 7] = ["秒钟", "分钟", "小时", "天", "周", "个月", "年"];
            let u = UNITS[unit.index()];
            if past { format!("{num}{u}前") } else { format!("{num}{u}后") }
        }
        "ko" => {
            const UNITS: [&str; 7] = ["초", "분", "시간", "일", "주", "개월", "년"];
            let u = UNITS[unit.index()];
            if past { format!("{num}{u} 전") } else { format!("{num}{u} 후") }
        }
        "tr" => {
            const UNITS: [&str; 7] = ["saniye", "dakika", "saat", "gün", "hafta", "ay", "yıl"];
            let u = UNITS[unit.index()];
            if past { format!("{num} {u} önce") } else { format!("{num} {u} sonra") }
        }
        "vi" => {
            const UNITS: [&str; 7] = ["giây", "phút", "giờ", "ngày", "tuần", "tháng", "năm"];
            let u = UNITS[unit.index()];
            if past { format!("{num} {u} trước") } else { format!("sau {num} {u} nữa") }
        }
        _ => {
            const ONE: [&str; 7] = ["second", "minute", "hour", "day", "week", "month", "year"];
            const MANY: [&str; 7] = ["seconds", "minutes", "hours", "days", "weeks", "months", "years"];
            let u = if cat == PluralCategory::One { ONE[unit.index()] } else { MANY[unit.index()] };
            if past { format!("{num} {u} ago") } else { format!("in {num} {u}") }
        }
    }
}

/// Human-friendly relative-time formatting (`numeric: "auto"`): emits `"now"`,
/// `"today"`, `"yesterday"`, `"tomorrow"` (localized) when applicable, falling
/// back to numeric CLDR relative-time formatting (see [`crate::format_relative_time`]).
///
/// # Examples
///
/// ```rust
/// use nativeview_i18n::{LocaleId, RelativeUnit, format_relative_time_auto};
///
/// let en = LocaleId::en_us();
/// assert_eq!(format_relative_time_auto(&en, -1, RelativeUnit::Day), "yesterday");
/// assert_eq!(format_relative_time_auto(&en, 3, RelativeUnit::Hour), "in 3 hours");
/// ```
#[cfg(feature = "builtin-fallback")]
pub fn format_relative_time_auto(locale: &LocaleId, value: i64, unit: RelativeUnit) -> String {
    let lang = locale.language();
    match (unit, value) {
        (RelativeUnit::Second, 0) => match lang {
            "de" => "jetzt".to_owned(),
            "fr" => "maintenant".to_owned(),
            "es" => "ahora".to_owned(),
            "it" => "ora".to_owned(),
            "pt" => "agora".to_owned(),
            "nl" => "nu".to_owned(),
            "pl" => "teraz".to_owned(),
            "ru" => "сейчас".to_owned(),
            "ja" => "今".to_owned(),
            "zh" => "现在".to_owned(),
            "ko" => "지금".to_owned(),
            "ar" => "الآن".to_owned(),
            "he" | "iw" => "עכשיו".to_owned(),
            _ => "now".to_owned(),
        },
        (RelativeUnit::Day, 0) => match lang {
            "de" => "heute".to_owned(),
            "fr" => "aujourd'hui".to_owned(),
            "es" => "hoy".to_owned(),
            "it" => "oggi".to_owned(),
            "pt" => "hoje".to_owned(),
            "nl" => "vandaag".to_owned(),
            "pl" => "dzisiaj".to_owned(),
            "ru" => "сегодня".to_owned(),
            "ja" => "今日".to_owned(),
            "zh" => "今天".to_owned(),
            "ko" => "오늘".to_owned(),
            "ar" => "اليوم".to_owned(),
            "he" | "iw" => "היום".to_owned(),
            _ => "today".to_owned(),
        },
        (RelativeUnit::Day, -1) => match lang {
            "de" => "gestern".to_owned(),
            "fr" => "hier".to_owned(),
            "es" => "ayer".to_owned(),
            "it" => "ieri".to_owned(),
            "pt" => "ontem".to_owned(),
            "nl" => "gisteren".to_owned(),
            "pl" => "wczoraj".to_owned(),
            "ru" => "вчера".to_owned(),
            "ja" => "昨日".to_owned(),
            "zh" => "昨天".to_owned(),
            "ko" => "어제".to_owned(),
            "ar" => "أمس".to_owned(),
            "he" | "iw" => "אתמול".to_owned(),
            _ => "yesterday".to_owned(),
        },
        (RelativeUnit::Day, 1) => match lang {
            "de" => "morgen".to_owned(),
            "fr" => "demain".to_owned(),
            "es" => "mañana".to_owned(),
            "it" => "domani".to_owned(),
            "pt" => "amanhã".to_owned(),
            "nl" => "morgen".to_owned(),
            "pl" => "jutro".to_owned(),
            "ru" => "завтра".to_owned(),
            "ja" => "明日".to_owned(),
            "zh" => "明天".to_owned(),
            "ko" => "내일".to_owned(),
            "ar" => "غدًا".to_owned(),
            "he" | "iw" => "מחר".to_owned(),
            _ => "tomorrow".to_owned(),
        },
        _ => builtin_format_relative_time(locale, value, unit),
    }
}

/// Localized `"just now"` phrase for sub-minute natural relative timestamps.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn just_now_label(locale: &LocaleId) -> &'static str {
    match locale.language() {
        "de" => "gerade eben",
        "fr" => "à l’instant",
        "es" => "ahora mismo",
        "it" => "adesso",
        "pt" => "agora mesmo",
        "nl" => "zojuist",
        "sv" => "just nu",
        "pl" => "przed chwilą",
        "ru" => "только что",
        "uk" => "щойно",
        "cs" => "právě teď",
        "sk" => "práve teraz",
        "ar" => "الآن",
        "he" | "iw" => "ממש עכשיו",
        "ja" => "たった今",
        "zh" => "刚刚",
        "ko" => "방금",
        "tr" => "az önce",
        "vi" => "vừa xong",
        _ => "just now",
    }
}

/// Formats the canonical natural relative timestamp comparing `target` against `now`:
/// - `< 60s`: localized `"just now"`
/// - `1m..59m`: compact localized minutes (`"4m ago"`, `"in 5m"`, `"vor 4 Min."`)
/// - `1h..` on the **same local calendar day**: compact localized hours (`"2h ago"`, `"vor 3 Std."`)
/// - Previous / next **local calendar day** in `target`'s timezone (DST-safe): localized
///   `"yesterday"` / `"tomorrow"`
/// - Older / further dates: localized calendar date omitting the year when
///   `target.date().year == now.date().year` (`"Mar 15"`) and including it when different
///   (`"Mar 15, 2025"`).
#[cfg(feature = "builtin-fallback")]
pub fn format_natural_relative_timestamp(
    locale: &LocaleId,
    target: &ZonedDateTime,
    now: &ZonedDateTime,
) -> String {
    let diff_s = i128::from(target.epoch_seconds()) - i128::from(now.epoch_seconds());
    let abs_s = diff_s.unsigned_abs();

    if abs_s < 60 {
        return just_now_label(locale).to_owned();
    }
    let future = diff_s > 0;
    if abs_s < 3_600 {
        return format_compact_natural_unit(locale, abs_s / 60, false, future);
    }

    // Evaluate calendar-day difference in `target`'s timezone (handles 23h/25h DST days accurately).
    let now_in_target_tz = now
        .with_time_zone(target.time_zone().clone())
        .unwrap_or_else(|_| now.clone());
    let day_diff = target.date().days_since_unix_epoch() - now_in_target_tz.date().days_since_unix_epoch();

    if day_diff == 0 {
        return format_compact_natural_unit(locale, abs_s / 3_600, true, future);
    }
    if day_diff == -1 {
        return format_relative_time_auto(locale, -1, RelativeUnit::Day);
    }
    if day_diff == 1 {
        return format_relative_time_auto(locale, 1, RelativeUnit::Day);
    }

    let target_date = target.date();
    let same_year = target_date.year == now_in_target_tz.date().year;
    if same_year {
        format_month_day(locale, target_date)
    } else {
        builtin_format_date(locale, target_date, DateStyle::Medium)
    }
}

#[cfg(feature = "builtin-fallback")]
fn format_compact_natural_unit(locale: &LocaleId, count: u128, is_hour: bool, future: bool) -> String {
    match locale.language() {
        "de" => {
            let u = if is_hour { "Std." } else { "Min." };
            format!("{} {count} {u}", if future { "in" } else { "vor" })
        }
        "fr" => {
            let u = if is_hour { "h" } else { "min" };
            format!("{} {count} {u}", if future { "dans" } else { "il y a" })
        }
        "es" => {
            let u = if is_hour { "h" } else { "min" };
            format!("{} {count} {u}", if future { "en" } else { "hace" })
        }
        "ja" => {
            let u = if is_hour { "時間" } else { "分" };
            format!("{count}{u}{}", if future { "後" } else { "前" })
        }
        "zh" => {
            let u = if is_hour { "小时" } else { "分钟" };
            format!("{count}{u}{}", if future { "后" } else { "前" })
        }
        "ko" => {
            let u = if is_hour { "시간" } else { "분" };
            format!("{count}{u} {}", if future { "후" } else { "전" })
        }
        "he" | "iw" => {
            let prefix = if future { "בעוד " } else { "לפני " };
            match (is_hour, count) {
                (false, 1) => format!("{prefix}דקה"),
                (false, _) => format!("{prefix}{count} דק׳"),
                (true, 1) => format!("{prefix}שעה"),
                (true, 2) => format!("{prefix}שעתיים"),
                (true, _) => format!("{prefix}{count} שע׳"),
            }
        }
        "ar" | "pl" | "ru" => {
            let sign: i64 = if future { 1 } else { -1 };
            let unit = if is_hour { RelativeUnit::Hour } else { RelativeUnit::Minute };
            builtin_format_relative_time(locale, sign * (count as i64), unit)
        }
        _ => {
            let u = if is_hour { "h" } else { "m" };
            if future {
                format!("in {count}{u}")
            } else {
                format!("{count}{u} ago")
            }
        }
    }
}

/// Formats an exact hover tooltip showing both the local zoned time and the UTC timestamp
/// (e.g. `"Mar 15, 2026, 3:30:05 PM CET (2026-03-15 14:30:05 UTC)"` or `"Mar 15, 2026, 2:30:05 PM UTC"`).
#[cfg(feature = "builtin-fallback")]
pub fn format_timestamp_tooltip(locale: &LocaleId, target: &ZonedDateTime) -> String {
    let local_date = builtin_format_date(locale, target.date(), DateStyle::Medium);
    let local_time = builtin_format_time(locale, target.time(), TimeStyle::Medium);
    let abbr = target.abbreviation();
    if target.time_zone().is_utc() && target.offset_seconds() == 0 {
        format!("{local_date}, {local_time} UTC")
    } else {
        let utc = target.to_utc();
        let ud = utc.date();
        let ut = utc.time();
        format!(
            "{local_date}, {local_time} {abbr} ({:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC)",
            ud.year, ud.month, ud.day, ut.hour, ut.minute, ut.second
        )
    }
}

#[cfg(feature = "builtin-fallback")]
fn format_month_day(locale: &LocaleId, date: CalendarDate) -> String {
    let lang = locale.language();
    let region = locale.region();
    let abbr = month_name(locale, date.month, NameWidth::Abbreviated);
    let d = date.day;
    let m = date.month;
    match (lang, region) {
        ("en", Some("US") | None) => format!("{abbr} {d}"),
        ("de", _) => format!("{d}. {abbr}"),
        ("ja" | "zh", _) => format!("{m}月{d}日"),
        ("ko", _) => format!("{m}월 {d}일"),
        ("he" | "iw", _) => format!("{d} ב{abbr}"),
        ("es" | "pt", _) => format!("{d} {abbr}"),
        _ => format!("{d} {abbr}"),
    }
}
