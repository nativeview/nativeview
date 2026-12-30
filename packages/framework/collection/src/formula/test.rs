//! A formula that is ready to run: [`Test`] for conditions, [`Number`] and [`TextValue`] for values.
//!
//! Types were checked and names looked up when it was compiled, so nothing in here can fail.

use std::cmp::Ordering;

use nativeview_query::EntityId;

use crate::column::{Text, canonical};
use crate::live::tree::Rows;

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
    /// The row has this record.
    Is(EntityId),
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
    pub(crate) fn holds(&self, rows: Rows<'_>, row: usize) -> bool {
        let columns = rows.columns;
        let holds = |test: &Self| test.holds(rows, row);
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
                let (a, b) = (a.value(rows, row), b.value(rows, row));
                match a.partial_cmp(&b) {
                    Some(order) => comparison.accepts(order),
                    None => comparison.without_value(a.is_nan() && b.is_nan()),
                }
            }
            Self::NoNumber(number) => number.value(rows, row).is_nan(),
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
                let (a, b) = (a.value(rows, row), b.value(rows, row));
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
            Self::NoText(text) => text.value(rows, row).is_none(),
            Self::Is(id) => rows.ids.get(row).is_some_and(|there| there.as_ref() == Some(id)),
        }
    }
}

impl Number {
    /// `NaN` if there is none.
    fn value(&self, rows: Rows<'_>, row: usize) -> f64 {
        match self {
            Self::Constant(number) => *number,
            Self::Field(field) => rows.columns.get(*field).map_or(f64::NAN, |column| column.number(row)),
            Self::DayOf(time) => {
                let ms = time.value(rows, row);
                if ms.is_nan() { ms } else { rows.environment.day_of(ms as i64) as f64 }
            }
            Self::Calculate(arithmetic, a, b) => arithmetic.apply(a.value(rows, row), b.value(rows, row)),
        }
    }
}

impl TextValue {
    fn value<'a>(&'a self, rows: Rows<'a>, row: usize) -> Option<&'a Text> {
        match self {
            Self::Constant(text) => Some(text),
            Self::Field(field) => rows.columns.get(*field)?.text(row),
        }
    }
}
