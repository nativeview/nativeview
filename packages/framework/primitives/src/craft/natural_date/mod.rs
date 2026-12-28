//! Zero-allocation, locale-aware natural-language date parser (`en`, `de`, `fr`, `es`) and
//! canonical overflow-safe proleptic Gregorian civil calendar arithmetic shared across
//! `nativeview-primitives` and `nativeview-ui` (`date::input`).

mod civil;

pub use civil::{
    CivilDate, CivilWeekday, MAX_CIVIL_YEAR, MIN_CIVIL_YEAR, civil_from_days, days_from_civil,
    days_in_month, is_leap_year,
};
use civil::sanitize_civil;

/// Supported natural-language date locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateLocale {
    /// English (`en`, `en-US`, `en-GB`).
    #[default]
    En,
    /// German (`de`, `de-DE`, `de-AT`, `de-CH`).
    De,
    /// French (`fr`, `fr-FR`, `fr-CA`).
    Fr,
    /// Spanish (`es`, `es-ES`, `es-MX`).
    Es,
}

impl DateLocale {
    /// Resolves a BCP-47 locale tag (`"de-DE"`, `"en_US"`, `"fr"`, `"es-MX"`) with zero
    /// allocations, falling back to [`Self::En`].
    pub fn from_bcp47(tag: &str) -> Self {
        let primary = tag.split(['-', '_']).next().unwrap_or(tag).trim();
        if primary.eq_ignore_ascii_case("de") {
            Self::De
        } else if primary.eq_ignore_ascii_case("fr") {
            Self::Fr
        } else if primary.eq_ignore_ascii_case("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    /// Default first day of week for this language when no explicit region/CLDR `first_day_of_week`
    /// is supplied (`Sunday` for `En`, `Monday` for `De` / `Fr` / `Es`).
    #[inline]
    pub const fn default_first_day_of_week(self) -> CivilWeekday {
        match self {
            Self::En => CivilWeekday::Sun,
            Self::De | Self::Fr | Self::Es => CivilWeekday::Mon,
        }
    }
}

/// Semantic category of a resolved natural-language date phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaturalDateKind {
    /// Anchor day (`"today"`, `"heute"`).
    Today,
    /// Anchor + 1 day (`"tomorrow"`, `"morgen"`).
    Tomorrow,
    /// Anchor - 1 day (`"yesterday"`, `"gestern"`).
    Yesterday,
    /// Relative day offset (`"in 3 days"`, `"übermorgen"`, `"2 days ago"`).
    RelativeDays(i32),
    /// Relative week offset (`"next week"`, `"in 2 weeks"`).
    RelativeWeeks(i32),
    /// Relative month offset (`"next month"`, `"in 3 months"`).
    RelativeMonths(i32),
    /// Next occurrence of a weekday (`"next Friday"`, `"nächsten Freitag"`).
    NextWeekday(CivilWeekday),
    /// Current-week or upcoming weekday (`"this Monday"`, `"Friday"`).
    ThisWeekday(CivilWeekday),
    /// Previous occurrence of a weekday (`"last Tuesday"`, `"letzten Dienstag"`).
    LastWeekday(CivilWeekday),
    /// Last day of the anchor month (`"end of month"`, `"Monatsende"`).
    EndOfMonth,
    /// First day of the anchor month (`"start of month"`, `"Monatsanfang"`).
    StartOfMonth,
    /// Last day of the anchor week according to `first_day_of_week`.
    EndOfWeek,
    /// First day of the anchor week according to `first_day_of_week`.
    StartOfWeek,
    /// Explicit ISO `YYYY-MM-DD` or German `DD.MM.YYYY` date literal.
    ExplicitDate,
}

/// Parsed result returned by [`parse_natural_date`] and [`parse_natural_date_with_week_start`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NaturalDateMatch {
    /// Resolved civil calendar date.
    pub date: CivilDate,
    /// Semantic phrase classification.
    pub kind: NaturalDateKind,
}

