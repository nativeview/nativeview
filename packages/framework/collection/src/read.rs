//! What an open view shows: [`ViewRef`] and [`GroupRef`].

use std::fmt;

use nativeview_query::{EntityId, EntityValue};

use crate::collection::Collection;
use crate::live::LiveView;
use crate::live::level::Key;
use crate::live::nest::Nest;
use crate::live::tree::Branch;
use crate::view::ViewSpec;

/// What an open view shows right now.
#[derive(Clone, Copy)]
pub struct ViewRef<'a> {
    pub(crate) collection: &'a Collection,
    pub(crate) view: &'a LiveView,
}

/// The records of one group, or all of a view.
#[derive(Clone, Copy)]
pub struct GroupRef<'a> {
    shown: ViewRef<'a>,
    node: &'a Branch,
    depth: usize,
}

impl fmt::Debug for ViewRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.root().fmt(f)
    }
}

impl fmt::Debug for GroupRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Group");
        out.field("value", &self.value()).field("len", &self.len());
        if self.is_innermost() {
            out.field("records", &self.records().collect::<Vec<_>>());
        } else {
            out.field("groups", &self.groups().collect::<Vec<_>>());
        }
        out.finish()
    }
}

impl<'a> ViewRef<'a> {
    pub(crate) const fn new(collection: &'a Collection, view: &'a LiveView) -> Self {
        Self { collection, view }
    }

    /// What was asked for.
    #[must_use]
    pub const fn spec(&self) -> &'a ViewSpec {
        &self.view.spec
    }

    /// A number that is different whenever the view shows other records or puts them elsewhere, or the values it is
    /// computed from changed. It stays the same if [`Collection::arrange`] is enough.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.view.revision
    }

    /// Whether the order of the records is one people set by hand, so that a drop can change it.
    #[must_use]
    pub const fn is_ordered_by_hand(&self) -> bool {
        self.view.rank.is_some()
    }

    /// The record that a record stands below, if there is one, see [`ViewSpec::nest`].
    #[must_use]
    pub fn above(&self, record: &EntityId) -> Option<&'a EntityId> {
        let row = *self.collection.rows.get(record)?;
        Some(id_of(&self.collection.ids, self.above_row(row)?))
    }

    pub(crate) fn above_row(&self, row: u32) -> Option<u32> {
        self.nest()?.above(row)
    }

    /// Whether the filter lets a record in. One that it leaves out can be shown because of what is below it. It counts
    /// nowhere then.
    #[must_use]
    pub fn is_match(&self, record: &EntityId) -> bool {
        self.collection.rows.get(record).is_some_and(|row| match self.nest() {
            Some(nest) => nest.is_match(*row),
            None => self.view.lets_in(self.collection.rows(), *row),
        })
    }

    pub(crate) fn nest(&self) -> Option<&'a Nest> {
        self.view.nest.as_deref()
    }

    /// Everything the view shows.
    #[must_use]
    pub const fn root(&self) -> GroupRef<'a> {
        GroupRef {
            shown: *self,
            node: &self.view.root,
            depth: 0,
        }
    }

    /// The group at the end of a path of values, one for each division.
    #[must_use]
    pub fn group(&self, path: &[EntityValue]) -> Option<GroupRef<'a>> {
        path.iter().try_fold(self.root(), |group, value| group.group(value))
    }
}

impl<'a> GroupRef<'a> {
    /// What the records have in common: `Null` if they have no value, and for the root.
    ///
    /// Numbers in ranges are known by the first number of the range, dates in spans by the first day of the span,
    /// and dates around today by how many days from today the group begins, see [`Near`](crate::Near).
    #[must_use]
    pub fn value(&self) -> EntityValue {
        let (shape, collection) = (&self.shown.view.shape, self.shown.collection);
        let level = self.depth.checked_sub(1).and_then(|depth| shape.levels.get(depth));
        let named = level.and_then(|level| {
            let kind = &collection.schema.fields()[level.field].kind;
            let column = collection.columns.get(level.field)?;
            Some(level.value(&self.node.key, kind, column))
        });
        named.unwrap_or(EntityValue::Null)
    }

