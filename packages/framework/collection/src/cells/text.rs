//! Values as people read and type them, also in other programs.

use nativeview_i18n::{
    CalendarDate, NumberSymbols, TimeZoneId, locale_metadata, parse_currency, parse_date, parse_number,
};
use nativeview_query::{EntityId, EntityValue};
use nativeview_search::fold;

use crate::column::{MAX_DAYS, can_hold, id_in, number_in, text_in};
use crate::environment::Environment;
use crate::schema::{ChoiceOption, FieldType};

const MS_PER_DAY: i64 = 86_400_000;
/// From here on, not every whole number is an `f64`.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// What the records of other tables are called. A reference is stored as an id, which nobody types.
pub trait Names {
    /// The name of a record.
    fn name(&self, table: &str, id: &EntityId) -> Option<String>;
    /// The record with this name.
    fn find(&self, table: &str, name: &str) -> Option<EntityId>;
    /// Up to `limit` records that people can mean by what they typed so far, and their names, the best first.
    fn search(&self, table: &str, text: &str, limit: usize) -> Vec<(EntityId, String)>;
}

/// Nobody has a name. References are written as ids, and cannot be read.
impl Names for () {
    fn name(&self, _: &str, _: &EntityId) -> Option<String> {
        None
    }

    fn find(&self, _: &str, _: &str) -> Option<EntityId> {
        None
    }

    fn search(&self, _: &str, _: &str, _: usize) -> Vec<(EntityId, String)> {
        Vec::new()
    }
}

impl FieldType {
    /// A value as text that [`read`](Self::read) takes back and that spreadsheets understand: numbers with the
    /// decimal sign of the language and nothing else, dates as `2024-02-29`, options and records by name.
    ///
    /// It is empty if there is no value.
    #[must_use]
    pub fn write(&self, value: &EntityValue, environment: &Environment, names: &dyn Names) -> String {
        let number = || Some(number_in(self, Some(value))).filter(|number| !number.is_nan());
        let one = |value: &EntityValue| {
            let id = id_in(self, value)?;
            Some(match self {
                Self::Choice { options, .. } => {
                    options.iter().find(|option| option.id == id).map_or(id, |option| &option.name).to_owned()
                }
                Self::Reference { table, .. } => names.name(table, &id.into()).unwrap_or_else(|| id.to_owned()),
                _ => return None,
            })
        };
        match self {
            Self::Text | Self::Rank => text_in(self, Some(value)).unwrap_or_default().to_owned(),
            Self::Integer if let EntityValue::Int(number) = value => number.to_string(),
            Self::Number | Self::Integer => number().map_or_else(String::new, |number| {
                let sign = NumberSymbols::for_locale(&environment.locale).decimal_sep;
                number.to_string().replace('.', sign)
            }),
            Self::Checkbox => if *value == EntityValue::Bool(true) { "TRUE" } else { "FALSE" }.to_owned(),
            Self::Date => number().map_or_else(String::new, |day| write_day(day as i64)),
            Self::DateTime => number().map_or_else(String::new, |ms| write_time(ms as i64, environment)),
            Self::Choice { .. } | Self::Reference { .. } => match value {
                EntityValue::List(values) if self.is_many() => {
                    // A value that is in the list twice counts once, as everywhere.
                    let is_first = |(at, value): &(usize, &EntityValue)| !values[..*at].contains(value);
                    let values = values.iter().enumerate().filter(is_first);
                    values.filter_map(|(_, value)| one(value)).collect::<Vec<_>>().join(", ")
                }
                value => one(value).unwrap_or_default(),
            },
        }
    }

