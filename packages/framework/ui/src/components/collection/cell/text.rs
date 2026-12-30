//! Values as people read them, in their language and time zone.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_collection_view::prelude::{ChoiceOption, Field, FieldType, GroupBy, Names, Near, UseTable};
use nativeview_i18n::{
    CalendarDate, DateStyle, LocaleId, NumberFormatOptions, TimeStyle, TimeZoneId, ZonedDateTime,
    format_date, format_date_time_skeleton, format_integer, format_number, format_time,
};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::Memo;

use crate::components::collection::{CellContext, CollectionFrame, Phrase};

const SECONDS_PER_DAY: i64 = 86_400;
/// More digits than this are the noise of calculating with `f64`.
const FRACTION_DIGITS: u32 = 6;

/// What the text of a value depends on besides the value. Whoever reads it runs again when that changes, and not when
/// any record does.
#[derive(Clone, Copy)]
pub(crate) struct Words {
    language: Memo<Language>,
    names: Memo<Known>,
}

#[derive(Clone, PartialEq)]
struct Language {
    locale: LocaleId,
    time_zone: TimeZoneId,
    /// Dates in this one are written without it.
    year: i32,
}

/// [`Names`] that are the same if they are the same ones.
#[derive(Clone)]
struct Known(Rc<dyn Names>);

impl PartialEq for Known {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Words {
    pub(crate) fn new(table: UseTable) -> Self {
        let language = move || {
            table.collection().environment(|environment| Language {
                locale: environment.locale.clone(),
                time_zone: environment.time_zone.clone(),
                year: date(environment.today()).map_or(0, |date| date.year),
            })
        };
        Self { language: Memo::new(language), names: Memo::new(move || Known(table.rules(|rules| rules.names.clone()))) }
    }

    /// The language that people read.
    pub(crate) fn locale(self) -> LocaleId {
        self.language.with(|language| language.locale.clone())
    }

    /// What the records of other collections are called.
    pub(super) fn names(self) -> Rc<dyn Names> {
        self.names.with(|names| Rc::clone(&names.0))
    }
}

/// The calendar day this many days after 1970-01-01, if it is in a year that calendars know.
pub(super) fn date(day: i64) -> Option<CalendarDate> {
    CalendarDate::from_days_since_unix_epoch(day).ok().filter(|date| (1..=9_999).contains(&date.year))
}

impl Language {
    fn day(&self, day: i64) -> Option<String> {
        let date = date(day)?;
        if date.year != self.year {
            return Some(format_date(&self.locale, date, DateStyle::Medium));
        }
        let noon = ZonedDateTime::from_epoch_seconds(day * SECONDS_PER_DAY, TimeZoneId::utc()).ok()?;
        Some(format_date_time_skeleton(&self.locale, &noon, "MMMd"))
    }

    fn time(&self, ms: i64) -> Option<String> {
        let at = ZonedDateTime::from_epoch_seconds(ms.div_euclid(1_000), self.time_zone.clone()).ok()?;
        let day = self.day(at.date().days_since_unix_epoch())?;
        Some(format!("{day}, {}", format_time(&self.locale, at.time(), TimeStyle::Short)))
    }

