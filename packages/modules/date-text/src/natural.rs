//! Natural relative timestamp formatting and localized exact local + UTC hover tooltips for
//! `nativeview-date-text` (zero heap allocations).
//!
//! Canonical progression:
//! - `< 60s`: localized `"just now"`
//! - `1m..59m`: compact natural minutes (`"4m ago"`, `"in 4m"`, localized per BCP-47 language)
//! - `1h..` on the **same local calendar day**: compact natural hours (`"2h ago"`, `"in 2h"`)
//! - Previous / next **local calendar day** in `time_zone` (handling 23h/25h DST days accurately):
//!   localized `"yesterday"` / `"tomorrow"`
//! - Older / further dates: localized calendar date omitting the current year (`"Mar 3"`) or
//!   including the year when it differs (`"Mar 3, 2025"`).

use crate::tz::{is_utc_time_zone, local_unix_days, zoned_civil_components, zoned_components};
use crate::utc_components;

fn primary_lang(locale: &str) -> &str {
    let trimmed = locale.trim();
    if trimmed.is_empty() {
        return "en";
    }
    let first = trimmed.split(['-', '_']).next().unwrap_or("");
    if first.is_empty() { "en" } else { first }
}

/// Returns the localized `"just now"` string for `locale`.
#[inline]
pub fn just_now_label(locale: &str) -> &'static str {
    let lang = primary_lang(locale);
    if lang.eq_ignore_ascii_case("de") {
        "gerade eben"
    } else if lang.eq_ignore_ascii_case("fr") {
        "à l’instant"
    } else if lang.eq_ignore_ascii_case("es") {
        "ahora mismo"
    } else if lang.eq_ignore_ascii_case("it") {
        "adesso"
    } else if lang.eq_ignore_ascii_case("pt") {
        "agora mesmo"
    } else if lang.eq_ignore_ascii_case("nl") {
        "zojuist"
    } else if lang.eq_ignore_ascii_case("ja") {
        "たった今"
    } else if lang.eq_ignore_ascii_case("zh") {
        "刚刚"
    } else if lang.eq_ignore_ascii_case("ko") {
        "방금"
    } else if lang.eq_ignore_ascii_case("ar") {
        "الآن"
    } else if lang.eq_ignore_ascii_case("he") || lang.eq_ignore_ascii_case("iw") {
        "ממש עכשיו"
    } else {
        "just now"
    }
}

fn yesterday_label(lang: &str) -> &'static str {
    if lang.eq_ignore_ascii_case("de") {
        "gestern"
    } else if lang.eq_ignore_ascii_case("fr") {
        "hier"
    } else if lang.eq_ignore_ascii_case("es") {
        "ayer"
    } else if lang.eq_ignore_ascii_case("it") {
        "ieri"
    } else if lang.eq_ignore_ascii_case("pt") {
        "ontem"
    } else if lang.eq_ignore_ascii_case("nl") {
        "gisteren"
    } else if lang.eq_ignore_ascii_case("ja") {
        "昨日"
    } else if lang.eq_ignore_ascii_case("zh") {
        "昨天"
    } else if lang.eq_ignore_ascii_case("ko") {
        "어제"
    } else if lang.eq_ignore_ascii_case("ar") {
        "أمس"
    } else if lang.eq_ignore_ascii_case("he") || lang.eq_ignore_ascii_case("iw") {
        "אתמול"
    } else {
        "yesterday"
    }
}