    /// How many records there are. One that is in several groups counts once in what contains them. One that is only
    /// shown because of what is below it does not count.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.node.records as usize
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.node.records == 0
    }

    /// Whether this group is not divided further, so that it has [`records`](Self::records).
    #[must_use]
    pub fn is_innermost(&self) -> bool {
        self.depth == self.shown.view.shape.levels.len()
    }

    /// The groups inside this one, in order.
    pub fn groups(&self) -> impl DoubleEndedIterator<Item = GroupRef<'a>> + ExactSizeIterator + use<'a> {
        let (shown, depth) = (self.shown, self.depth + 1);
        let groups = self.node.groups.iter();
        groups.map(move |node| GroupRef { shown, node, depth })
    }

    /// The group at this place among the [`groups`](Self::groups) inside this one.
    #[must_use]
    pub fn group_at(&self, at: usize) -> Option<GroupRef<'a>> {
        let node = self.node.groups.get(at)?;
        Some(GroupRef {
            shown: self.shown,
            node,
            depth: self.depth + 1,
        })
    }

    /// The group inside this one that has this value.
    #[must_use]
    pub fn group(&self, value: &EntityValue) -> Option<GroupRef<'a>> {
        let key = self.key(value)?;
        let rows = self.shown.collection.rows();
        let at = self.shown.view.shape.find(self.node, self.depth, &key, rows).ok()?;
        Some(GroupRef {
            shown: self.shown,
            node: &self.node.groups[at],
            depth: self.depth + 1,
        })
    }

    /// The key of `value` among the groups inside this one.
    fn key(&self, value: &EntityValue) -> Option<Key> {
        let level = self.shown.view.shape.levels.get(self.depth)?;
        let collection = self.shown.collection;
        let kind = &collection.schema.fields()[level.field].kind;
        level.key(value, kind, collection.columns.get(level.field)?)
    }

    /// The records that an innermost group shows, in order: each is followed by those below it. A group that is divided
    /// further has none of its own.
    pub fn records(
        &self,
    ) -> impl DoubleEndedIterator<Item = &'a EntityId> + ExactSizeIterator + use<'a> {
        let ids = &self.shown.collection.ids;
        self.node.rows.iter().map(move |row| id_of(ids, *row))
    }

    /// The record at this place of an innermost group.
    #[must_use]
    pub fn record(&self, at: usize) -> Option<&'a EntityId> {
        let row = self.node.rows.get(at)?;
        Some(id_of(&self.shown.collection.ids, *row))
    }

    /// The place of a record in an innermost group.
    #[must_use]
    pub fn position(&self, record: &EntityId) -> Option<usize> {
        let row = *self.shown.collection.rows.get(record)?;
        let (shape, rows) = (&self.shown.view.shape, self.shown.collection.rows());
        let nest = self.shown.nest();
        let at = self.node.rows.partition_point(|other| shape.compare(rows, nest, *other, row).is_lt());
        (self.node.rows.get(at) == Some(&row)).then_some(at)
    }

    /// The total at this place of [`ViewSpec::totals`]. Dates count as days or milliseconds since 1970.
    ///
    /// `None` if no record has a value, or the view asks for no such total.
    #[must_use]
    pub fn total(&self, at: usize) -> Option<f64> {
        self.node.tallies.get(at)?.value(self.node.records)
    }

    pub(crate) fn rows(&self) -> &'a [u32] {
        &self.node.rows
    }
}

pub(crate) fn id_of(ids: &[Option<EntityId>], row: u32) -> &EntityId {
    const NONE: &EntityId = &EntityId(String::new());
    // Rows of a view always have a record.
    ids[row as usize].as_ref().unwrap_or(NONE)
}
