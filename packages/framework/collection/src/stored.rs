//! [`ViewSpec`] and [`Formula`] as [`EntityValue`], so that a view is a record like any other.
//!
//! A formula is a list that starts with its operator, as in Lisp:
//! `["and", [">", ["field", "amount"], 2500], ["=", ["field", "owner"], ["me"]]]`.

use nativeview_query::{EntityValue, FieldMap};

use crate::formula::{Arithmetic, Comparison, Formula, MAX_DEPTH};
use crate::view::{Aggregate, Group, GroupBy, Layout, Order, Sort, Total, ViewSpec};

/// Pairs of a name and what it stands for, read in both directions.
type Names<T> = &'static [(&'static str, T)];

const COMPARISONS: Names<Comparison> = &[
    ("=", Comparison::Equal),
    ("!=", Comparison::Different),
    ("<", Comparison::Below),
    ("<=", Comparison::AtMost),
    (">", Comparison::Above),
    (">=", Comparison::AtLeast),
    ("contains", Comparison::Contains),
    ("starts_with", Comparison::StartsWith),
    ("ends_with", Comparison::EndsWith),
];

const ARITHMETIC: Names<Arithmetic> = &[
    ("+", Arithmetic::Add),
    ("-", Arithmetic::Subtract),
    ("*", Arithmetic::Multiply),
    ("/", Arithmetic::Divide),
];

const AGGREGATES: Names<Aggregate> = &[
    ("count", Aggregate::Count),
    ("filled", Aggregate::Filled),
    ("empty", Aggregate::Empty),
    ("distinct", Aggregate::Distinct),
    ("sum", Aggregate::Sum),
    ("average", Aggregate::Average),
    ("min", Aggregate::Min),
    ("max", Aggregate::Max),
];

const ORDERS: Names<Order> = &[
    ("ascending", Order::Ascending),
    ("descending", Order::Descending),
];

/// All but [`GroupBy::Range`], which has numbers of its own.
const GROUPINGS: Names<GroupBy> = &[
    ("value", GroupBy::Value),
    ("day", GroupBy::Day),
    ("week", GroupBy::Week),
    ("month", GroupBy::Month),
    ("quarter", GroupBy::Quarter),
    ("year", GroupBy::Year),
    ("ahead", GroupBy::Ahead),
    ("ago", GroupBy::Ago),
    ("initial", GroupBy::Initial),
];

fn name_of<T: PartialEq>(names: Names<T>, value: &T) -> EntityValue {
    let name = names.iter().find(|(_, named)| named == value);
    name.map_or("", |(name, _)| name).into()
}

fn named<T: Copy>(names: Names<T>, name: &str) -> Option<T> {
    names.iter().find(|(known, _)| *known == name).map(|(_, value)| *value)
}

fn list(value: &EntityValue) -> Option<&[EntityValue]> {
    match value {
        EntityValue::List(items) => Some(items),
        _ => None,
    }
}

fn map(value: &EntityValue) -> Option<&FieldMap> {
    match value {
        EntityValue::Map(map) => Some(map),
        _ => None,
    }
}

const fn number(value: &EntityValue) -> Option<f64> {
    match value {
        EntityValue::Float(value) => Some(*value),
        EntityValue::Int(value) => Some(*value as f64),
        _ => None,
    }
}

fn all<T>(value: Option<&EntityValue>, read: impl Fn(&EntityValue) -> Option<T>) -> Option<Vec<T>> {
    match value {
        None | Some(EntityValue::Null) => Some(Vec::new()),
        Some(value) => list(value)?.iter().map(read).collect(),
    }
}

fn record<const N: usize>(fields: [(&str, EntityValue); N]) -> EntityValue {
    EntityValue::Map(fields.into_iter().map(|(name, value)| (name.to_owned(), value)).collect())
}