fn tomorrow_label(lang: &str) -> &'static str {
    if lang.eq_ignore_ascii_case("de") {
        "morgen"
    } else if lang.eq_ignore_ascii_case("fr") {
        "demain"
    } else if lang.eq_ignore_ascii_case("es") {
        "mañana"
    } else if lang.eq_ignore_ascii_case("it") {
        "domani"
    } else if lang.eq_ignore_ascii_case("pt") {
        "amanhã"
    } else if lang.eq_ignore_ascii_case("nl") {
        "morgen"
    } else if lang.eq_ignore_ascii_case("ja") {
        "明日"
    } else if lang.eq_ignore_ascii_case("zh") {
        "明天"
    } else if lang.eq_ignore_ascii_case("ko") {
        "내일"
    } else if lang.eq_ignore_ascii_case("ar") {
        "غدًا"
    } else if lang.eq_ignore_ascii_case("he") || lang.eq_ignore_ascii_case("iw") {
        "מחר"
    } else {
        "tomorrow"
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Minute,
    Hour,
}

fn write_ar_unit(count: u128, unit: Unit, future: bool, out: &mut impl core::fmt::Write) {
    let prefix = if future { "خلال " } else { "منذ " };
    let n100 = count % 100;
    let _ = out.write_str(prefix);
    match (unit, count) {
        (Unit::Minute, 1) => { let _ = out.write_str("دقيقة"); }
        (Unit::Minute, 2) => { let _ = out.write_str("دقيقتين"); }
        (Unit::Hour, 1) => { let _ = out.write_str("ساعة"); }
        (Unit::Hour, 2) => { let _ = out.write_str("ساعتين"); }
        (Unit::Minute, _) if (3..=10).contains(&n100) => { let _ = write!(out, "{count} دقائق"); }
        (Unit::Minute, _) => { let _ = write!(out, "{count} دقيقة"); }
        (Unit::Hour, _) if (3..=10).contains(&n100) => { let _ = write!(out, "{count} ساعات"); }
        (Unit::Hour, _) => { let _ = write!(out, "{count} ساعة"); }
    }
}

fn write_relative_unit(lang: &str, count: u128, unit: Unit, future: bool, out: &mut impl core::fmt::Write) {
    if lang.eq_ignore_ascii_case("de") {
        let u = match unit { Unit::Minute => "Min.", Unit::Hour => "Std." };
        let _ = write!(out, "{} {count} {u}", if future { "in" } else { "vor" });
    } else if lang.eq_ignore_ascii_case("fr") {
        let u = match unit { Unit::Minute => "min", Unit::Hour => "h" };
        let _ = write!(out, "{} {count} {u}", if future { "dans" } else { "il y a" });
    } else if lang.eq_ignore_ascii_case("es") {
        let u = match unit { Unit::Minute => "min", Unit::Hour => "h" };
        let _ = write!(out, "{} {count} {u}", if future { "en" } else { "hace" });
    } else if lang.eq_ignore_ascii_case("it") {
        let u = match unit { Unit::Minute => "min", Unit::Hour => "h" };
        if future { let _ = write!(out, "tra {count} {u}"); } else { let _ = write!(out, "{count} {u} fa"); }
    } else if lang.eq_ignore_ascii_case("pt") {
        let u = match unit { Unit::Minute => "min", Unit::Hour => "h" };
        let _ = write!(out, "{} {count} {u}", if future { "em" } else { "há" });
    } else if lang.eq_ignore_ascii_case("nl") {
        let u = match unit { Unit::Minute => "min.", Unit::Hour => "uur" };
        if future { let _ = write!(out, "over {count} {u}"); } else { let _ = write!(out, "{count} {u} geleden"); }
    } else if lang.eq_ignore_ascii_case("ja") {
        let u = match unit { Unit::Minute => "分", Unit::Hour => "時間" };
        let _ = write!(out, "{count}{u}{}", if future { "後" } else { "前" });
    } else if lang.eq_ignore_ascii_case("zh") {
        let u = match unit { Unit::Minute => "分钟", Unit::Hour => "小时" };
        let _ = write!(out, "{count}{u}{}", if future { "后" } else { "前" });
    } else if lang.eq_ignore_ascii_case("ko") {
        let u = match unit { Unit::Minute => "분", Unit::Hour => "시간" };
        let _ = write!(out, "{count}{u} {}", if future { "후" } else { "전" });
    } else if lang.eq_ignore_ascii_case("ar") {
        write_ar_unit(count, unit, future, out);
    } else if lang.eq_ignore_ascii_case("he") || lang.eq_ignore_ascii_case("iw") {
        let prefix = if future { "בעוד " } else { "לפני " };
        let _ = out.write_str(prefix);
        match (unit, count) {
            (Unit::Minute, 1) => { let _ = out.write_str("דקה"); }
            (Unit::Minute, _) => { let _ = write!(out, "{count} דק׳"); }
            (Unit::Hour, 1) => { let _ = out.write_str("שעה"); }
            (Unit::Hour, 2) => { let _ = out.write_str("שעתיים"); }
            (Unit::Hour, _) => { let _ = write!(out, "{count} שע׳"); }
        }
    } else {
        let u = match unit { Unit::Minute => "m", Unit::Hour => "h" };
        if future {
            let _ = write!(out, "in {count}{u}");
        } else {
            let _ = write!(out, "{count}{u} ago");
        }
    }
}