struct TokenBuf {
    buf: [u8; 64],
    spans: [(u8, u8); 6],
    count: usize,
}

impl TokenBuf {
    fn from_input(input: &str) -> Option<Self> {
        let mut out = Self {
            buf: [0u8; 64],
            spans: [(0, 0); 6],
            count: 0,
        };
        let (mut write, mut in_token, mut tok_start) = (0usize, false, 0usize);

        for ch in input.chars() {
            if ch.is_whitespace() || ch == ',' {
                if in_token {
                    out.spans[out.count] = (tok_start as u8, write as u8);
                    out.count += 1;
                    in_token = false;
                }
                continue;
            }
            if !in_token {
                if out.count >= 6 {
                    return None;
                }
                tok_start = write;
                in_token = true;
            }
            let folded: &[u8] = match ch {
                'A'..='Z' => {
                    if write >= 64 {
                        return None;
                    }
                    out.buf[write] = (ch as u8) + 32;
                    write += 1;
                    continue;
                }
                'a'..='z' | '0'..='9' | '-' | '.' | '\'' | '/' => {
                    if write >= 64 {
                        return None;
                    }
                    out.buf[write] = ch as u8;
                    write += 1;
                    continue;
                }
                'ä' | 'Ä' => b"ae",
                'ö' | 'Ö' => b"oe",
                'ü' | 'Ü' => b"ue",
                'ß' => b"ss",
                'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' => b"e",
                'á' | 'à' | 'â' | 'Á' | 'À' => b"a",
                'í' | 'ì' | 'î' | 'Í' => b"i",
                'ó' | 'ò' | 'ô' | 'Ó' => b"o",
                'ú' | 'ù' | 'û' | 'Ú' => b"u",
                'ñ' | 'Ñ' => b"n",
                'ç' | 'Ç' => b"c",
                _ => return None,
            };
            if write + folded.len() > 64 {
                return None;
            }
            out.buf[write..write + folded.len()].copy_from_slice(folded);
            write += folded.len();
        }
        if in_token {
            out.spans[out.count] = (tok_start as u8, write as u8);
            out.count += 1;
        }
        (out.count > 0).then_some(out)
    }

    #[inline]
    fn get(&self, idx: usize) -> &str {
        if idx >= self.count {
            return "";
        }
        let (s, e) = self.spans[idx];
        core::str::from_utf8(&self.buf[s as usize..e as usize]).unwrap_or("")
    }
}

fn parse_bounded_i32(s: &str, max: i32) -> Option<i32> {
    let v: i32 = s.parse().ok()?;
    (0..=max).contains(&v).then_some(v)
}

fn parse_explicit_date(token: &str) -> Option<CivilDate> {
    if let Some((y, rest)) = token.split_once('-')
        && let Some((m, d)) = rest.split_once('-')
        && y.len() == 4
    {
        return CivilDate::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    }
    if let Some((d, rest)) = token.split_once('.')
        && let Some((m, y)) = rest.split_once('.')
        && y.len() == 4
    {
        return CivilDate::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    }
    None
}