    /// What people mean by a text, `None` if it is nothing this field can hold.
    ///
    /// Numbers and dates are read as the language of the [`Environment`] writes them. No text is no value.
    #[must_use]
    pub fn read(&self, text: &str, environment: &Environment, names: &dyn Names) -> Option<EntityValue> {
        let trimmed = text.trim();
        if text.is_empty() || (trimmed.is_empty() && *self != Self::Text) {
            return (*self != Self::Rank).then(|| self.empty());
        }
        let locale = &environment.locale;
        let number = || {
            parse_number(locale, trimmed).ok().or_else(|| {
                let money = parse_currency(locale, trimmed).ok()?;
                // `TOP 10` is no money of Tonga. A sign as `€` is clear everywhere, a name only where it is used.
                let is_name = trimmed.contains(char::is_alphabetic);
                (!is_name || money.currency_code == locale_metadata(locale).currency_code).then_some(money.amount)
            })
        };
        let one = |text: &str| match self {
            Self::Choice { options, .. } => option_of(options, text).map(|id| EntityValue::Text(id.to_owned())),
            Self::Reference { table, .. } => names.find(table, text).map(EntityValue::Ref),
            _ => None,
        };
        match self {
            Self::Text => Some(EntityValue::Text(text.to_owned())),
            Self::Number => number().map(EntityValue::Float),
            Self::Integer => {
                let number = number()?;
                if number.abs() < EXACT {
                    return can_hold(self, number).then_some(EntityValue::Int(number as i64));
                }
                let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
                digits.parse::<i64>().ok().filter(|exact| *exact as f64 == number).map(EntityValue::Int)
            }
            Self::Checkbox => {
                let is = |words: [&str; 7]| words.iter().any(|word| word.eq_ignore_ascii_case(trimmed));
                match (is(["true", "yes", "1", "x", "on", "\u{2713}", "\u{2611}"]), is(["false", "no", "0", "-", "off", "\u{2717}", "\u{2610}"])) {
                    (true, _) => Some(EntityValue::Bool(true)),
                    (_, true) => Some(EntityValue::Bool(false)),
                    _ => None,
                }
            }
            Self::Date => {
                let day = parse_date(locale, trimmed).ok()?.days_since_unix_epoch();
                can_hold(self, day as f64).then_some(EntityValue::Int(day))
            }
            Self::DateTime => {
                let ms = read_time(trimmed, environment)?;
                can_hold(self, ms as f64).then_some(EntityValue::Int(ms))
            }
            Self::Choice { many: false, .. } | Self::Reference { many: false, .. } => one(trimmed),
            Self::Choice { .. } | Self::Reference { .. } => read_many(trimmed, one).map(EntityValue::List),
            Self::Rank => None,
        }
    }

    /// What a record holds in this field if there is no value.
    #[must_use]
    pub fn empty(&self) -> EntityValue {
        match self {
            Self::Checkbox => EntityValue::Bool(false),
            kind if kind.is_many() => EntityValue::List(Vec::new()),
            _ => EntityValue::Null,
        }
    }
}

/// An option by its name, or by its id, or else by a name that differs only in case and accents.
fn option_of<'a>(options: &'a [ChoiceOption], text: &str) -> Option<&'a str> {
    let same = |option: &&ChoiceOption| option.name == text || option.id == text;
    let alike = |option: &&ChoiceOption| fold(&option.name) == fold(text);
    let found = options.iter().find(same).or_else(|| options.iter().find(alike));
    found.map(|option| option.id.as_str())
}

/// Reads a list. Names can have commas in them, so the longest one that is known counts.
fn read_many(text: &str, one: impl Fn(&str) -> Option<EntityValue>) -> Option<Vec<EntityValue>> {
    const SIGNS: [char; 3] = [',', ';', '\n'];
    let mut found: Vec<EntityValue> = Vec::new();
    let mut rest = text.trim_matches(|c: char| SIGNS.contains(&c) || c.is_whitespace());
    while !rest.is_empty() {
        let ends = rest.match_indices(SIGNS).map(|(at, _)| at).chain([rest.len()]);
        let ends: Vec<usize> = ends.collect();
        let (value, end) =
            ends.into_iter().rev().find_map(|end| Some((one(rest[..end].trim())?, end)))?;
        if !found.contains(&value) {
            found.push(value);
        }
        rest = rest[end..].trim_start_matches(|c: char| SIGNS.contains(&c) || c.is_whitespace());
    }
    Some(found)
}

