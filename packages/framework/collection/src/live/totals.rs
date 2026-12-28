//! What the values of a group add up to, kept up to date as records come and go.

use std::collections::BTreeMap;

use crate::column::{Column, Columns};
use crate::view::Aggregate;

use super::exact_sum::ExactSum;

/// A total a view asks for: what to make of which field.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TotalOf {
    pub(crate) aggregate: Aggregate,
    /// Position of the field. Counting records needs none.
    pub(crate) field: Option<usize>,
}

/// A value, as something that can be told apart from others.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Distinct {
    Number(u64),
    Code(u32),
    Text(Box<str>),
}

/// The state behind one total of one group.
#[derive(Debug)]
pub(crate) enum Tally {
    /// The group knows how many records it has.
    Records,
    Filled(u32),
    Empty(u32),
    Distinct(BTreeMap<Distinct, u32>),
    Sum(Box<ExactSum>, u32),
    Average(Box<ExactSum>, u32),
    /// The smallest or largest number, or `NaN`. If the record that held it left, it has to be looked for.
    Extreme { value: f64, lost: bool },
}

impl TotalOf {
    pub(crate) fn tally(self) -> Tally {
        match self.aggregate {
            Aggregate::Count => Tally::Records,
            Aggregate::Filled => Tally::Filled(0),
            Aggregate::Empty => Tally::Empty(0),
            Aggregate::Distinct => Tally::Distinct(BTreeMap::new()),
            Aggregate::Sum => Tally::Sum(Box::new(ExactSum::new()), 0),
            Aggregate::Average => Tally::Average(Box::new(ExactSum::new()), 0),
            Aggregate::Min | Aggregate::Max => Tally::Extreme {
                value: f64::NAN,
                lost: false,
            },
        }
    }

    /// Whether `a` is what this total looks for rather than `b`.
    fn prefers(self, a: f64, b: f64) -> bool {
        match self.aggregate {
            Aggregate::Min => a < b,
            _ => a > b,
        }
    }

    /// Counts a record in, or out if it was in before.
    pub(crate) fn count(self, tally: &mut Tally, columns: &Columns, row: usize, comes: bool) {
        let Some(column) = self.field.and_then(|field| columns.get(field)) else {
            return;
        };
        let step = |count: &mut u32| {
            if comes {
                *count += 1;
            } else {
                *count -= 1;
            }
        };
        match tally {
            Tally::Records => {}
            Tally::Filled(count) => {
                if column.is_filled(row) {
                    step(count);
                }
            }
            Tally::Empty(count) => {
                if !column.is_filled(row) {
                    step(count);
                }
            }
            Tally::Distinct(values) => each_value(column, row, |value| {
                if comes {
                    *values.entry(value).or_insert(0) += 1;
                } else if let Some(count) = values.get_mut(&value) {
                    *count -= 1;
                    if *count == 0 {
                        values.remove(&value);
                    }
                }
            }),
            Tally::Sum(sum, count) | Tally::Average(sum, count) => {
                let value = column.number(row);
                if !value.is_nan() {
                    sum.add(if comes { value } else { -value });
                    step(count);
                }
            }
            Tally::Extreme { value: held, lost } => {
                let value = column.number(row);
                if value.is_nan() {
                    return;
                }
                if !comes {
                    *lost |= value == *held;
                } else if held.is_nan() || self.prefers(value, *held) {
                    *held = value;
                }
            }
        }
    }

    /// Looks through the rows of the group for an extreme that left it.
    pub(crate) fn settle(
        self,
        tally: &mut Tally,
        columns: &Columns,
        each_row: impl FnOnce(&mut dyn FnMut(u32)),
    ) {
        let (Tally::Extreme { value, lost }, Some(column)) =
            (tally, self.field.and_then(|field| columns.get(field)))
        else {
            return;
        };
        if std::mem::take(lost) {
            *value = f64::NAN;
            each_row(&mut |row| {
                let candidate = column.number(row as usize);
                if !candidate.is_nan() && (value.is_nan() || self.prefers(candidate, *value)) {
                    *value = candidate;
                }
            });
        }
    }
}

impl Tally {
    /// The total, or `None` if no record has a value.
    pub(crate) fn value(&self, records: u32) -> Option<f64> {
        match self {
            Self::Records => Some(f64::from(records)),
            Self::Filled(count) | Self::Empty(count) => Some(f64::from(*count)),
            Self::Distinct(values) => Some(values.len() as f64),
            Self::Sum(_, 0) | Self::Average(_, 0) => None,
            Self::Sum(sum, _) => Some(sum.value()),
            Self::Average(sum, count) => Some(sum.average(*count)),
            Self::Extreme { value, .. } => (!value.is_nan()).then_some(*value),
        }
    }
}

fn each_value(column: &Column, row: usize, mut visit: impl FnMut(Distinct)) {
    let number = column.number(row);
    if !number.is_nan() {
        visit(Distinct::Number(number.to_bits()));
    }
    for code in column.codes_in(row) {
        visit(Distinct::Code(*code));
    }
    if let Some(text) = column.text(row) {
        visit(Distinct::Text(text.raw.clone()));
    }
}