fn parse_weekday(tok: &str, locale: DateLocale) -> Option<CivilWeekday> {
    let en = match tok {
        "mon" | "monday" => Some(CivilWeekday::Mon),
        "tue" | "tues" | "tuesday" => Some(CivilWeekday::Tue),
        "wed" | "weds" | "wednesday" => Some(CivilWeekday::Wed),
        "thu" | "thur" | "thurs" | "thursday" => Some(CivilWeekday::Thu),
        "fri" | "friday" => Some(CivilWeekday::Fri),
        "sat" | "saturday" => Some(CivilWeekday::Sat),
        "sun" | "sunday" => Some(CivilWeekday::Sun),
        _ => None,
    };
    let loc = match locale {
        DateLocale::En => None,
        DateLocale::De => match tok {
            "mo" | "montag" => Some(CivilWeekday::Mon),
            "di" | "dienstag" => Some(CivilWeekday::Tue),
            "mi" | "mittwoch" => Some(CivilWeekday::Wed),
            "do" | "donnerstag" => Some(CivilWeekday::Thu),
            "fr" | "freitag" => Some(CivilWeekday::Fri),
            "sa" | "samstag" | "sonnabend" => Some(CivilWeekday::Sat),
            "so" | "sonntag" => Some(CivilWeekday::Sun),
            _ => None,
        },
        DateLocale::Fr => match tok {
            "lun" | "lundi" => Some(CivilWeekday::Mon),
            "mar" | "mardi" => Some(CivilWeekday::Tue),
            "mer" | "mercredi" => Some(CivilWeekday::Wed),
            "jeu" | "jeudi" => Some(CivilWeekday::Thu),
            "ven" | "vendredi" => Some(CivilWeekday::Fri),
            "sam" | "samedi" => Some(CivilWeekday::Sat),
            "dim" | "dimanche" => Some(CivilWeekday::Sun),
            _ => None,
        },
        DateLocale::Es => match tok {
            "lun" | "lunes" => Some(CivilWeekday::Mon),
            "mar" | "martes" => Some(CivilWeekday::Tue),
            "mie" | "miercoles" => Some(CivilWeekday::Wed),
            "jue" | "jueves" => Some(CivilWeekday::Thu),
            "vie" | "viernes" => Some(CivilWeekday::Fri),
            "sab" | "sabado" => Some(CivilWeekday::Sat),
            "dom" | "domingo" => Some(CivilWeekday::Sun),
            _ => None,
        },
    };
    loc.or(en)
}

#[inline]
fn next_weekday(anchor: CivilDate, target: CivilWeekday) -> CivilDate {
    let delta = (target.index_from_monday() - anchor.weekday().index_from_monday()).rem_euclid(7);
    anchor.add_days(if delta == 0 { 7 } else { delta })
}

#[inline]
fn this_weekday(anchor: CivilDate, target: CivilWeekday) -> CivilDate {
    anchor
        .add_days((target.index_from_monday() - anchor.weekday().index_from_monday()).rem_euclid(7))
}

#[inline]
fn last_weekday(anchor: CivilDate, target: CivilWeekday) -> CivilDate {
    let delta = (anchor.weekday().index_from_monday() - target.index_from_monday()).rem_euclid(7);
    anchor.add_days(-if delta == 0 { 7 } else { delta })
}

#[inline]
fn end_of_month(a: CivilDate) -> CivilDate {
    let a = sanitize_civil(a);
    CivilDate {
        year: a.year,
        month: a.month,
        day: days_in_month(a.year, a.month),
    }
}

#[inline]
fn start_of_month(a: CivilDate) -> CivilDate {
    let a = sanitize_civil(a);
    CivilDate {
        year: a.year,
        month: a.month,
        day: 1,
    }
}

/// Computes the first day of `a`'s week respecting `week_start`.
#[inline]
pub const fn start_of_week_for(a: CivilDate, week_start: CivilWeekday) -> CivilDate {
    let a = sanitize_civil(a);
    let offset = (a.weekday().index_from_monday() - week_start.index_from_monday()).rem_euclid(7);
    a.add_days(-offset)
}

/// Computes the last day of `a`'s week respecting `week_start`.
#[inline]
pub const fn end_of_week_for(a: CivilDate, week_start: CivilWeekday) -> CivilDate {
    start_of_week_for(a, week_start).add_days(6)
}

#[derive(Clone, Copy)]
enum RelUnit {
    Day,
    Week,
    Month,
}