impl ViewSpec {
    /// The view as fields of a record. Every setting is a field, so two people can change two of them at once.
    #[must_use]
    pub fn to_fields(&self) -> FieldMap {
        let filter = self.filter.as_ref().map_or(EntityValue::Null, Formula::to_value);
        let many = |values: Vec<EntityValue>| EntityValue::List(values);
        FieldMap::from([
            ("filter".to_owned(), filter),
            ("sort".to_owned(), many(self.sort.iter().map(Sort::to_value).collect())),
            ("nest".to_owned(), self.nest.as_deref().map_or(EntityValue::Null, EntityValue::from)),
            ("groups".to_owned(), many(self.groups.iter().map(Group::to_value).collect())),
            ("totals".to_owned(), many(self.totals.iter().map(Total::to_value).collect())),
            ("fields".to_owned(), many(self.fields.iter().map(|id| EntityValue::from(id.as_str())).collect())),
            ("layout".to_owned(), self.layout.to_value()),
        ])
    }

    /// Reads what [`Self::to_fields`] wrote. Settings that are missing are left at their default.
    ///
    /// `None` if one of them is not a setting this version knows. Showing another selection of records than the one
    /// that was saved would be worse than showing none.
    #[must_use]
    pub fn from_fields(fields: &FieldMap) -> Option<Self> {
        Some(Self {
            filter: match fields.get("filter") {
                None | Some(EntityValue::Null) => None,
                Some(filter) => Some(Formula::from_value(filter)?),
            },
            sort: all(fields.get("sort"), Sort::from_value)?,
            nest: match fields.get("nest") {
                None | Some(EntityValue::Null) => None,
                Some(field) => Some(field.as_str()?.to_owned()),
            },
            groups: all(fields.get("groups"), Group::from_value)?,
            totals: all(fields.get("totals"), Total::from_value)?,
            fields: all(fields.get("fields"), |field| field.as_str().map(str::to_owned))?,
            layout: match fields.get("layout") {
                None | Some(EntityValue::Null) => Layout::default(),
                Some(layout) => Layout::from_value(layout)?,
            },
        })
    }
}

impl Sort {
    fn to_value(&self) -> EntityValue {
        record([
            ("field", self.field.as_str().into()),
            ("order", name_of(ORDERS, &self.order)),
        ])
    }

    fn from_value(value: &EntityValue) -> Option<Self> {
        let fields = map(value)?;
        Some(Self {
            field: fields.get("field")?.as_str()?.to_owned(),
            order: named(ORDERS, fields.get("order")?.as_str()?)?,
        })
    }
}

impl Group {
    fn to_value(&self) -> EntityValue {
        let by = match self.by {
            GroupBy::Range { start, size } => record([
                ("start", EntityValue::Float(start)),
                ("size", EntityValue::Float(size)),
            ]),
            by => name_of(GROUPINGS, &by),
        };
        record([
            ("field", self.field.as_str().into()),
            ("by", by),
            ("order", name_of(ORDERS, &self.order)),
            ("hide_empty", EntityValue::Bool(self.hide_empty)),
        ])
    }

    fn from_value(value: &EntityValue) -> Option<Self> {
        let fields = map(value)?;
        let by = fields.get("by")?;
        Some(Self {
            field: fields.get("field")?.as_str()?.to_owned(),
            by: match map(by) {
                Some(range) => GroupBy::Range {
                    start: number(range.get("start")?)?,
                    size: number(range.get("size")?)?,
                },
                None => named(GROUPINGS, by.as_str()?)?,
            },
            order: named(ORDERS, fields.get("order")?.as_str()?)?,
            hide_empty: fields.get("hide_empty")?.as_bool()?,
        })
    }
}

impl Total {
    fn to_value(&self) -> EntityValue {
        record([
            ("field", self.field.as_deref().map_or(EntityValue::Null, EntityValue::from)),
            ("aggregate", name_of(AGGREGATES, &self.aggregate)),
        ])
    }

    fn from_value(value: &EntityValue) -> Option<Self> {
        let fields = map(value)?;
        Some(Self {
            field: match fields.get("field")? {
                EntityValue::Null => None,
                field => Some(field.as_str()?.to_owned()),
            },
            aggregate: named(AGGREGATES, fields.get("aggregate")?.as_str()?)?,
        })
    }
}

impl Layout {
    fn to_value(&self) -> EntityValue {
        let roles = self.roles.iter().map(|(role, field)| (role.clone(), field.as_str().into()));
        record([
            ("kind", self.kind.as_str().into()),
            ("roles", EntityValue::Map(roles.collect())),
            ("options", EntityValue::Map(self.options.clone())),
        ])
    }

