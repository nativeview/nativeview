//! Locale-aware calendar date parsing (`ISO-8601`, CJK, `MDY`/`DMY`/`YMD`, and localized month names).

use crate::error::I18nError;
use crate::format::CalendarDate;
use crate::locale::LocaleId;

use super::{normalize_unicode_digit, strip_bidi_and_trim};

/// Parses a locale-formatted calendar date string (`"2026-03-15"`, `"3/15/2026"`, `"15.03.2026"`,
/// `"Mar 15, 2026"`, `"15. März 2026"`, `"15 janvier 2026"`, `"2026年3月15日"`, `"15 مارس 2026"`).
pub fn parse_date(locale: &LocaleId, input: &str) -> Result<CalendarDate, I18nError> {
    let cleaned = strip_bidi_and_trim(input);
    if cleaned.is_empty() {
        return Err(I18nError::InvalidDateInput {
            input: input.to_owned(),
        });
    }

    let norm: String = cleaned
        .chars()
        .map(|ch| normalize_unicode_digit(ch).unwrap_or(ch))
        .collect();

    if let Some(d) = try_parse_iso_ymd(&norm) {
        return d;
    }
    if let Some(d) = try_parse_cjk_date(&norm) {
        return d;
    }
    if let Some(d) = try_parse_numeric_date(locale, &norm) {
        return d;
    }
    if let Some(d) = try_parse_named_month_date(locale, &norm) {
        return d;
    }

    Err(I18nError::InvalidDateInput {
        input: input.to_owned(),
    })
}

fn try_parse_iso_ymd(s: &str) -> Option<Result<CalendarDate, I18nError>> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let mut parts = body.split('-');
    let y_s = parts.next()?;
    let m_s = parts.next()?;
    let d_s = parts.next()?;
    if parts.next().is_some()
        || y_s.len() < 4
        || m_s.is_empty()
        || d_s.is_empty()
        || !y_s.bytes().all(|b| b.is_ascii_digit())
        || !(1..=2).contains(&m_s.len())
        || !(1..=2).contains(&d_s.len())
        || !m_s.bytes().all(|b| b.is_ascii_digit())
        || !d_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let y_abs = y_s.parse::<i32>().ok()?;
    let year = if neg { -y_abs } else { y_abs };
    let month = m_s.parse::<u8>().ok()?;
    let day = d_s.parse::<u8>().ok()?;
    Some(CalendarDate::new(year, month, day))
}

fn try_parse_cjk_date(s: &str) -> Option<Result<CalendarDate, I18nError>> {
    if let Some((y_part, rest)) = s.split_once('年')
        && let Some((m_part, d_rest)) = rest.split_once('月')
    {
        let d_part = d_rest.strip_suffix('日')?.trim();
        let year = y_part.trim().parse::<i32>().ok()?;
        let month = m_part.trim().parse::<u8>().ok()?;
        let day = d_part.parse::<u8>().ok()?;
        return Some(CalendarDate::new(year, month, day));
    }
    if let Some((y_part, rest)) = s.split_once('년')
        && let Some((m_part, d_rest)) = rest.split_once('월')
    {
        let d_part = d_rest.strip_suffix('일')?.trim();
        let year = y_part.trim().parse::<i32>().ok()?;
        let month = m_part.trim().parse::<u8>().ok()?;
        let day = d_part.parse::<u8>().ok()?;
        return Some(CalendarDate::new(year, month, day));
    }
    None
}

fn try_parse_numeric_date(locale: &LocaleId, s: &str) -> Option<Result<CalendarDate, I18nError>> {
    let (sep, candidate) = if s.contains('/') {
        ('/', s)
    } else if s.contains('.') {
        ('.', s.strip_suffix('.').unwrap_or(s))
    } else if s.contains('-') {
        ('-', s)
    } else {
        return None;
    };

    let parts: Vec<&str> = candidate.split(sep).map(str::trim).collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|t| t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }

    let a = parts[0].parse::<i32>().ok()?;
    let b = parts[1].parse::<i32>().ok()?;
    let c = parts[2].parse::<i32>().ok()?;

    if parts[0].len() == 4 {
        let month = u8::try_from(b).ok()?;
        let day = u8::try_from(c).ok()?;
        return Some(CalendarDate::new(a, month, day));
    }
    if parts[2].len() != 4 {
        return None;
    }
    let year = c;

    let is_mdy = matches!(
        (locale.language(), locale.region()),
        ("en", Some("US" | "PH") | None)
    );
    let (month_i, day_i) = if is_mdy { (a, b) } else { (b, a) };
    let month = u8::try_from(month_i).ok()?;
    let day = u8::try_from(day_i).ok()?;
    Some(CalendarDate::new(year, month, day))
}

#[cfg(feature = "builtin-fallback")]
fn try_parse_named_month_date(locale: &LocaleId, s: &str) -> Option<Result<CalendarDate, I18nError>> {
    use crate::format::calendar_data::months_for;

    let raw_tokens: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.trim_matches('.'))
        .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("de") && *t != "г" && *t != "р")
        .collect();

    if raw_tokens.len() != 3 {
        return None;
    }

    let mut found_month: Option<u8> = None;
    let mut nums: Vec<i32> = Vec::with_capacity(2);

    let tables = [months_for(locale.language()), months_for("en")];
    for tok in &raw_tokens {
        if tok.bytes().all(|b| b.is_ascii_digit()) {
            let n = tok.parse::<i32>().ok()?;
            nums.push(n);
            continue;
        }
        if found_month.is_some() {
            return None;
        }
        let tok_lower = tok.to_lowercase();
        'search: for table in tables {
            for idx in 0..12usize {
                let wide = table.wide[idx].trim_end_matches('.').to_lowercase();
                let abbr = table.abbr[idx].trim_end_matches('.').to_lowercase();
                if tok_lower == wide || tok_lower == abbr {
                    found_month = Some((idx + 1) as u8);
                    break 'search;
                }
            }
        }
        found_month?;
    }

    let month = found_month?;
    if nums.len() != 2 {
        return None;
    }
    let (day_i, year) = if nums[0] > 31 && nums[1] <= 31 {
        (nums[1], nums[0])
    } else {
        (nums[0], nums[1])
    };
    let day = u8::try_from(day_i).ok()?;
    Some(CalendarDate::new(year, month, day))
}

#[cfg(not(feature = "builtin-fallback"))]
fn try_parse_named_month_date(
    _locale: &LocaleId,
    _s: &str,
) -> Option<Result<CalendarDate, I18nError>> {
    None
}