fn parse_unit(tok: &str, locale: DateLocale) -> Option<RelUnit> {
    match tok {
        "d" | "day" | "days" => Some(RelUnit::Day),
        "w" | "wk" | "wks" | "week" | "weeks" => Some(RelUnit::Week),
        "m" | "mo" | "mos" | "month" | "months" => Some(RelUnit::Month),
        _ => match locale {
            DateLocale::De => match tok {
                "tag" | "tage" | "tagen" => Some(RelUnit::Day),
                "woche" | "wochen" => Some(RelUnit::Week),
                "monat" | "monate" | "monaten" => Some(RelUnit::Month),
                _ => None,
            },
            DateLocale::Fr => match tok {
                "jour" | "jours" => Some(RelUnit::Day),
                "semaine" | "semaines" => Some(RelUnit::Week),
                "mois" => Some(RelUnit::Month),
                _ => None,
            },
            DateLocale::Es => match tok {
                "dia" | "dias" => Some(RelUnit::Day),
                "semana" | "semanas" => Some(RelUnit::Week),
                "mes" | "meses" => Some(RelUnit::Month),
                _ => None,
            },
            DateLocale::En => None,
        },
    }
}

fn apply_relative(anchor: CivilDate, signed_n: i32, unit: RelUnit) -> NaturalDateMatch {
    match unit {
        RelUnit::Day => NaturalDateMatch {
            date: anchor.add_days(signed_n as i64),
            kind: NaturalDateKind::RelativeDays(signed_n),
        },
        RelUnit::Week => NaturalDateMatch {
            date: anchor.add_days((signed_n as i64) * 7),
            kind: NaturalDateKind::RelativeWeeks(signed_n),
        },
        RelUnit::Month => NaturalDateMatch {
            date: anchor.add_months_clamped(signed_n),
            kind: NaturalDateKind::RelativeMonths(signed_n),
        },
    }
}

/// Parses a natural-language date phrase relative to `anchor` in `locale` using `locale`'s default
/// first day of week (`Sun` for `En`, `Mon` for `De`/`Fr`/`Es`). Strictly zero-allocation.
#[inline]
pub fn parse_natural_date(
    input: &str,
    anchor: CivilDate,
    locale: DateLocale,
) -> Option<NaturalDateMatch> {
    parse_natural_date_with_week_start(input, anchor, locale, locale.default_first_day_of_week())
}

