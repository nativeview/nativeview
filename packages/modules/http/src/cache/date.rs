//! Zero-dependency, zero-allocation RFC 9110 §5.6.7 HTTP-date and RFC 6265 cookie date parser.

/// Parses an HTTP-date (`IMF-fixdate`, RFC 850, or `asctime`) or RFC 6265 cookie `Expires`
/// timestamp into Unix epoch milliseconds without heap allocations.
#[must_use]
pub fn parse_http_date_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(secs) = parse_imf_or_rfc850(s) {
        return secs.checked_mul(1000);
    }
    if let Some(secs) = parse_asctime(s) {
        return secs.checked_mul(1000);
    }
    None
}

fn parse_imf_or_rfc850(s: &str) -> Option<i64> {
    let rest = match s.split_once(',') {
        Some((_, after)) => after.trim(),
        None => s,
    };
    let mut toks = rest.split_whitespace();
    let t0 = toks.next()?;
    let t1 = toks.next()?;
    let t2 = toks.next()?;
    let (day, month, year, time_str) = if t0.contains('-') {
        let mut parts = t0.split('-');
        let d = parts.next()?.parse::<u32>().ok()?;
        let m = parse_month(parts.next()?)?;
        let y = normalize_year(parts.next()?.parse::<i32>().ok()?)?;
        if parts.next().is_some() {
            return None;
        }
        (d, m, y, t1)
    } else {
        let t3 = toks.next()?;
        let d = t0.parse::<u32>().ok()?;
        let m = parse_month(t1)?;
        let y = normalize_year(t2.parse::<i32>().ok()?)?;
        (d, m, y, t3)
    };
    let (hour, min, sec) = parse_hms(time_str)?;
    civil_to_unix_secs(year, month, day, hour, min, sec)
}

fn parse_asctime(s: &str) -> Option<i64> {
    let mut toks = s.split_whitespace();
    let _wk = toks.next()?;
    let month = parse_month(toks.next()?)?;
    let day = toks.next()?.parse::<u32>().ok()?;
    let (hour, min, sec) = parse_hms(toks.next()?)?;
    let year = normalize_year(toks.next()?.parse::<i32>().ok()?)?;
    if toks.next().is_some() {
        return None;
    }
    civil_to_unix_secs(year, month, day, hour, min, sec)
}

fn parse_month(tok: &str) -> Option<u32> {
    let prefix = tok.as_bytes().get(..3)?;
    if prefix.eq_ignore_ascii_case(b"jan") {
        Some(1)
    } else if prefix.eq_ignore_ascii_case(b"feb") {
        Some(2)
    } else if prefix.eq_ignore_ascii_case(b"mar") {
        Some(3)
    } else if prefix.eq_ignore_ascii_case(b"apr") {
        Some(4)
    } else if prefix.eq_ignore_ascii_case(b"may") {
        Some(5)
    } else if prefix.eq_ignore_ascii_case(b"jun") {
        Some(6)
    } else if prefix.eq_ignore_ascii_case(b"jul") {
        Some(7)
    } else if prefix.eq_ignore_ascii_case(b"aug") {
        Some(8)
    } else if prefix.eq_ignore_ascii_case(b"sep") {
        Some(9)
    } else if prefix.eq_ignore_ascii_case(b"oct") {
        Some(10)
    } else if prefix.eq_ignore_ascii_case(b"nov") {
        Some(11)
    } else if prefix.eq_ignore_ascii_case(b"dec") {
        Some(12)
    } else {
        None
    }
}

fn normalize_year(y: i32) -> Option<i32> {
    if (0..=69).contains(&y) {
        Some(2000 + y)
    } else if (70..=99).contains(&y) {
        Some(1900 + y)
    } else if (1601..=9999).contains(&y) {
        Some(y)
    } else {
        None
    }
}

fn parse_hms(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split(':');
    let h = parts.next()?.parse::<u32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let sec = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || h > 23 || m > 59 || sec > 60 {
        return None;
    }
    Some((h, m, sec.min(59)))
}

fn civil_to_unix_secs(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let max_day = match month {
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 31,
    };
    if day > max_day {
        return None;
    }
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_imf_rfc850_and_asctime_dates() {
        let expected = 784_111_777_000i64;
        assert_eq!(
            parse_http_date_ms("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(expected)
        );
        assert_eq!(
            parse_http_date_ms("Sunday, 06-Nov-94 08:49:37 GMT"),
            Some(expected)
        );
        assert_eq!(
            parse_http_date_ms("Sun Nov  6 08:49:37 1994"),
            Some(expected)
        );
        assert_eq!(parse_http_date_ms("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(parse_http_date_ms("not a date"), None);
    }
}
