//! What comes after some values, when people drag them further.

use nativeview_i18n::{CalendarDate, days_in_month};
use nativeview_query::EntityValue;

use crate::column::{can_hold, number_in};
use crate::environment::Environment;
use crate::schema::FieldType;

/// How values go on.
enum Series {
    /// `first + n * step`, over a power of ten.
    Number { first: i64, step: i64, scale: f64 },
    Day(Days),
    /// Days that all have the same time of day, in milliseconds.
    DayAt(Days, i64),
    Time { first: i64, step: i64 },
    /// A text that ends with a number, with zeros in front up to a width.
    Text { start: String, first: i64, step: i64, width: usize },
}

enum Days {
    Days { first: i64, step: i64 },
    /// Months since the year 0, and the day in them. A 31st is the last day of a shorter month.
    Months { first: i64, step: i64, day: u8 },
}

/// The values after `values`. A `None` is one that the field cannot hold.
///
/// Two or more numbers, dates or numbered texts with the same step between them go on with that step. Everything else
/// is repeated.
pub(crate) fn continued<'a>(
    kind: &'a FieldType,
    values: &'a [EntityValue],
    environment: &'a Environment,
) -> impl Iterator<Item = Option<EntityValue>> + 'a {
    let series = Series::of(kind, values, environment);
    (values.len()..).map(move |at| match &series {
        Some(series) => series.nth(kind, i64::try_from(at).ok()?, environment),
        None => values.get(at.checked_rem(values.len())?).cloned(),
    })
}

/// The first value and the step, if every step is the same and there is one.
fn steps(values: impl Iterator<Item = Option<i64>>) -> Option<(i64, i64)> {
    let values: Vec<i64> = values.collect::<Option<_>>()?;
    let [first, second, ..] = *values else {
        return None;
    };
    let step = second.checked_sub(first).filter(|step| *step != 0)?;
    let same = values.windows(2).all(|pair| pair[1].checked_sub(pair[0]) == Some(step));
    same.then_some((first, step))
}

impl Series {
    fn of(kind: &FieldType, values: &[EntityValue], environment: &Environment) -> Option<Self> {
        let numbers = values.iter().map(|value| number_in(kind, Some(value)));
        let whole = || numbers.clone().map(|number| (!number.is_nan()).then_some(number as i64));
        match kind {
            FieldType::Number => {
                // The steps of 0.1, 0.2, 0.3 are only the same in decimals.
                let scaled = |scale: f64| {
                    let integer = move |number: f64| {
                        let integer = (number * scale).round();
                        (integer.abs() < 9e15 && integer / scale == number).then_some(integer as i64)
                    };
                    numbers.clone().map(integer).collect::<Option<Vec<_>>>()
                };
                let (integers, scale) = (0..=12)
                    .map(|digits| 10f64.powi(digits))
                    .find_map(|scale| Some((scaled(scale)?, scale)))?;
                let (first, step) = steps(integers.into_iter().map(Some))?;
                Some(Self::Number { first, step, scale })
            }
            FieldType::Integer => {
                steps(whole()).map(|(first, step)| Self::Number { first, step, scale: 1.0 })
            }
            FieldType::Date => Days::of(whole()).map(Self::Day),
            FieldType::DateTime => {
                let split = || whole().map(|ms| ms.map(|ms| environment.day_and_time(ms)));
                let time = split().next()??.1;
                if split().all(|at| at.is_some_and(|(_, other)| other == time)) {
                    // At nine every day, also when clocks change.
                    let days = Days::of(split().map(|at| at.map(|(day, _)| day)));
                    if let Some(days) = days {
                        return Some(Self::DayAt(days, time));
                    }
                }
                steps(whole()).map(|(first, step)| Self::Time { first, step })
            }
            FieldType::Text => {
                let split = |value: &EntityValue| {
                    let text = value.as_str()?;
                    let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
                    let (start, number) = text.split_at(text.len() - digits);
                    Some((start.to_owned(), number.parse::<i64>().ok()?, number.to_owned()))
                };
                let parts: Vec<_> = values.iter().map(split).collect::<Option<_>>()?;
                let start = parts.first()?.0.clone();
                if parts.iter().any(|part| part.0 != start) {
                    return None;
                }
                let (first, step) = steps(parts.iter().map(|part| Some(part.1)))?;
                let zeros = parts.iter().filter(|part| part.2.starts_with('0')).map(|part| part.2.len());
                Some(Self::Text { start, first, step, width: zeros.max().unwrap_or(0) })
            }
            _ => None,
        }
    }

    fn nth(&self, kind: &FieldType, at: i64, environment: &Environment) -> Option<EntityValue> {
        let go_on = |first: i64, step: i64| first.checked_add(step.checked_mul(at)?);
        let whole = |number: i64| can_hold(kind, number as f64).then_some(EntityValue::Int(number));
        match self {
            Self::Number { first, step, scale } if *kind == FieldType::Number => {
                Some(EntityValue::Float(go_on(*first, *step)? as f64 / scale))
            }
            Self::Number { first, step, .. } | Self::Time { first, step } => whole(go_on(*first, *step)?),
            Self::Day(days) => whole(days.nth(at)?),
            Self::DayAt(days, time) => whole(environment.at(days.nth(at)?, *time)?),
            Self::Text { start, first, step, width } => {
                let number = go_on(*first, *step).filter(|number| *number >= 0)?;
                Some(EntityValue::Text(format!("{start}{number:0width$}")))
            }
        }
    }
}

impl Days {
    fn of(days: impl Iterator<Item = Option<i64>> + Clone) -> Option<Self> {
        let dates = days.clone().map(|day| CalendarDate::from_days_since_unix_epoch(day?).ok());
        let dates: Vec<CalendarDate> = dates.collect::<Option<_>>()?;
        let day = dates.iter().map(|date| date.day).max()?;
        let months = dates.iter().map(|date| Some(i64::from(date.year) * 12 + i64::from(date.month) - 1));
        let ends = dates.iter().all(|date| date.day == day.min(days_in_month(date.year, date.month)));
        // The first of January and the first of February go on with the first of March.
        if let (true, Some((first, step))) = (ends, steps(months)) {
            return Some(Self::Months { first, step, day });
        }
        steps(days).map(|(first, step)| Self::Days { first, step })
    }

    fn nth(&self, at: i64) -> Option<i64> {
        match self {
            Self::Days { first, step } => first.checked_add(step.checked_mul(at)?),
            Self::Months { first, step, day } => {
                let month = first.checked_add(step.checked_mul(at)?)?;
                let year = i32::try_from(month.div_euclid(12)).ok()?;
                let month = month.rem_euclid(12) as u8 + 1;
                let date = CalendarDate::new(year, month, (*day).min(days_in_month(year, month))).ok()?;
                Some(date.days_since_unix_epoch())
            }
        }
    }
}
