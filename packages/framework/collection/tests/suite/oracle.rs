//! What a view has to show, computed from the records in the most obvious way: go through all of them, every time.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use nativeview_collection::{
    Aggregate, Arithmetic, Comparison, Environment, Field, FieldType, Formula, GroupBy, GroupRef, Order,
    Schema, ViewRef, ViewSpec,
};
use nativeview_i18n::{CalendarDate, CollationOptions, sort_key};
use nativeview_query::{EntityId, EntityValue, FieldMap};
use nativeview_search::fold;

use crate::Table;

/// A value without its storage: what a field holds after everything that does not fit its kind is left out.
#[derive(Debug, Clone, PartialEq)]
pub enum Plain {
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
    /// Options or records, with whether there can be several.
    Ids(Vec<String>, bool),
    Record(Option<String>),
}

#[derive(Debug)]
pub struct Expected {
    value: EntityValue,
    len: usize,
    totals: Vec<Option<f64>>,
    groups: Vec<Expected>,
    /// Each with whether the filter lets it in, and the record above it.
    records: Vec<(EntityId, bool, Option<EntityId>)>,
}

type Record<'a> = (&'a EntityId, &'a FieldMap);

/// The records of a view, and which of them are below others.
struct Forest<'a> {
    /// In the order of the view, as if none was below another.
    shown: Vec<Record<'a>>,
    /// For each of them, whether the filter lets it in, and the record above it.
    known: Vec<(bool, Option<EntityId>)>,
}

impl<'a> Forest<'a> {
    fn place(&self, id: &EntityId) -> usize {
        self.shown.iter().position(|(other, _)| *other == id).unwrap()
    }

    fn below(&self, above: Option<&EntityId>) -> Vec<Record<'a>> {
        let records = self.shown.iter().zip(&self.known);
        records.filter(|(_, (_, over))| over.as_ref() == above).map(|(record, _)| *record).collect()
    }

    /// The records and what is below them, from top to bottom.
    fn all(&self, records: &[Record<'a>]) -> Vec<Record<'a>> {
        let with_below = |record: &Record<'a>| {
            let below = self.all(&self.below(Some(record.0)));
            std::iter::once(*record).chain(below).collect::<Vec<_>>()
        };
        records.iter().flat_map(with_below).collect()
    }
}

pub struct Oracle<'a> {
    pub schema: &'a Schema,
    pub environment: &'a Environment,
    pub table: &'a Table,
}

