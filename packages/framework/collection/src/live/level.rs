//! One division of the records into groups: which groups a record is in, and in which order they come.

use std::cmp::Ordering;

use nativeview_query::EntityValue;

use crate::column::{CHECKED, Column, Columns, MAX_DAYS, Text, UNCHECKED, id_in, number_in, text_in};
use crate::environment::{Environment, Span};
use crate::schema::FieldType;
use crate::view::Order;

use super::ranges::Ranges;

/// What the records of a group have in common.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Key {
    /// No value.
    Nothing,
    /// A number, the first number of a range, or the first day of a span.
    Number(f64),
    Code(u32),
    Text(Text),
}

/// What counts as the same value, see [`GroupBy`](crate::GroupBy).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Divide {
    Value,
    /// Spans of a field that holds days.
    Days(Span),
    /// Spans of a field that holds points in time.
    Times(Span),
    Range(Ranges),
    Initial,
}

#[derive(Debug)]
pub(crate) struct Level {
    pub(crate) field: usize,
    pub(crate) divide: Divide,
    pub(crate) order: Order,
    /// Groups that are there without a record, in order.
    pub(crate) always: Vec<Key>,
}

impl Level {
    /// Calls `visit` with every group the row belongs to: one, or as many as it has values.
    pub(crate) fn keys(
        &self,
        columns: &Columns,
        environment: &Environment,
        row: usize,
        mut visit: impl FnMut(Key),
    ) {
        let Some(column) = columns.get(self.field) else {
            return;
        };
        if let [first, others @ ..] = column.codes_in(row) {
            visit(Key::Code(*first));
            others.iter().for_each(|code| visit(Key::Code(*code)));
        } else if let Some(text) = column.text(row) {
            visit(self.key_of(text, column));
        } else {
            let number = column.number(row);
            visit(if number.is_nan() {
                Key::Nothing
            } else {
                Key::Number(self.start(number, environment))
            });
        }
    }

    /// The group a text belongs to.
    pub(crate) fn key_of(&self, text: &Text, column: &Column) -> Key {
        match self.divide {
            Divide::Initial => initial(text, column),
            _ => Key::Text(text.clone()),
        }
    }

    /// The first number or day of the group a number belongs to.
    pub(crate) fn start(&self, number: f64, environment: &Environment) -> f64 {
        match self.divide {
            Divide::Value | Divide::Initial => number,
            Divide::Days(span) => span.start(number as i64, environment.week_start) as f64,
            Divide::Times(span) => {
                let day = environment.day_of(number as i64);
                span.start(day, environment.week_start) as f64
            }
            Divide::Range(ranges) => ranges.start_of(number),
        }
    }

    pub(crate) fn compare(&self, a: &Key, b: &Key, column: &Column) -> Ordering {
        let smallest_first = match (a, b) {
            (Key::Nothing, _) | (_, Key::Nothing) => {
                return (*a == Key::Nothing).cmp(&(*b == Key::Nothing));
            }
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::Code(a), Key::Code(b)) => column.compare_codes(*a, *b),
            // Texts that a language does not tell apart are still two groups.
            (Key::Text(a), Key::Text(b)) => a.compare(b).then_with(|| a.raw.cmp(&b.raw)),
            // A field has keys of one form.
            _ => Ordering::Equal,
        };
        self.order.of(smallest_first)
    }

    /// The key as people and records know it.
    pub(crate) fn value(&self, key: &Key, kind: &FieldType, column: &Column) -> EntityValue {
        match key {
            Key::Nothing => EntityValue::Null,
            Key::Number(number) => match (kind, self.divide) {
                (FieldType::Number, _) | (_, Divide::Range(_)) => EntityValue::Float(*number),
                _ => EntityValue::Int(*number as i64),
            },
            Key::Code(code) => column.stored_code(kind, *code),
            Key::Text(text) => EntityValue::Text(text.raw.to_string()),
        }
    }

    /// The other way round. `None` if no record can have it.
    pub(crate) fn key(&self, value: &EntityValue, kind: &FieldType, column: &Column) -> Option<Key> {
        let number = |kind: &FieldType| {
            let number = number_in(kind, Some(value));
            (!number.is_nan()).then_some(Key::Number(number))
        };
        match (self.divide, kind, value) {
            (_, _, EntityValue::Null) => Some(Key::Nothing),
            // A span is known by its first day, which can be before the first day a date can have.
            (Divide::Days(_) | Divide::Times(_), _, EntityValue::Int(day)) => {
                let is_near = day.unsigned_abs() <= MAX_DAYS as u64 + 366;
                is_near.then_some(Key::Number(*day as f64))
            }
            (Divide::Days(_) | Divide::Times(_), ..) => None,
            // Ranges of whole numbers can start anywhere.
            (Divide::Range(_), ..) => number(&FieldType::Number),
            (_, FieldType::Checkbox, EntityValue::Bool(checked)) => {
                Some(Key::Code(if *checked { CHECKED } else { UNCHECKED }))
            }
            (_, FieldType::Checkbox, _) => None,
            (_, FieldType::Choice { .. } | FieldType::Reference { .. }, _) => {
                id_in(kind, value).and_then(|id| column.known_code(id)).map(Key::Code)
            }
            (_, FieldType::Text | FieldType::Rank, _) => {
                text_in(kind, Some(value)).map(|text| Key::Text(column.as_text(text)))
            }
            _ => number(kind),
        }
    }
}

/// The first letter, digit or sign, in upper case and without its accent.
fn initial(text: &Text, column: &Column) -> Key {
    let folded = text.folded().trim_start();
    let first = folded.chars().next().or_else(|| text.raw.chars().next());
    first.map_or(Key::Nothing, |first| {
        Key::Text(column.as_text(&first.to_uppercase().to_string()))
    })
}
