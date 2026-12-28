//! A formula that is ready to run: [`Test`] for conditions, [`Number`] and [`TextValue`] for values.
//!
//! Types were checked and names looked up when it was compiled, so nothing in here can fail.

use std::cmp::Ordering;

use crate::column::{Columns, Text, canonical};
use crate::environment::Environment;

use super::{Arithmetic, Comparison};

/// A condition about one row.
#[derive(Debug, Clone)]
pub(crate) enum Test {
    Always(bool),
    Not(Box<Test>),
    All(Vec<Test>),
    Any(Vec<Test>),
    /// The first condition has the result of one of the others.
    Among(Box<Test>, Vec<Test>),
    Number(Comparison, Number, Number),
    NoNumber(Number),
    /// The field has one of these codes.
    OneOf(usize, Box<[u32]>),
    /// The option of the field, compared with another one in the order of the options.
    Ordered(Comparison, usize, u32),
    /// Two fields hold the same options or records.
    SameIds(usize, usize),
    /// The first field holds what the second one does.
    ContainsIds(usize, usize),
    Text(Comparison, TextValue, TextValue),
    NoText(TextValue),
}

/// A number computed from one row.
#[derive(Debug, Clone)]
pub(crate) enum Number {
    Constant(f64),
    Field(usize),
    DayOf(Box<Number>),
    Calculate(Arithmetic, Box<Number>, Box<Number>),
}

/// A text from one row.
#[derive(Debug, Clone)]
pub(crate) enum TextValue {
    Constant(Text),
    Field(usize),
}

impl Arithmetic {
    /// `NaN` if one of them is, or if there is no result.
    pub(crate) fn apply(self, a: f64, b: f64) -> f64 {
        canonical(match self {
            Self::Add => a + b,
            Self::Subtract => a - b,
            Self::Multiply => a * b,
            Self::Divide => a / b,
        })
    }
}

impl Comparison {
    const fn accepts(self, order: Ordering) -> bool {
        match self {
            Self::Equal => order.is_eq(),
            Self::Different => order.is_ne(),
            Self::Below => order.is_lt(),
            Self::AtMost => order.is_le(),
            Self::Above => order.is_gt(),
            Self::AtLeast => order.is_ge(),
            Self::Contains | Self::StartsWith | Self::EndsWith => false,
        }
    }

    /// The result if at least one side has no value.
    fn without_value(self, both: bool) -> bool {
        match self {
            Self::Equal => both,
            Self::Different => !both,
            _ => false,
        }
    }
}

impl Test {
    pub(crate) fn holds(&self, columns: &Columns, environment: &Environment, row: usize) -> bool {
        let holds = |test: &Self| test.holds(columns, environment, row);
        let ids = |field: usize| {
            let column = columns.get(field);
            let codes = column.map_or(&[][..], |column| column.codes_in(row));
            codes.iter().filter_map(move |code| column.map(|column| column.id(*code)))
        };
        match self {
            Self::Always(result) => *result,
            Self::Not(test) => !holds(test),
            Self::All(tests) => tests.iter().all(holds),
            Self::Any(tests) => tests.iter().any(holds),
            Self::Among(test, results) => {
                let holding = holds(test);
                results.iter().any(|result| holds(result) == holding)
            }
            Self::Number(comparison, a, b) => {
                let (a, b) = (
                    a.value(columns, environment, row),
                    b.value(columns, environment, row),
                );
                match a.partial_cmp(&b) {
                    Some(order) => comparison.accepts(order),
                    None => comparison.without_value(a.is_nan() && b.is_nan()),
                }
            }
            Self::NoNumber(number) => number.value(columns, environment, row).is_nan(),
            Self::OneOf(field, codes) => columns
                .get(*field)
                .is_some_and(|column| column.has_one_of(row, codes)),
            Self::Ordered(comparison, field, option) => {
                columns.get(*field).is_some_and(|column| match column.codes_in(row) {
                    [code] => comparison.accepts(column.compare_codes(*code, *option)),
                    _ => false,
                })
            }
            Self::SameIds(a, b) => {
                ids(*a).count() == ids(*b).count() && ids(*a).all(|id| ids(*b).any(|other| id == other))
            }
            Self::ContainsIds(a, b) => {
                ids(*b).next().is_some() && ids(*b).all(|id| ids(*a).any(|other| id == other))
            }
            Self::Text(comparison, a, b) => {
                let (a, b) = (a.value(columns, row), b.value(columns, row));
                let (Some(a), Some(b)) = (a, b) else {
                    return comparison.without_value(a.is_none() && b.is_none());
                };
                match comparison {
                    Comparison::Contains => a.folded().contains(b.folded()),
                    Comparison::StartsWith => a.folded().starts_with(b.folded()),
                    Comparison::EndsWith => a.folded().ends_with(b.folded()),
                    comparison => comparison.accepts(a.folded().cmp(b.folded())),
                }
            }
            Self::NoText(text) => text.value(columns, row).is_none(),
        }
    }
}

impl Number {
    /// `NaN` if there is none.
    fn value(&self, columns: &Columns, environment: &Environment, row: usize) -> f64 {
        match self {
            Self::Constant(number) => *number,
            Self::Field(field) => columns.get(*field).map_or(f64::NAN, |column| column.number(row)),
            Self::DayOf(time) => {
                let ms = time.value(columns, environment, row);
                if ms.is_nan() { ms } else { environment.day_of(ms as i64) as f64 }
            }
            Self::Calculate(arithmetic, a, b) => {
                let a = a.value(columns, environment, row);
                let b = b.value(columns, environment, row);
                arithmetic.apply(a, b)
            }
        }
    }
}

impl TextValue {
    fn value<'a>(&'a self, columns: &'a Columns, row: usize) -> Option<&'a Text> {
        match self {
            Self::Constant(text) => Some(text),
            Self::Field(field) => columns.get(*field)?.text(row),
        }
    }
}
