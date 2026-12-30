//! How people look at a collection, as data: [`ViewSpec`] and the record it is stored in, [`View`].

use std::collections::BTreeMap;

use nativeview_query::{
    Entity, EntityId, EntityRecord, EntityValue, FieldMap, FieldPatch, apply_field_patch,
};

use crate::formula::Formula;

/// Which records a view shows, in which order, divided how, and with which totals.
///
/// Changing how a view looks is changing this value. The records stay as they are.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewSpec {
    /// Records it is true for are shown. Without one, all are.
    pub filter: Option<Formula>,
    /// The first counts most. Without any, the order people set by hand holds, if the schema has a
    /// [`Rank`](crate::FieldType::Rank) field, and else the order of the ids.
    pub sort: Vec<Sort>,
    /// Id of a field that refers to a record of the same table, as a task to the one it is part of. Records then stand
    /// below the one they refer to, and in its group.
    ///
    /// A record that refers to none, or to one that is gone, stands at the top. If records refer to each other in a
    /// circle, the one with the smallest id stands at the top. If the filter leaves out a record but not one below it,
    /// both are shown: only the one the filter lets in counts, see [`ViewRef::is_match`](crate::ViewRef::is_match).
    pub nest: Option<String>,
    /// The first divides the records, the next divides each group again.
    pub groups: Vec<Group>,
    /// What every group and the whole view add up to.
    pub totals: Vec<Total>,
    /// Ids of the fields people see, in order.
    pub fields: Vec<String>,
    /// How the result is drawn.
    pub layout: Layout,
}

impl ViewSpec {
    /// Records that the filter mentions have other ids now, see [`Formula::rename`].
    pub fn rename(&mut self, id: &impl Fn(&EntityId) -> Option<EntityId>) -> bool {
        self.filter.as_mut().is_some_and(|filter| filter.rename(id))
    }
}

/// One key of the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    /// Id of the field.
    pub field: String,
    /// Records without a value come last either way.
    pub order: Order,
}

/// Which way an order runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// Smallest first.
    #[default]
    Ascending,
    /// Largest first.
    Descending,
}

/// One division of the records into groups.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// Id of the field.
    pub field: String,
    /// What counts as the same value.
    pub by: GroupBy,
    /// Order of the groups. The group of records without a value comes last either way.
    pub order: Order,
    /// Leaves out groups no record is in. Without it, every option of a choice has its group, so that people can
    /// drop the first record into it. So do today and the day next to it with [`GroupBy::Ahead`] and [`GroupBy::Ago`].
    pub hide_empty: bool,
}

/// What counts as the same value when records are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum GroupBy {
    /// The value itself.
    #[default]
    Value,
    /// The day of a date.
    Day,
    /// The week of a date, from the first day of the week in the [`Environment`](crate::Environment).
    Week,
    /// The month of a date.
    Month,
    /// The quarter of a date.
    Quarter,
    /// The year of a date.
    Year,
    /// How far ahead a date is: today, tomorrow, the next 7 days, the next 30, and later. What is before today is one
    /// group. [`Near`](crate::Near) says which is which.
    Ahead,
    /// How long ago a date was: today, yesterday, the last 7 days, the last 30, and earlier. What is after today is one
    /// group.
    Ago,
    /// Ranges of a number: `start..start + size`, and so on in both directions. They are decimal: with a size of
    /// 0.01, 0.35 is the first number of its range.
    Range {
        /// Where one of the ranges starts.
        start: f64,
        /// How far it goes. Above zero.
        size: f64,
    },
    /// The first letter of a text.
    Initial,
}

/// One number under a group and under the whole view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Total {
    /// Id of the field. [`Aggregate::Count`] has none: it counts records, whatever is in them.
    pub field: Option<String>,
    /// What to make of its values.
    pub aggregate: Aggregate,
}

/// What a [`Total`] makes of the values of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    /// How many records there are.
    Count,
    /// How many have a value. For a checkbox, how many are checked.
    Filled,
    /// How many have no value.
    Empty,
    /// How many different values there are.
    Distinct,
    /// The sum of a number, exact and independent of the order of the records.
    Sum,
    /// The average of a number, over the records that have one.
    Average,
    /// The smallest number or the earliest date.
    Min,
    /// The largest number or the latest date.
    Max,
}

/// How a view is drawn. A layout is any name an app has a view for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    /// Name of the layout: `table`, `board`, `calendar`, or one of the app.
    pub kind: String,
    /// Which field plays which part, as `start` and `end` in a calendar or `cover` in a gallery.
    pub roles: BTreeMap<String, String>,
    /// Settings only this layout knows, as the widths of the columns of a table.
    pub options: FieldMap,
}

/// A view people saved, as a record. It is synced, undone and shared as any other.
///
/// What one person changes for themselves is a [`FieldPatch`] on this record, see [`View::with_changes`].
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// Id of the record.
    pub id: EntityId,
    /// Table of the collection it shows.
    pub collection: String,
    /// What people call it.
    pub name: String,
    /// What it shows.
    pub spec: ViewSpec,
}

impl Sort {
    /// Smallest first.
    pub fn ascending(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            order: Order::Ascending,
        }
    }

    /// Largest first.
    pub fn descending(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            order: Order::Descending,
        }
    }
}

impl Group {
    /// A group for every value of `field`.
    pub fn new(field: impl Into<String>) -> Self {
        Self::by(field, GroupBy::Value)
    }

    /// Groups of `field` divided by `by`.
    pub fn by(field: impl Into<String>, by: GroupBy) -> Self {
        Self {
            field: field.into(),
            by,
            order: Order::Ascending,
            hide_empty: false,
        }
    }
}

impl Total {
    /// How many records there are.
    #[must_use]
    pub const fn count() -> Self {
        Self {
            field: None,
            aggregate: Aggregate::Count,
        }
    }

    /// `aggregate` over the values of `field`.
    pub fn of(aggregate: Aggregate, field: impl Into<String>) -> Self {
        Self {
            field: Some(field.into()),
            aggregate,
        }
    }
}

impl View {
    /// The view with the changes one person made to it for themselves.
    ///
    /// `None` if the changes do not describe a view.
    #[must_use]
    pub fn with_changes(&self, changes: &FieldPatch) -> Option<Self> {
        let mut fields = self.to_fields();
        apply_field_patch(&mut fields, changes);
        Self::from_fields(&self.id, &fields)
    }
}

impl Entity for View {
    const TABLE: &'static str = "nv.views";

    fn entity_id(&self) -> EntityId {
        self.id.clone()
    }
}

impl EntityRecord for View {
    fn to_fields(&self) -> FieldMap {
        let text = |text: &str| EntityValue::Text(text.to_owned());
        let mut fields = self.spec.to_fields();
        fields.insert("collection".into(), text(&self.collection));
        fields.insert("name".into(), text(&self.name));
        fields
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        Some(Self {
            id: id.clone(),
            collection: fields.get("collection")?.as_str()?.to_owned(),
            name: fields.get("name")?.as_str()?.to_owned(),
            spec: ViewSpec::from_fields(fields)?,
        })
    }
}