const EN_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DE_MONTHS: [&str; 12] = [
    "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez.",
];
const FR_MONTHS: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc.",
];
const ES_MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
];
const IT_MONTHS: [&str; 12] = [
    "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
];
const PT_MONTHS: [&str; 12] = [
    "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez.",
];
const NL_MONTHS: [&str; 12] = [
    "jan.", "feb.", "mrt.", "apr.", "mei", "jun.", "jul.", "aug.", "sep.", "okt.", "nov.", "dec.",
];
const AR_MONTHS: [&str; 12] = [
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر", "أكتوبر",
    "نوفمبر", "ديسمبر",
];
const HE_MONTHS: [&str; 12] = [
    "ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני", "יולי", "אוג׳", "ספט׳", "אוק׳", "נוב׳", "דצמ׳",
];

fn write_calendar_date(lang: &str, year: i64, month: u32, day: u32, include_year: bool, out: &mut impl core::fmt::Write) {
    let idx = month.saturating_sub(1).min(11) as usize;
    if lang.eq_ignore_ascii_case("ja") || lang.eq_ignore_ascii_case("zh") {
        if include_year { let _ = write!(out, "{year}年{month}月{day}日"); }
        else { let _ = write!(out, "{month}月{day}日"); }
    } else if lang.eq_ignore_ascii_case("ko") {
        if include_year { let _ = write!(out, "{year}년 {month}월 {day}일"); }
        else { let _ = write!(out, "{month}월 {day}일"); }
    } else if lang.eq_ignore_ascii_case("de") {
        let m = DE_MONTHS[idx];
        if include_year { let _ = write!(out, "{day}. {m} {year}"); }
        else { let _ = write!(out, "{day}. {m}"); }
    } else if lang.eq_ignore_ascii_case("fr") {
        let m = FR_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} {m} {year}"); }
        else { let _ = write!(out, "{day} {m}"); }
    } else if lang.eq_ignore_ascii_case("es") {
        let m = ES_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} {m} {year}"); }
        else { let _ = write!(out, "{day} {m}"); }
    } else if lang.eq_ignore_ascii_case("it") {
        let m = IT_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} {m} {year}"); }
        else { let _ = write!(out, "{day} {m}"); }
    } else if lang.eq_ignore_ascii_case("pt") {
        let m = PT_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} de {m} de {year}"); }
        else { let _ = write!(out, "{day} de {m}"); }
    } else if lang.eq_ignore_ascii_case("nl") {
        let m = NL_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} {m} {year}"); }
        else { let _ = write!(out, "{day} {m}"); }
    } else if lang.eq_ignore_ascii_case("ar") {
        let m = AR_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} {m} {year}"); }
        else { let _ = write!(out, "{day} {m}"); }
    } else if lang.eq_ignore_ascii_case("he") || lang.eq_ignore_ascii_case("iw") {
        let m = HE_MONTHS[idx];
        if include_year { let _ = write!(out, "{day} ב{m} {year}"); }
        else { let _ = write!(out, "{day} ב{m}"); }
    } else {
        let m = EN_MONTHS[idx];
        if include_year { let _ = write!(out, "{m} {day}, {year}"); }
        else { let _ = write!(out, "{m} {day}"); }
    }
}