/// Parses a natural-language date phrase relative to `anchor` in `locale` with an explicit
/// `week_start`. Strictly zero-allocation.
pub fn parse_natural_date_with_week_start(
    input: &str,
    anchor: CivilDate,
    locale: DateLocale,
    week_start: CivilWeekday,
) -> Option<NaturalDateMatch> {
    let anchor = sanitize_civil(anchor);
    let tokens = TokenBuf::from_input(input)?;
    let (t0, t1, t2) = (tokens.get(0), tokens.get(1), tokens.get(2));
    let m = |date, kind| Some(NaturalDateMatch { date, kind });

    match tokens.count {
        1 => {
            if let Some(d) = parse_explicit_date(t0) {
                return m(d, NaturalDateKind::ExplicitDate);
            }
            match t0 {
                "today" | "heute" | "aujourd'hui" | "hoy" => m(anchor, NaturalDateKind::Today),
                "tomorrow" | "tmrw" | "morgen" | "demain" | "manana" => {
                    m(anchor.add_days(1), NaturalDateKind::Tomorrow)
                }
                "yesterday" | "gestern" | "hier" | "ayer" => {
                    m(anchor.add_days(-1), NaturalDateKind::Yesterday)
                }
                "uebermorgen" => m(anchor.add_days(2), NaturalDateKind::RelativeDays(2)),
                "vorgestern" => m(anchor.add_days(-2), NaturalDateKind::RelativeDays(-2)),
                "eom" | "monatsende" => m(end_of_month(anchor), NaturalDateKind::EndOfMonth),
                "monatsanfang" => m(start_of_month(anchor), NaturalDateKind::StartOfMonth),
                "eow" | "wochenende" => m(
                    end_of_week_for(anchor, week_start),
                    NaturalDateKind::EndOfWeek,
                ),
                _ => parse_weekday(t0, locale).map(|wd| NaturalDateMatch {
                    date: next_weekday(anchor, wd),
                    kind: NaturalDateKind::NextWeekday(wd),
                }),
            }
        }
        2 => {
            let is_next = matches!(
                t0,
                "next"
                    | "naechste"
                    | "naechsten"
                    | "naechster"
                    | "naechstes"
                    | "prochaine"
                    | "prochain"
                    | "proxima"
                    | "proximo"
            );
            let is_last = matches!(
                t0,
                "last"
                    | "letzte"
                    | "letzten"
                    | "letzter"
                    | "letztes"
                    | "derniere"
                    | "dernier"
                    | "pasada"
                    | "pasado"
            );
            let is_this = matches!(
                t0,
                "this" | "diese" | "diesen" | "dieser" | "ce" | "este" | "esta"
            );

            if is_next {
                if matches!(t1, "week" | "woche" | "semaine" | "semana") {
                    return Some(apply_relative(anchor, 1, RelUnit::Week));
                }
                if matches!(t1, "month" | "monat" | "mois" | "mes") {
                    return Some(apply_relative(anchor, 1, RelUnit::Month));
                }
                if let Some(wd) = parse_weekday(t1, locale) {
                    return m(next_weekday(anchor, wd), NaturalDateKind::NextWeekday(wd));
                }
            }
            if is_last {
                if matches!(t1, "week" | "woche" | "semaine" | "semana") {
                    return Some(apply_relative(anchor, -1, RelUnit::Week));
                }
                if matches!(t1, "month" | "monat" | "mois" | "mes") {
                    return Some(apply_relative(anchor, -1, RelUnit::Month));
                }
                if let Some(wd) = parse_weekday(t1, locale) {
                    return m(last_weekday(anchor, wd), NaturalDateKind::LastWeekday(wd));
                }
            }
            if is_this && let Some(wd) = parse_weekday(t1, locale) {
                return m(this_weekday(anchor, wd), NaturalDateKind::ThisWeekday(wd));
            }
            if matches!(t1, "prochaine" | "prochain") {
                if t0 == "semaine" {
                    return Some(apply_relative(anchor, 1, RelUnit::Week));
                }
                if t0 == "mois" {
                    return Some(apply_relative(anchor, 1, RelUnit::Month));
                }
                if let Some(wd) = parse_weekday(t0, locale) {
                    return m(next_weekday(anchor, wd), NaturalDateKind::NextWeekday(wd));
                }
            }
            None
        }
        3 => {
            if matches!(t0, "in" | "dans" | "en")
                && let Some(c) = parse_bounded_i32(t1, 3650)
                && let Some(u) = parse_unit(t2, locale)
            {
                return Some(apply_relative(anchor, c, u));
            }
            if t0 == "vor"
                && let Some(c) = parse_bounded_i32(t1, 3650)
                && let Some(u) = parse_unit(t2, locale)
            {
                return Some(apply_relative(anchor, -c, u));
            }
            if t2 == "ago"
                && let Some(c) = parse_bounded_i32(t0, 3650)
                && let Some(u) = parse_unit(t1, locale)
            {
                return Some(apply_relative(anchor, -c, u));
            }
            if matches!(t0, "end" | "ende" | "fin") && matches!(t1, "of" | "des" | "du" | "de") {
                if matches!(t2, "month" | "monats" | "mois" | "mes") {
                    return m(end_of_month(anchor), NaturalDateKind::EndOfMonth);
                }
                if matches!(t2, "week" | "woche" | "semaine" | "semana") {
                    return m(
                        end_of_week_for(anchor, week_start),
                        NaturalDateKind::EndOfWeek,
                    );
                }
            }
            if matches!(t0, "start" | "beginning" | "anfang" | "debut" | "inicio")
                && matches!(t1, "of" | "des" | "du" | "de")
            {
                if matches!(t2, "month" | "monats" | "mois" | "mes") {
                    return m(start_of_month(anchor), NaturalDateKind::StartOfMonth);
                }
                if matches!(t2, "week" | "woche" | "semaine" | "semana") {
                    return m(
                        start_of_week_for(anchor, week_start),
                        NaturalDateKind::StartOfWeek,
                    );
                }
            }
            None
        }
        _ => None,
    }
}
