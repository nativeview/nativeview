//! Custom UTS #35 / ICU date-time skeleton formatting (`"yMMMd"`, `"MMMd"`,
//! `"yMMMM"`, `"EEEE"`, `"EEE, MMM d"`, `"Hm"`, `"jms"`, `"yMdHm"`, `"yMMMdjmz"`).

#[cfg(feature = "builtin-fallback")]
use crate::format::calendar::{
    NameWidth, effective_hour_cycle, month_name, weekday_name,
};
#[cfg(feature = "builtin-fallback")]
use crate::locale::{LocaleId, UnicodeHourCycle};
#[cfg(feature = "builtin-fallback")]
use crate::tz::ZonedDateTime;

/// Parsed UTS #35 skeleton field requirements.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SkeletonFields {
    pub year: Option<u8>,       // count of 'y'
    pub month: Option<u8>,      // count of 'M'/'L' (1..=5)
    pub day: Option<u8>,        // count of 'd'
    pub weekday: Option<u8>,    // count of 'E'/'c' (1..=5)
    pub hour: Option<char>,     // 'H', 'h', 'K', 'k', 'j'
    pub hour_pad: bool,
    pub minute: bool,
    pub second: bool,
    pub tz: Option<u8>,         // count of 'z'/'Z'/'v'
}

impl SkeletonFields {
    /// Parses a UTS #35 skeleton string into requested component widths.
    pub(crate) fn parse(skeleton: &str) -> Self {
        let mut out = Self::default();
        let bytes = skeleton.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            let start = i;
            while i < bytes.len() && bytes[i] == b {
                i += 1;
            }
            let count = (i - start).min(5) as u8;
            match b {
                b'y' | b'Y' => out.year = Some(count),
                b'M' | b'L' => out.month = Some(count),
                b'd' => out.day = Some(count),
                b'E' | b'c' => out.weekday = Some(count),
                b'H' | b'h' | b'K' | b'k' | b'j' | b'J' => {
                    out.hour = Some(b as char);
                    out.hour_pad = count >= 2;
                }
                b'm' => out.minute = true,
                b's' => out.second = true,
                b'z' | b'Z' | b'v' | b'V' | b'O' => out.tz = Some(count),
                _ => {}
            }
        }
        out
    }
}