    fn number(&self, number: f64) -> String {
        format_number(&self.locale, number, NumberFormatOptions::default().with_fraction_digits(None, Some(FRACTION_DIGITS)))
    }
}

/// A value as people read it, in one line. It is empty if there is none.
pub(crate) fn text(frame: CollectionFrame, field: &Field, value: &EntityValue) -> String {
    if let Some(format) = frame.column(&field.id, |column| column.format.clone()) {
        return format(value);
    }
    let language = |write: &dyn Fn(&Language) -> Option<String>| frame.words.language.with(write).unwrap_or_default();
    match (&field.kind, value) {
        (FieldType::Text | FieldType::Rank, EntityValue::Text(text)) => text.clone(),
        (FieldType::Checkbox, value) => {
            frame.say(if value.as_bool() == Some(true) { Phrase::Checked } else { Phrase::NotChecked })
        }
        (FieldType::Number | FieldType::Integer, EntityValue::Int(number)) => {
            language(&|language| Some(format_integer(&language.locale, *number)))
        }
        (FieldType::Number | FieldType::Integer, EntityValue::Float(number)) if number.is_finite() => {
            language(&|language| Some(language.number(*number)))
        }
        (FieldType::Date, EntityValue::Int(day)) => language(&|language| language.day(*day)),
        (FieldType::DateTime, EntityValue::Int(ms)) => language(&|language| language.time(*ms)),
        (FieldType::Choice { .. } | FieldType::Reference { .. }, value) => {
            let names: Vec<_> = field.kind.ids(value).filter_map(|id| name(frame, field, id)).collect();
            names.join(", ")
        }
        _ => String::new(),
    }
}

/// Whether there is nothing to show of a value. The caller runs again when that changes.
pub(crate) fn is_empty(frame: CollectionFrame, cell: &CellContext) -> bool {
    let value = cell.value();
    if frame.column(&cell.field.id, |column| column.render).is_some() {
        return match &value {
            EntityValue::Null => true,
            EntityValue::Text(text) => text.is_empty(),
            EntityValue::List(values) => values.is_empty(),
            _ => false,
        };
    }
    value == EntityValue::Null || text(frame, &cell.field, &value).is_empty()
}

/// The id of an option or of a record.
pub(super) fn id_of(value: &EntityValue) -> &str {
    match value {
        EntityValue::Text(id) => id,
        EntityValue::Ref(id) => id.as_str(),
        _ => "",
    }
}

/// What an option or a record is called.
pub(super) fn name<'a>(frame: CollectionFrame, field: &'a Field, id: &'a EntityValue) -> Option<Cow<'a, str>> {
    match (&field.kind, id) {
        (FieldType::Choice { options, .. }, EntityValue::Text(id)) => {
            Some(option(options, id).map_or(id, |(_, option)| &option.name).into())
        }
        (FieldType::Reference { table, .. }, EntityValue::Ref(id)) => Some(record_name(frame, table, id).into()),
        _ => None,
    }
}

/// The option with this id, and its place among the others.
pub(super) fn option<'a>(options: &'a [ChoiceOption], id: &str) -> Option<(usize, &'a ChoiceOption)> {
    options.iter().enumerate().find(|(_, option)| option.id == id)
}

fn record_name(frame: CollectionFrame, table: &str, id: &EntityId) -> String {
    frame.words.names().name(table, id).unwrap_or_else(|| id.as_str().to_owned())
}

/// What the records of a group have in common that is divided `by` this, or none if they have no value.
///
/// Dates and times can be grouped by days and more, and numbers by ranges. Then the value is where the span starts.
pub(super) fn group_text(frame: CollectionFrame, field: &Field, by: GroupBy, value: &EntityValue) -> Option<String> {
    if *value == EntityValue::Null {
        return None;
    }
    let words = frame.words.language;
    let text = match (by, value) {
        (GroupBy::Range { size, .. }, EntityValue::Float(start)) => {
            let (from, to) = words.with(|language| (language.number(*start), language.number(start + size)));
            frame.say(Phrase::Range { from: &from, to: &to })
        }
        (GroupBy::Quarter, EntityValue::Int(day)) => {
            let year = words.with(|language| span(language, GroupBy::Year, *day))?;
            frame.say(Phrase::Quarter { quarter: (date(*day)?.month - 1) / 3 + 1, year: &year })
        }
        (GroupBy::Ahead | GroupBy::Ago, value) => frame.say(Phrase::Near(Near::of(by, value)?)),
        // For a time too, this is a day and no time.
        (GroupBy::Day, EntityValue::Int(day)) => words.with(|language| language.day(*day))?,
        (GroupBy::Month | GroupBy::Year | GroupBy::Week, EntityValue::Int(day)) => {
            words.with(|language| span(language, by, *day))?
        }
        _ => text(frame, field, value),
    };
    (!text.is_empty()).then_some(text)
}

/// What stands above the records of a group.
pub(crate) fn group_name(frame: CollectionFrame, field: &Field, by: GroupBy, value: &EntityValue) -> String {
    group_text(frame, field, by, value).unwrap_or_else(|| frame.say(Phrase::No(&frame.title(field))))
}

fn span(language: &Language, by: GroupBy, day: i64) -> Option<String> {
    let first = date(day)?;
    let at = ZonedDateTime::from_epoch_seconds(day * SECONDS_PER_DAY, TimeZoneId::utc()).ok()?;
    Some(match by {
        GroupBy::Year => format_date_time_skeleton(&language.locale, &at, "y"),
        GroupBy::Month => format_date_time_skeleton(&language.locale, &at, "yMMMM"),
        _ => nativeview_i18n::format_date_range(&language.locale, first, date(day + 6)?, DateStyle::Medium),
    })
}