    fn from_value(value: &EntityValue) -> Option<Self> {
        let fields = map(value)?;
        let role = |(role, field): (&String, &EntityValue)| Some((role.clone(), field.as_str()?.to_owned()));
        Some(Self {
            kind: fields.get("kind")?.as_str()?.to_owned(),
            roles: map(fields.get("roles")?)?.iter().map(role).collect::<Option<_>>()?,
            options: map(fields.get("options")?)?.clone(),
        })
    }
}

impl Formula {
    /// The formula as a value that can be stored in a record.
    #[must_use]
    pub fn to_value(&self) -> EntityValue {
        let call = |operator: &str, arguments: &mut dyn Iterator<Item = EntityValue>| {
            EntityValue::List(std::iter::once(EntityValue::from(operator)).chain(arguments).collect())
        };
        let mut none = std::iter::empty();
        match self {
            Self::Value(EntityValue::List(items)) => call("list", &mut items.iter().cloned()),
            Self::Value(value) => value.clone(),
            Self::Field(id) => call("field", &mut std::iter::once(EntityValue::from(id.as_str()))),
            Self::Id => call("id", &mut none),
            Self::Now => call("now", &mut none),
            Self::Today => call("today", &mut none),
            Self::Me => call("me", &mut none),
            Self::DayOf(time) => call("day", &mut std::iter::once(time.to_value())),
            Self::Not(test) => call("not", &mut std::iter::once(test.to_value())),
            Self::All(tests) => call("and", &mut tests.iter().map(Self::to_value)),
            Self::Any(tests) => call("or", &mut tests.iter().map(Self::to_value)),
            Self::Empty(value) => call("empty", &mut std::iter::once(value.to_value())),
            Self::OneOf(value, options) => call(
                "in",
                &mut std::iter::once(&**value).chain(options).map(Self::to_value),
            ),
            Self::Compare(comparison, a, b) => EntityValue::List(vec![
                name_of(COMPARISONS, comparison),
                a.to_value(),
                b.to_value(),
            ]),
            Self::Calculate(arithmetic, a, b) => EntityValue::List(vec![
                name_of(ARITHMETIC, arithmetic),
                a.to_value(),
                b.to_value(),
            ]),
        }
    }

    /// Reads what [`Self::to_value`] wrote. `None` if it is not a formula, or nested too deeply.
    #[must_use]
    pub fn from_value(value: &EntityValue) -> Option<Self> {
        Self::read(value, MAX_DEPTH)
    }

    fn read(value: &EntityValue, depth: usize) -> Option<Self> {
        let depth = depth.checked_sub(1)?;
        let Some(call) = list(value) else {
            let literal = !matches!(value, EntityValue::Bytes(_) | EntityValue::Map(_));
            return literal.then(|| Self::Value(value.clone()));
        };
        let (operator, arguments) = call.split_first()?;
        let operator = operator.as_str()?;
        let read = |value: &EntityValue| Self::read(value, depth);
        let boxed = |value: &EntityValue| read(value).map(Box::new);
        Some(match (operator, arguments) {
            ("list", items) => Self::Value(EntityValue::List(items.to_vec())),
            ("field", [id]) => Self::Field(id.as_str()?.to_owned()),
            ("id", []) => Self::Id,
            ("now", []) => Self::Now,
            ("today", []) => Self::Today,
            ("me", []) => Self::Me,
            ("day", [time]) => Self::DayOf(boxed(time)?),
            ("not", [test]) => Self::Not(boxed(test)?),
            ("and", tests) => Self::All(tests.iter().map(read).collect::<Option<_>>()?),
            ("or", tests) => Self::Any(tests.iter().map(read).collect::<Option<_>>()?),
            ("empty", [value]) => Self::Empty(boxed(value)?),
            ("in", [value, options @ ..]) => {
                Self::OneOf(boxed(value)?, options.iter().map(read).collect::<Option<_>>()?)
            }
            (operator, [a, b]) => match named(COMPARISONS, operator) {
                Some(comparison) => Self::Compare(comparison, boxed(a)?, boxed(b)?),
                None => Self::Calculate(named(ARITHMETIC, operator)?, boxed(a)?, boxed(b)?),
            },
            _ => return None,
        })
    }
}
