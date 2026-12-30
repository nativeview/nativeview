//! How people add and delete records of a [`UseTable`].

use nativeview_collection::{CellAt, FieldType, Place, Shown, ViewRef};
use nativeview_query::{EntityId, EntityValue, FieldMap, MutationKind};

use super::{Problem, Reveal, UseTable};

impl UseTable {
    /// The value of the group for records without one. A box that nobody checked is not checked.
    fn nothing(self, field: &str) -> EntityValue {
        if self.kind(field) == Some(FieldType::Checkbox) { EntityValue::Bool(false) } else { EntityValue::Null }
    }

    /// The group that a new record comes to if people add one to this group: the group itself, or the first of those in it
    /// that take one. `None` if no value says that a record is in there, as with "next 7 days".
    fn group_in(self, view: ViewRef<'_>, group: &[EntityValue]) -> Option<Vec<EntityValue>> {
        let Some(next) = view.spec().groups.get(group.len()) else {
            let place = Place { group, ..Place::default() };
            return self.view.fields_at(place, 0).is_ok().then(|| group.to_vec());
        };
        let inner = view.group(group).into_iter().flat_map(|group| group.groups().map(|inner| inner.value()).collect::<Vec<_>>());
        // If there is none at all, the record makes the one for those without a value.
        inner.chain([self.nothing(&next.field)]).find_map(|value| self.group_in(view, &[group, &[value]].concat()))
    }

    /// The group that a new record comes to: the one around a line, or without a line the first there is. If that takes
    /// none, it is the closest one that does.
    pub(super) fn group_near(self, Shown { view, outline, .. }: Shown<'_>, line: Option<usize>) -> Vec<EntityValue> {
        let path = line.map(|line| outline.path(view, line)).unwrap_or_default();
        (0..=path.len()).rev().find_map(|depth| self.group_in(view, &path[..depth])).unwrap_or(path)
    }

    /// Whether people can add a record to a group, or to one that is in it. They cannot if no value says that a record is
    /// in there, as with "next 7 days". The caller runs again when that changes.
    #[must_use]
    pub fn can_add_to(self, group: &[EntityValue]) -> bool {
        self.rules(|rules| rules.add) && self.read(|shown| self.group_in(shown.view, group).is_some()) == Some(true)
    }

    /// Opens a group and those it is in.
    pub(super) fn open_down(self, group: &[EntityValue]) {
        for depth in 1..=group.len() {
            self.set_open(&group[..depth], true);
        }
    }

    /// Adds a record where people are: to the group around a line, or without one to the first group there is. If that takes
    /// none, it is the closest one that does. Starts to edit its first cell.
    pub fn add_near(self, line: Option<usize>) -> Option<EntityId> {
        self.add_record(&self.now(|_, shown| self.group_near(shown, line))?)
    }

    /// Adds a record to a group, or to the first one that is in it, and starts to edit its first cell. An empty path is the
    /// whole table. See [`can_add_to`](Self::can_add_to).
    pub fn add_record(self, group: &[EntityValue]) -> Option<EntityId> {
        let inner = self.now(|_, shown| self.group_in(shown.view, group)).flatten();
        self.add(Place { group: inner.as_deref().unwrap_or(group), ..Place::default() })
    }

    pub(super) fn add(self, to: Place<'_>) -> Option<EntityId> {
        self.leave();
        if !self.state.with(|state| state.rules.add) {
            return None;
        }
        let (new, others) = match self.view.fields_at(to, 1) {
            Ok(made) => made,
            Err(error) => {
                self.report(Some(error.into()));
                return None;
            }
        };
        let record = self.collection().store().new_temp_id();
        let fields: FieldMap = new.into_iter().next().unwrap_or_default();
        let others = others.into_iter().map(|(record, patch)| (record, MutationKind::Patch { patch }));
        let new = [(record.clone(), MutationKind::Insert { fields })];
        if let Err(error) = self.collection().step(new.into_iter().chain(others)) {
            self.report(Some(error.into()));
            return None;
        }
        self.report(None);
        self.open_down(to.group);
        to.below.into_iter().for_each(|above| self.open_down_to(above));
        let is_there = self.go(Reveal::Cursor, |selection, shown| {
            // If what it is below is in several groups, people mean the one they are in.
            let near = selection.cursor().filter(|_| to.below.is_some()).map_or(usize::MAX, |cursor| cursor.record);
            let at = shown.outline.find(shown.view, &record, near);
            selection.select(shown, CellAt { record: at?, field: 0 });
            Some(())
        });
        if is_there.flatten().is_some() {
            self.edit(None);
        } else {
            self.report(Some(Problem::NotShown));
        }
        Some(record)
    }

    /// Deletes the selected records and everything below them, also what is closed or what the filter leaves out, see
    /// [`UseView::with_below`](crate::UseView::with_below). One undo brings all of it back.
    pub fn delete(self) -> bool {
        self.cancel();
        let (records, _) = self.cells();
        if records.is_empty() {
            return false;
        }
        let is_done = self.delete_all(&records);
        if is_done {
            self.go(Reveal::Cursor, |selection, _| selection.collapse());
        }
        is_done
    }

    /// Deletes a record and everything below it, whether it is selected or not. This is what a button in its line does.
    /// The selection stays where it is, unless it is on one of these records.
    pub fn delete_record(self, record: &EntityId) -> bool {
        self.leave();
        self.delete_all(&[self.collection().known_as(record)])
    }

    fn delete_all(self, records: &[EntityId]) -> bool {
        if !self.state.with(|state| state.rules.delete) {
            return false;
        }
        let deleted = self.collection().delete(self.view.with_below(records));
        self.report(deleted.as_ref().err().cloned().map(Problem::from));
        self.refresh();
        deleted.is_ok()
    }
}