fn write_day(day: i64) -> String {
    CalendarDate::from_days_since_unix_epoch(day).map_or_else(
        |_| String::new(),
        |date| {
            let sign = if date.year < 0 { "-" } else { "" };
            format!("{sign}{:04}-{:02}-{:02}", date.year.unsigned_abs(), date.month, date.day)
        },
    )
}

fn write_time(at: i64, environment: &Environment) -> String {
    let (day, time) = environment.day_and_time(at);
    let (seconds, ms) = (time / 1_000, time % 1_000);
    let mut text = format!("{} {:02}:{:02}", write_day(day), seconds / 3_600, seconds / 60 % 60);
    if time % 60_000 != 0 {
        text += &format!(":{:02}", seconds % 60);
    }
    if ms != 0 {
        text += &format!(".{ms:03}");
    }
    // When clocks go back, an hour comes twice. Without an offset, the text means the first one.
    let ahead = (day * MS_PER_DAY + time - at) / 60_000;
    if environment.at(day, time) != Some(at) {
        let sign = if ahead < 0 { '-' } else { '+' };
        text += &format!("{sign}{:02}:{:02}", ahead.abs() / 60, ahead.abs() % 60);
    }
    text
}

/// Milliseconds since 1970 of a day, or of a day and a time, as clocks there show it or with a zone.
fn read_time(text: &str, environment: &Environment) -> Option<i64> {
    let day_of = |text: &str| {
        let day = parse_date(&environment.locale, text).ok()?.days_since_unix_epoch();
        (day.unsigned_abs() <= MAX_DAYS as u64).then_some(day)
    };
    let Some(colon) = text.find(':') else {
        return environment.at(day_of(text)?, 0);
    };
    let digits = text[..colon].bytes().rev().take_while(u8::is_ascii_digit).count();
    let (date, time) = text.split_at(colon - digits);
    let date = date.trim_end_matches(|c: char| c == ',' || c.is_whitespace());
    let date = date.strip_suffix(['T', 't']).filter(|date| date.ends_with(|c: char| c.is_ascii_digit())).unwrap_or(date);
    let day = day_of(date)?;

    let end = time.find(|c: char| !c.is_ascii_digit() && c != ':' && c != '.').unwrap_or(time.len());
    let (clock, rest) = time.split_at(end);
    let mut parts = clock.split(':');
    let mut number = |largest: i64| {
        parts.next()?.parse::<i64>().ok().filter(|number| (0..=largest).contains(number))
    };
    let (hour, minute) = (number(23)?, number(59)?);
    let (second, ms) = match parts.next() {
        None => (0, 0),
        Some(second) => {
            let (second, fraction) = second.split_once('.').unwrap_or((second, ""));
            let digits = fraction.bytes().chain([b'0'; 3]).take(3);
            let ms = digits.map(|digit| i64::from(digit) - i64::from(b'0'));
            if fraction.contains('.') {
                return None;
            }
            (second.parse::<i64>().ok().filter(|second| *second < 60)?, ms.fold(0, |ms, digit| ms * 10 + digit))
        }
    };
    if parts.next().is_some() {
        return None;
    }
    let rest = rest.trim();
    let is = |words: [&str; 2]| words.iter().any(|word| word.eq_ignore_ascii_case(rest));
    let at = |hour: i64| (hour * 60 + minute) * 60_000 + second * 1_000 + ms;
    let twelve = (1..=12).contains(&hour);
    if rest.is_empty() {
        environment.at(day, at(hour))
    } else if twelve && is(["am", "a.m."]) {
        environment.at(day, at(hour % 12))
    } else if twelve && is(["pm", "p.m."]) {
        environment.at(day, at(hour % 12 + 12))
    } else {
        Some(day * MS_PER_DAY + at(hour) - read_offset(rest)?)
    }
}

/// How many milliseconds clocks in a zone are ahead, from `Z`, `+02:00` or `+0200`.
fn read_offset(zone: &str) -> Option<i64> {
    let seconds = TimeZoneId::parse(zone).ok()?.fixed_offset_seconds()?;
    Some(i64::from(seconds) * 1_000)
}