/// Formats `zdt` according to a UTS #35 date-time `skeleton` in `locale`.
#[cfg(feature = "builtin-fallback")]
pub(crate) fn builtin_format_date_time_skeleton(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
) -> String {
    let f = SkeletonFields::parse(skeleton);
    let lang = locale.language();
    let region = locale.region();
    let d = zdt.date();
    let t = zdt.time();

    let mut date_part = String::new();

    if let Some(wd_count) = f.weekday {
        let wd_width = match wd_count {
            4 => NameWidth::Wide,
            5 => NameWidth::Narrow,
            _ => NameWidth::Abbreviated,
        };
        date_part.push_str(weekday_name(locale, d.weekday(), wd_width));
        if f.year.is_some() || f.month.is_some() || f.day.is_some() {
            if matches!(lang, "ja" | "zh" | "ko") {
                date_part.push(' ');
            } else {
                date_part.push_str(", ");
            }
        }
    }

    let has_y = f.year.is_some();
    let has_m = f.month.is_some();
    let has_d = f.day.is_some();

    if has_y || has_m || has_d {
        let month_count = f.month.unwrap_or(0);
        let numeric_month = month_count <= 2;
        let month_str = match month_count {
            0 => String::new(),
            1 => format!("{}", d.month),
            2 => format!("{:02}", d.month),
            3 => month_name(locale, d.month, NameWidth::Abbreviated).to_owned(),
            4 => month_name(locale, d.month, NameWidth::Wide).to_owned(),
            _ => month_name(locale, d.month, NameWidth::Narrow).to_owned(),
        };
        let year_str = match f.year {
            Some(2) => format!("{:02}", d.year.rem_euclid(100)),
            Some(_) => format!("{}", d.year),
            None => String::new(),
        };
        let day_str = match f.day {
            Some(2) => format!("{:02}", d.day),
            Some(_) => format!("{}", d.day),
            None => String::new(),
        };

        if matches!(lang, "ja" | "zh") {
            if has_y {
                date_part.push_str(&year_str);
                date_part.push('年');
            }
            if has_m {
                date_part.push_str(&format!("{}月", d.month));
            }
            if has_d {
                date_part.push_str(&format!("{}日", d.day));
            }
        } else if lang == "ko" {
            if has_y {
                date_part.push_str(&year_str);
                date_part.push('년');
                if has_m || has_d {
                    date_part.push(' ');
                }
            }
            if has_m {
                date_part.push_str(&format!("{}월", d.month));
                if has_d {
                    date_part.push(' ');
                }
            }
            if has_d {
                date_part.push_str(&format!("{}일", d.day));
            }
        } else if numeric_month && has_m && has_d {
            match (lang, region) {
                ("en", Some("US") | None) => {
                    date_part.push_str(&month_str);
                    date_part.push('/');
                    date_part.push_str(&day_str);
                    if has_y {
                        date_part.push('/');
                        date_part.push_str(&year_str);
                    }
                }
                ("de" | "pl" | "ru" | "uk" | "cs" | "sk", _) => {
                    date_part.push_str(&day_str);
                    date_part.push('.');
                    date_part.push_str(&month_str);
                    if has_y {
                        date_part.push('.');
                        date_part.push_str(&year_str);
                    }
                }
                ("sv", _) => {
                    if has_y {
                        date_part.push_str(&year_str);
                        date_part.push('-');
                    }
                    date_part.push_str(&month_str);
                    date_part.push('-');
                    date_part.push_str(&day_str);
                }
                _ => {
                    date_part.push_str(&day_str);
                    date_part.push('/');
                    date_part.push_str(&month_str);
                    if has_y {
                        date_part.push('/');
                        date_part.push_str(&year_str);
                    }
                }
            }
        } else if matches!((lang, region), ("en", Some("US") | None)) {
            if has_m {
                date_part.push_str(&month_str);
            }
            if has_d {
                if has_m {
                    date_part.push(' ');
                }
                date_part.push_str(&day_str);
            }
            if has_y {
                if has_d {
                    date_part.push_str(", ");
                } else if has_m {
                    date_part.push(' ');
                }
                date_part.push_str(&year_str);
            }
        } else {
            if has_d {
                date_part.push_str(&day_str);
                if lang == "de" {
                    date_part.push('.');
                }
            }
            if has_m {
                if has_d {
                    date_part.push(' ');
                }
                date_part.push_str(&month_str);
            }
            if has_y {
                if has_d || has_m {
                    date_part.push(' ');
                }
                date_part.push_str(&year_str);
            }
        }
    }

    let mut time_part = String::new();
    if let Some(h_char) = f.hour {
        let hc = match h_char {
            'H' => UnicodeHourCycle::H23,
            'k' => UnicodeHourCycle::H24,
            'h' => UnicodeHourCycle::H12,
            'K' => UnicodeHourCycle::H11,
            _ => effective_hour_cycle(locale),
        };
        let (h_num, meridiem) = match hc {
            UnicodeHourCycle::H23 => (t.hour, None),
            UnicodeHourCycle::H24 => (if t.hour == 0 { 24 } else { t.hour }, None),
            UnicodeHourCycle::H11 => (t.hour % 12, Some(if t.hour >= 12 { "PM" } else { "AM" })),
            UnicodeHourCycle::H12 => (
                match t.hour % 12 {
                    0 => 12,
                    n => n,
                },
                Some(if t.hour >= 12 { "PM" } else { "AM" }),
            ),
        };
        if f.hour_pad || matches!(hc, UnicodeHourCycle::H23 | UnicodeHourCycle::H24) {
            time_part.push_str(&format!("{h_num:02}"));
        } else {
            time_part.push_str(&format!("{h_num}"));
        }
        if f.minute {
            time_part.push_str(&format!(":{:02}", t.minute));
        }
        if f.second {
            time_part.push_str(&format!(":{:02}", t.second));
        }
        if let Some(m) = meridiem {
            time_part.push(' ');
            time_part.push_str(m);
        }
    } else if f.minute || f.second {
        if f.minute {
            time_part.push_str(&format!("{:02}", t.minute));
        }
        if f.second {
            if f.minute {
                time_part.push(':');
            }
            time_part.push_str(&format!("{:02}", t.second));
        }
    }

    let mut out = date_part;
    if !time_part.is_empty() {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&time_part);
    }
    if let Some(tz_count) = f.tz {
        if !out.is_empty() {
            out.push(' ');
        }
        if tz_count >= 4 {
            out.push_str(zdt.time_zone().as_str());
        } else {
            out.push_str(zdt.abbreviation());
        }
    }
    out
}