impl Oracle<'_> {
    pub fn plain(&self, record: &FieldMap, id: &str) -> Plain {
        let kind = &self.schema.field(id).unwrap().kind;
        let value = record.get(id).unwrap_or(&EntityValue::Null);
        let ids = |values: &[EntityValue], many| {
            let mut ids: Vec<String> = Vec::new();
            for value in values {
                let id = match (kind, value) {
                    (FieldType::Choice { .. }, EntityValue::Text(id)) => id.clone(),
                    (FieldType::Reference { .. }, EntityValue::Ref(id)) => id.as_str().to_owned(),
                    _ => continue,
                };
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
            }
            Plain::Ids(ids, many)
        };
        match (kind, value) {
            (FieldType::Checkbox, value) => Plain::Bool(*value == EntityValue::Bool(true)),
            (FieldType::Integer, EntityValue::Float(number))
                if number.fract() != 0.0 || !(-(2f64.powi(63))..2f64.powi(63)).contains(number) =>
            {
                Plain::Nothing
            }
            (FieldType::Number | FieldType::Integer, EntityValue::Float(number)) if number.is_finite() => {
                Plain::Number(if *number == 0.0 { 0.0 } else { *number })
            }
            (FieldType::Number | FieldType::Integer, EntityValue::Int(number)) => {
                Plain::Number(*number as f64)
            }
            (FieldType::Date, EntityValue::Int(day)) if day.abs() <= 100_000_000 => {
                Plain::Number(*day as f64)
            }
            (FieldType::DateTime, EntityValue::Int(ms)) if ms.abs() <= 8_640_000_000_000_000 => {
                Plain::Number(*ms as f64)
            }
            (FieldType::Text, EntityValue::Text(text)) if !text.is_empty() => Plain::Text(text.clone()),
            // The tests only write ranks and one word that is none.
            (FieldType::Rank, EntityValue::Text(text)) if !text.is_empty() && text != "Nope" => {
                Plain::Text(text.clone())
            }
            (FieldType::Choice { many, .. } | FieldType::Reference { many, .. }, value) => {
                match value {
                    EntityValue::List(values) if *many => ids(values, true),
                    value => ids(std::slice::from_ref(value), *many),
                }
            }
            _ => Plain::Nothing,
        }
    }

    pub fn accepts(&self, filter: &Formula, record: Record<'_>) -> bool {
        self.eval(filter, record) == Plain::Bool(true)
    }

    fn eval(&self, formula: &Formula, record: Record<'_>) -> Plain {
        let eval = |formula: &Formula| self.eval(formula, record);
        match formula {
            Formula::Id => Plain::Record(Some(record.0.as_str().to_owned())),
            Formula::Value(value) => match value {
                EntityValue::Bool(value) => Plain::Bool(*value),
                EntityValue::Int(value) => Plain::Number(*value as f64),
                EntityValue::Float(value) if value.is_finite() => Plain::Number(*value),
                EntityValue::Text(text) if !text.is_empty() => Plain::Text(text.clone()),
                EntityValue::Ref(id) if !id.as_str().is_empty() => {
                    Plain::Record(Some(id.as_str().to_owned()))
                }
                _ => Plain::Nothing,
            },
            Formula::Field(id) => self.plain(record.1, id),
            Formula::Now => Plain::Number(self.environment.now_ms as f64),
            Formula::Today => Plain::Number(self.environment.today() as f64),
            Formula::Me => Plain::Record(self.environment.me.as_ref().map(|me| me.as_str().to_owned())),
            Formula::DayOf(time) => match eval(time) {
                Plain::Number(ms) => Plain::Number(self.environment.day_of(ms as i64) as f64),
                _ => Plain::Nothing,
            },
            Formula::Not(test) => Plain::Bool(eval(test) != Plain::Bool(true)),
            Formula::All(tests) => Plain::Bool(tests.iter().all(|test| eval(test) == Plain::Bool(true))),
            Formula::Any(tests) => Plain::Bool(tests.iter().any(|test| eval(test) == Plain::Bool(true))),
            // A box that is not checked is empty.
            Formula::Empty(value) => {
                let value = eval(value);
                Plain::Bool(is_nothing(&value) || value == Plain::Bool(false))
            }
            Formula::OneOf(value, options) => {
                let value = eval(value);
                Plain::Bool(options.iter().any(|option| match (&value, &eval(option)) {
                    (value, Plain::Nothing) => is_nothing(value) || *value == Plain::Bool(false),
                    (Plain::Ids(ids, _), Plain::Text(id) | Plain::Record(Some(id))) => ids.contains(id),
                    (Plain::Ids(ids, true), Plain::Ids(one, false)) if !one.is_empty() => {
                        ids.contains(&one[0])
                    }
                    (value, option) => self.compare(Comparison::Equal, value, option),
                }))
            }
            Formula::Compare(comparison, a, b) => {
                let options = match &**a {
                    Formula::Field(id) => match &self.schema.field(id).unwrap().kind {
                        FieldType::Choice { options, .. } => Some(options),
                        _ => None,
                    },
                    _ => None,
                };
                let (a, b) = (eval(a), eval(b));
                // Options are ordered as the schema lists them.
                if let (Some(options), Plain::Ids(ids, false), Plain::Text(other)) = (options, &a, &b)
                    && !matches!(comparison, Comparison::Equal | Comparison::Different)
                {
                    let place = |id: &String| {
                        let at = options.iter().position(|option| option.id == *id);
                        (at.unwrap_or(usize::MAX), id.clone())
                    };
                    let order = ids.first().map(|id| place(id).cmp(&place(other)));
                    return Plain::Bool(order.is_some_and(|order| fits(*comparison, order)));
                }
                Plain::Bool(self.compare(*comparison, &a, &b))
            }
            Formula::Calculate(arithmetic, a, b) => {
                let (Plain::Number(a), Plain::Number(b)) = (eval(a), eval(b)) else {
                    return Plain::Nothing;
                };
                let result = match arithmetic {
                    Arithmetic::Add => a + b,
                    Arithmetic::Subtract => a - b,
                    Arithmetic::Multiply => a * b,
                    Arithmetic::Divide => a / b,
                };
                if result.is_finite() { Plain::Number(result) } else { Plain::Nothing }
            }
        }
    }

    fn compare(&self, comparison: Comparison, a: &Plain, b: &Plain) -> bool {
        match comparison {
            Comparison::Different => return !self.compare(Comparison::Equal, a, b),
            Comparison::Contains => {
                return match (a, b) {
                    (Plain::Text(a), Plain::Text(b)) => found_as(a).contains(&found_as(b)),
                    (Plain::Ids(ids, _), Plain::Text(id) | Plain::Record(Some(id))) => ids.contains(id),
                    (Plain::Ids(a, _), Plain::Ids(b, _)) => {
                        !b.is_empty() && b.iter().all(|id| a.contains(id))
                    }
                    _ => false,
                };
            }
            Comparison::StartsWith | Comparison::EndsWith => {
                let (Plain::Text(a), Plain::Text(b)) = (a, b) else {
                    return false;
                };
                let (a, b) = (found_as(a), found_as(b));
                return match comparison {
                    Comparison::StartsWith => a.starts_with(&b),
                    _ => a.ends_with(&b),
                };
            }
            _ => {}
        }
        let equal = comparison == Comparison::Equal;
        match (a, b) {
            (Plain::Number(a), Plain::Number(b)) => fits(comparison, a.partial_cmp(b).unwrap()),
            (Plain::Bool(a), Plain::Bool(b)) => equal && a == b,
            (Plain::Text(a), Plain::Text(b)) => equal && found_as(a) == found_as(b),
            (Plain::Ids(ids, _), Plain::Text(id) | Plain::Record(Some(id))) => {
                equal && ids.as_slice() == std::slice::from_ref(id)
            }
            (Plain::Ids(a, _), Plain::Ids(b, _)) => {
                equal && a.len() == b.len() && a.iter().all(|id| b.contains(id))
            }
            (Plain::Record(Some(a)), Plain::Record(Some(b))) => equal && a == b,
            // Nobody is nobody, not even the same nobody.
            (Plain::Record(None), _) | (_, Plain::Record(None)) => false,
            // A box that is not checked is empty.
            (Plain::Bool(done), Plain::Nothing) | (Plain::Nothing, Plain::Bool(done)) => equal && !done,
            (a, b) => equal && is_nothing(a) && is_nothing(b),
        }
    }

    /// The record above another one: the one it refers to, unless that is not there, or the two are in a circle and
    /// this one has the smallest id in it.
    pub fn above(&self, field: &str, id: &EntityId) -> Option<EntityId> {
        let referred = |id: &EntityId| match self.plain(&self.table[id], field) {
            Plain::Ids(ids, _) => ids.first().map(|id| EntityId(id.clone())).filter(|id| self.table.contains_key(id)),
            _ => None,
        };
        let mut way = vec![id.clone()];
        while let Some(next) = referred(way.last().unwrap()) {
            if next == *id && way.iter().min() == Some(id) {
                return None;
            }
            if way.contains(&next) {
                break;
            }
            way.push(next);
        }
        way.get(1).cloned()
    }

    pub fn view(&self, spec: &ViewSpec) -> Expected {
        let above = |id: &EntityId| self.above(spec.nest.as_ref()?, id);
        let is_match =
            |id: &EntityId| spec.filter.as_ref().is_none_or(|filter| self.accepts(filter, (id, &self.table[id])));
        // What is above a record that is shown is shown too.
        let mut ids: BTreeSet<EntityId> = BTreeSet::new();
        for id in self.table.keys().filter(|id| is_match(id)) {
            let mut next = Some(id.clone());
            while let Some(id) = next {
                next = above(&id);
                ids.insert(id);
            }
        }
        let mut records: Vec<Record<'_>> = self.table.iter().filter(|(id, _)| ids.contains(*id)).collect();
        records.sort_by(|a, b| {
            let mut keys: Vec<(&str, Order)> =
                spec.sort.iter().map(|sort| (sort.field.as_str(), sort.order)).collect();
            let ranked = |field: &&Field| field.kind == FieldType::Rank;
            if let (true, Some(rank)) = (keys.is_empty(), self.schema.fields().iter().find(ranked)) {
                keys.push((&rank.id, Order::Ascending));
            }
            keys.into_iter()
                .map(|(field, order)| {
                    self.which_first(field, &self.plain(a.1, field), &self.plain(b.1, field), order)
                })
                .find(|order| order.is_ne())
                .unwrap_or_else(|| a.0.cmp(b.0))
        });
        let known = records.iter().map(|(id, _)| (is_match(id), above(id))).collect();
        let forest = Forest { shown: records, known };
        self.divide(spec, 0, EntityValue::Null, &forest, &forest.below(None))
    }

    fn which_first(&self, field: &str, a: &Plain, b: &Plain, order: Order) -> Ordering {
        let kind = &self.schema.field(field).unwrap().kind;
        let options = match kind {
            FieldType::Choice { options, .. } => options.as_slice(),
            _ => &[],
        };
        let place = |id: &String| {
            let at = options.iter().position(|option| option.id == *id);
            (at.unwrap_or(usize::MAX), id.clone())
        };
        let smallest_first = match (a, b) {
            (a, b) if is_nothing(a) || is_nothing(b) => return is_nothing(a).cmp(&is_nothing(b)),
            (Plain::Number(a), Plain::Number(b)) => a.partial_cmp(b).unwrap(),
            (Plain::Bool(a), Plain::Bool(b)) => a.cmp(b),
            (Plain::Text(a), Plain::Text(b)) if *kind == FieldType::Rank => a.cmp(b),
            (Plain::Text(a), Plain::Text(b)) => {
                let options = CollationOptions::default().with_numeric(true);
                let key = |text| sort_key(&self.environment.locale, text, options);
                key(a).cmp(&key(b))
            }
            (Plain::Ids(a, _), Plain::Ids(b, _)) => {
                a.iter().map(place).collect::<Vec<_>>().cmp(&b.iter().map(place).collect())
            }
            (a, b) => panic!("{a:?} {b:?}"),
        };
        match order {
            Order::Ascending => smallest_first,
            Order::Descending => smallest_first.reverse(),
        }
    }

    fn divide(
        &self,
        spec: &ViewSpec,
        depth: usize,
        value: EntityValue,
        forest: &Forest<'_>,
        records: &[Record<'_>],
    ) -> Expected {
        let mut groups = Vec::new();
        if let Some(group) = spec.groups.get(depth)
            && (depth == 0 || !records.is_empty())
        {
            let kind = &self.schema.field(&group.field).unwrap().kind;
            let mut members: Vec<(Plain, Vec<Record<'_>>)> = Vec::new();
            if !group.hide_empty {
                match kind {
                    FieldType::Checkbox => {
                        members.extend([false, true].map(|done| (Plain::Bool(done), Vec::new())));
                    }
                    FieldType::Choice { options, .. } => members.extend(options.iter().map(|option| {
                        (Plain::Ids(vec![option.id.clone()], false), Vec::new())
                    })),
                    _ => members.extend(match group.by {
                        GroupBy::Ahead => vec![(Plain::Number(0.0), Vec::new()), (Plain::Number(1.0), Vec::new())],
                        GroupBy::Ago => vec![(Plain::Number(-1.0), Vec::new()), (Plain::Number(0.0), Vec::new())],
                        _ => Vec::new(),
                    }),
                }
            }
            for record in records {
                for key in self.keys(&group.field, group.by, record.1) {
                    match members.iter_mut().find(|(known, _)| *known == key) {
                        Some((_, records)) => records.push(*record),
                        None => members.push((key, vec![*record])),
                    }
                }
            }
            members.sort_by(|(a, _), (b, _)| {
                self.which_first(&group.field, a, b, group.order).then_with(|| {
                    // Texts a language does not tell apart.
                    let raw = match (a, b) {
                        (Plain::Text(a), Plain::Text(b)) => a.cmp(b),
                        _ => Ordering::Equal,
                    };
                    match group.order {
                        Order::Ascending => raw,
                        Order::Descending => raw.reverse(),
                    }
                })
            });
            groups = members
                .into_iter()
                .map(|(key, records)| {
                    let value = stored(kind, group.by, &key);
                    self.divide(spec, depth + 1, value, forest, &records)
                })
                .collect();
        }
        let innermost = depth == spec.groups.len();
        let all = forest.all(records);
        let records_shown = all.iter().filter(|_| innermost).map(|(id, _)| {
            let (is_match, above) = forest.known[forest.place(id)].clone();
            ((*id).clone(), is_match, above)
        });
        let counted: Vec<Record<'_>> = all.iter().filter(|(id, _)| forest.known[forest.place(id)].0).copied().collect();
        Expected {
            value,
            len: counted.len(),
            totals: spec
                .totals
                .iter()
                .map(|total| self.total(total.aggregate, total.field.as_deref(), &counted))
                .collect(),
            groups,
            records: records_shown.collect(),
        }
    }

    fn keys(&self, field: &str, by: GroupBy, record: &FieldMap) -> Vec<Plain> {
        let plain = self.plain(record, field);
        let time = self.schema.field(field).unwrap().kind == FieldType::DateTime;
        match plain {
            Plain::Ids(ids, _) if ids.is_empty() => vec![Plain::Nothing],
            Plain::Ids(ids, _) => ids.into_iter().map(|id| Plain::Ids(vec![id], false)).collect(),
            Plain::Text(text) if by == GroupBy::Initial => {
                let found = found_as(&text);
                let first = found.trim_start().chars().next().or_else(|| text.chars().next()).unwrap();
                vec![Plain::Text(first.to_uppercase().to_string())]
            }
            Plain::Number(number) => vec![Plain::Number(match by {
                GroupBy::Value | GroupBy::Initial => number,
                // Going there step by step would take years.
                GroupBy::Range { .. } if number.abs() > 1e6 => number,
                GroupBy::Range { start, size } => {
                    // In tenths, so that the starts are what people would write.
                    let tenths = |at: i32| start * 10.0 + f64::from(at) * (size * 10.0);
                    let starts = (-400..400).rev().map(|at| tenths(at) / 10.0 + 0.0);
                    starts.into_iter().find(|start| *start <= number).unwrap()
                }
                span => {
                    let day = if time { self.environment.day_of(number as i64) } else { number as i64 };
                    match span {
                        GroupBy::Ahead => from_today(day - self.environment.today()) as f64,
                        // The same seen from the other side.
                        GroupBy::Ago => 0.0 - from_today(self.environment.today() - day) as f64,
                        _ => self.first_day(span, day) as f64,
                    }
                }
            })],
            other => vec![other],
        }
    }

    /// Goes back day by day until one starts the span.
    fn first_day(&self, span: GroupBy, mut day: i64) -> i64 {
        loop {
            let date = CalendarDate::from_days_since_unix_epoch(day).unwrap();
            let first = match span {
                GroupBy::Day => true,
                GroupBy::Week => date.weekday() == self.environment.week_start,
                GroupBy::Month => date.day == 1,
                GroupBy::Quarter => date.day == 1 && [1, 4, 7, 10].contains(&date.month),
                _ => date.day == 1 && date.month == 1,
            };
            if first {
                return day;
            }
            day -= 1;
        }
    }

    fn total(
        &self,
        aggregate: Aggregate,
        field: Option<&str>,
        records: &[Record<'_>],
    ) -> Option<f64> {
        let Some(field) = field.filter(|_| aggregate != Aggregate::Count) else {
            return Some(records.len() as f64);
        };
        let values: Vec<Plain> =
            records.iter().map(|(_, record)| self.plain(record, field)).collect();
        let filled = values.iter().filter(|value| !is_nothing(value) && **value != Plain::Bool(false));
        let filled = filled.count() as f64;
        let numbers: Vec<f64> = values
            .iter()
            .filter_map(|value| match value {
                Plain::Number(number) => Some(*number),
                _ => None,
            })
            .collect();
        let some = |value: f64| (!numbers.is_empty()).then_some(value);
        match aggregate {
            Aggregate::Count => None,
            Aggregate::Filled => Some(filled),
            Aggregate::Empty => Some(records.len() as f64 - filled),
            Aggregate::Distinct => {
                let mut seen: Vec<Plain> = Vec::new();
                for value in values.into_iter().filter(|value| !is_nothing(value)) {
                    let each = match value {
                        Plain::Ids(ids, _) => ids.into_iter().map(|id| Plain::Record(Some(id))).collect(),
                        value => vec![value],
                    };
                    for value in each {
                        if !seen.contains(&value) {
                            seen.push(value);
                        }
                    }
                }
                Some(seen.len() as f64)
            }
            Aggregate::Sum => some(sum(&numbers)),
            Aggregate::Average => some(sum(&numbers) / numbers.len() as f64),
            Aggregate::Min => some(numbers.iter().copied().fold(f64::INFINITY, f64::min)),
            Aggregate::Max => some(numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        }
    }
}

/// What the numbers are together, rounded once at the end. This keeps what each addition loses, as `fsum` of Python does.
fn sum(numbers: &[f64]) -> f64 {
    let mut parts: Vec<f64> = Vec::new();
    for number in numbers {
        let mut rest = *number;
        let mut smaller = Vec::new();
        for part in parts {
            let (whole, lost) = add(rest, part);
            smaller.extend((lost != 0.0).then_some(lost));
            rest = whole;
        }
        smaller.push(rest);
        parts = smaller;
    }
    let mut parts = parts.into_iter().rev();
    let mut sum = parts.next().unwrap_or(0.0);
    while let Some(part) = parts.next() {
        let (whole, lost) = add(sum, part);
        sum = whole;
        if lost != 0.0 {
            // Exactly a half was rounded to the even number, but the next part says that it was more than that.
            let more = parts.next().is_some_and(|next| (next > 0.0) == (lost > 0.0));
            if more && add(sum, lost * 2.0).1 == 0.0 {
                sum += lost * 2.0;
            }
            break;
        }
    }
    sum
}

/// What two numbers are together, and what is lost by rounding it.
fn add(one: f64, other: f64) -> (f64, f64) {
    let (large, small) = if one.abs() < other.abs() { (other, one) } else { (one, other) };
    let whole = large + small;
    (whole, small - (whole - large))
}

fn fits(comparison: Comparison, order: Ordering) -> bool {
    match comparison {
        Comparison::Equal => order.is_eq(),
        Comparison::Below => order.is_lt(),
        Comparison::AtMost => order.is_le(),
        Comparison::Above => order.is_gt(),
        Comparison::AtLeast => order.is_ge(),
        _ => false,
    }
}

/// What a text is found by. One that only has accents is found by those.
fn found_as(text: &str) -> String {
    let folded = fold(text);
    if folded.is_empty() { text.to_owned() } else { folded }
}

/// Where the group begins that is this many days ahead.
const fn from_today(days: i64) -> i64 {
    match days {
        ..=-1 => -1,
        0 => 0,
        1 => 1,
        2..=7 => 2,
        8..=30 => 8,
        31.. => 31,
    }
}

fn is_nothing(value: &Plain) -> bool {
    match value {
        Plain::Nothing | Plain::Record(None) => true,
        Plain::Ids(ids, _) => ids.is_empty(),
        Plain::Bool(_) | Plain::Number(_) | Plain::Text(_) | Plain::Record(Some(_)) => false,
    }
}

fn stored(kind: &FieldType, by: GroupBy, key: &Plain) -> EntityValue {
    match (kind, key) {
        (_, Plain::Bool(done)) => EntityValue::Bool(*done),
        (FieldType::Number, Plain::Number(number)) => EntityValue::Float(*number),
        (_, Plain::Number(number)) if matches!(by, GroupBy::Range { .. }) => {
            EntityValue::Float(*number)
        }
        (_, Plain::Number(number)) => EntityValue::Int(*number as i64),
        (_, Plain::Text(text)) => EntityValue::Text(text.clone()),
        (FieldType::Reference { .. }, Plain::Ids(ids, _)) => {
            EntityValue::Ref(EntityId::from(ids[0].as_str()))
        }
        (_, Plain::Ids(ids, _)) => EntityValue::Text(ids[0].clone()),
        _ => EntityValue::Null,
    }
}

impl Expected {
    /// Compares every group, record and total.
    pub fn check(&self, view: ViewRef<'_>, shown: GroupRef<'_>, context: &dyn Fn() -> String) {
        assert_eq!(shown.value(), self.value, "{}", context());
        assert_eq!(shown.len(), self.len, "{}", context());
        let known = |id: &EntityId| (id.clone(), view.is_match(id), view.above(id).cloned());
        let records: Vec<_> = shown.records().map(known).collect();
        assert_eq!(records, self.records, "{}", context());
        for (at, (record, ..)) in self.records.iter().enumerate() {
            assert_eq!(shown.record(at), Some(record));
            assert_eq!(shown.position(record), Some(at), "{}", context());
        }
        for (at, total) in self.totals.iter().enumerate() {
            assert_eq!(shown.total(at), *total, "total {at}: {}", context());
        }
        let values: Vec<_> = shown.groups().map(|group| group.value()).collect();
        let expected: Vec<_> = self.groups.iter().map(|group| group.value.clone()).collect();
        assert_eq!(values, expected, "{}", context());
        for (expected, group) in self.groups.iter().zip(shown.groups()) {
            let found = shown.group(&expected.value).map(|group| group.len());
            assert_eq!(found, Some(expected.len), "{}", context());
            expected.check(view, group, context);
        }
    }

    /// Paths of all innermost groups.
    pub fn paths(&self, depth: usize) -> Vec<Vec<EntityValue>> {
        if depth == 0 {
            return vec![Vec::new()];
        }
        let mut paths = Vec::new();
        for group in &self.groups {
            for mut path in group.paths(depth - 1) {
                path.insert(0, group.value.clone());
                paths.push(path);
            }
        }
        paths
    }
}