/// Formats a natural relative timestamp:
/// `< 60s` `"just now"`, `1..59m` `"4m ago"`, same-day hours `"2h ago"`, adjacent local calendar
/// day `"yesterday"` / `"tomorrow"` (DST-safe), then `"Mar 3"` (same year) or `"Mar 3, 2025"`.
pub fn format_natural_relative_into(
    target_epoch_s: i64,
    now_epoch_s: i64,
    time_zone: &str,
    locale: &str,
    out: &mut impl core::fmt::Write,
) {
    let diff = i128::from(target_epoch_s) - i128::from(now_epoch_s);
    let abs = diff.unsigned_abs();
    if abs < 60 {
        let _ = out.write_str(just_now_label(locale));
        return;
    }
    let lang = primary_lang(locale);
    let future = diff > 0;
    if abs < 3_600 {
        write_relative_unit(lang, abs / 60, Unit::Minute, future, out);
        return;
    }

    let target_day = local_unix_days(target_epoch_s, time_zone);
    let now_day = local_unix_days(now_epoch_s, time_zone);
    let day_diff = target_day - now_day;

    if day_diff == 0 {
        write_relative_unit(lang, abs / 3_600, Unit::Hour, future, out);
    } else if day_diff == -1 {
        let _ = out.write_str(yesterday_label(lang));
    } else if day_diff == 1 {
        let _ = out.write_str(tomorrow_label(lang));
    } else {
        let (ty, tm, td, _, _, _) = zoned_civil_components(target_epoch_s, time_zone);
        let (ny, _, _, _, _, _) = zoned_civil_components(now_epoch_s, time_zone);
        write_calendar_date(lang, ty, tm, td, ty != ny, out);
    }
}

fn write_year4(year: i64, out: &mut impl core::fmt::Write) {
    if year < 0 {
        let _ = write!(out, "-{:04}", year.unsigned_abs());
    } else {
        let _ = write!(out, "{year:04}");
    }
}

/// Formats a localized exact local + UTC hover tooltip (zero heap allocations):
/// e.g. `"Jun 15, 2026, 14:30:00 CEST (2026-06-15 12:30:00 UTC)"` in `en-US` or
/// `"15. Juni 2026, 14:30:00 CEST (2026-06-15 12:30:00 UTC)"` in `de-DE`.
pub fn format_tooltip_into(
    epoch_s: i64,
    time_zone: &str,
    locale: &str,
    out: &mut impl core::fmt::Write,
) {
    let lang = primary_lang(locale);
    let (uy, um, ud, uh, umin, us) = utc_components(epoch_s);
    if is_utc_time_zone(time_zone) {
        write_calendar_date(lang, uy, um, ud, true, out);
        let _ = write!(out, ", {uh:02}:{umin:02}:{us:02} UTC");
        return;
    }
    let (ly, lm, ld, lh, lmin, ls, off) = zoned_components(epoch_s, time_zone);
    write_calendar_date(lang, ly, lm, ld, true, out);
    let _ = write!(out, ", {lh:02}:{lmin:02}:{ls:02} ");
    let abbr = off.abbr_str();
    if !abbr.is_empty() {
        let _ = out.write_str(abbr);
    } else {
        off.write_iso_offset(out);
    }
    let _ = out.write_str(" (");
    write_year4(uy, out);
    let _ = write!(out, "-{um:02}-{ud:02} {uh:02}:{umin:02}:{us:02} UTC)");
}
