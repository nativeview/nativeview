//! How people copy and paste cells of a [`UseTable`].

use std::collections::HashMap;

use nativeview_collection::{Block, CellAt, Cells, Edit, Place, Records};
use nativeview_query::{EntityId, EntityValue, FieldMap, MutationKind, TableWatch, apply_field_patch};
use nativeview_reactive::untrack;

use super::edit::ids_at;
use super::{Problem, Reveal, UseTable};

/// All records, and new ones that nobody has written yet.
struct WithNew<'a> {
    all: &'a TableWatch,
    new: &'a [FieldMap],
    places: &'a HashMap<&'a EntityId, usize>,
}

impl Records for WithNew<'_> {
    fn visit(&self, visit: &mut dyn FnMut(&EntityId, &FieldMap)) {
        Records::visit(self.all, visit);
        self.places.iter().for_each(|(record, at)| visit(record, &self.new[*at]));
    }

    fn value(&self, record: &EntityId, field: &str) -> Option<EntityValue> {
        match self.places.get(record) {
            Some(at) => self.new[*at].get(field).cloned(),
            None => self.all.value(record, field),
        }
    }
}

impl UseTable {
    /// Copies the selected cells. The next [`paste`](Self::paste) of the same text puts in the same values.
    pub(super) fn copy(self) -> Option<Block> {
        let (records, fields) = self.cells();
        self.copy_all(&records, &fields)
    }

    /// Copies everything that is shown of the selected records, for layouts where people see records and not cells.
    pub fn copy_records(self) -> Option<Block> {
        let (records, _) = self.cells();
        self.copy_all(&records, &untrack(|| self.fields()))
    }

    fn copy_all(self, records: &[EntityId], fields: &[String]) -> Option<Block> {
        if records.is_empty() {
            return None;
        }
        let names = self.state.with(|state| state.rules.names.clone());
        let cells = Cells { records, fields };
        let block = self.collection().examine(|collection, all| collection.copy(cells, all, &*names));
        self.state.with_mut(|state| state.copied = Some(block.clone()));
        Some(block)
    }

    /// Puts cells from the clipboard in, from the first selected cell on.
    ///
    /// If there are more rows than records below it, they become new records, as long as the [`Rules`](super::Rules)
    /// allow that. Their group opens. Everything is one step.
    pub fn paste(self, rows: Vec<Vec<String>>) {
        let block = self.meant_by(rows);
        self.put_in(&block, None);
    }

    /// Puts cells from the clipboard into the record with the cursor, from the first selected field on, for layouts where
    /// the fields of one record are below each other. A column of values goes down the fields.
    ///
    /// No other record changes, and none is added: people do not see those. What does not fit in is a
    /// [`problem`](Self::problem).
    pub fn paste_into_record(self, rows: Vec<Vec<String>>) {
        let block = self.meant_by(rows);
        self.put_in(&if block.size().1 <= 1 { block.turned() } else { block }, Some(1));
    }

    /// Whether these cells are the ones that were copied here last. Then they are no text from another program.
    #[must_use]
    pub fn has_copied(self, rows: &[Vec<String>]) -> bool {
        self.state.with(|state| state.copied.as_ref().is_some_and(|block| block.has_text(rows)))
    }

    /// The cells that were copied here if this is their text, with all that a text cannot say.
    fn meant_by(self, rows: Vec<Vec<String>>) -> Block {
        let copied = self.state.with(|state| state.copied.clone().filter(|block| block.has_text(&rows)));
        copied.unwrap_or_else(|| Block::from_text(rows))
    }

    /// Puts cells in, into no more than `most` records if there is a limit, and into none that are new then.
    fn put_in(self, block: &Block, most: Option<usize>) {
        self.leave();
        let target = self.now(|state, shown| {
            let (first, last) = state.selection.range().unwrap_or_default();
            let up_to = |records: usize| most.map_or(records, |most| records.min(most));
            let selected = (up_to(last.record - first.record + 1), last.field - first.field + 1);
            let (all, columns) = block.size_over(selected.0, selected.1);
            let rows = up_to(all);
            let there = (first.record..shown.outline.records()).take(rows);
            let records = ids_at(shown, there);
            let fields: Vec<String> = shown.fields.iter().skip(first.field).take(columns).cloned().collect();
            // New records belong where the last one is, beside it.
            let end = shown.outline.records().checked_sub(1);
            let line = end.and_then(|last| shown.outline.line_of(last));
            let group = self.group_near(shown, line);
            let below = end.and_then(|last| shown.view.above(shown.outline.record(shown.view, last)?)).cloned();
            let lost = all * columns - rows * fields.len();
            (first, rows, records, fields, (group, below), lost, state.rules.add && most.is_none())
        });
        let Some((first, rows, mut records, fields, (group, below), mut lost, can_add)) = target else {
            return;
        };
        let known = records.len();
        let mut missing = rows - known;
        if !can_add {
            lost += missing * fields.len();
            missing = 0;
        }
        let end = Place { group: &group, below: below.as_ref(), before: None };
        let made = if missing > 0 { self.view.fields_at(end, missing) } else { Ok(Default::default()) };
        let (mut new, others) = match made {
            Ok(made) => made,
            Err(error) => return self.report(Some(error.into())),
        };
        let store = self.collection().store();
        records.extend(new.iter().map(|_| store.new_temp_id()));
        let names = self.state.with(|state| state.rules.names.clone());
        let cells = Cells { records: &records, fields: &fields };
        let places: HashMap<&EntityId, usize> = records[known..].iter().zip(0..).collect();
        let edit = self.collection().examine(|collection, all| {
            // An empty cell takes away what the place of the new record would give it.
            let all = WithNew { all, new: &new, places: &places };
            collection.paste(block, cells, &all, &*names)
        });
        let Edit { changes, refused } = edit.only(|field| self.can_change(field));

        let mut patches = others;
        for (record, patch) in changes {
            match places.get(&record) {
                Some(at) => apply_field_patch(&mut new[*at], &patch),
                None => patches.push((record, patch)),
            }
        }
        let new = records[known..].iter().cloned().zip(new);
        let new = new.map(|(record, fields)| (record, MutationKind::Insert { fields }));
        let patches = patches.into_iter().map(|(record, patch)| (record, MutationKind::Patch { patch }));
        let written = self.collection().step(new.chain(patches));
        self.report(match written {
            Err(error) => Some(error.into()),
            Ok(()) => Some(refused + lost).filter(|lost| *lost > 0).map(Problem::Refused),
        });
        if missing > 0 {
            self.open_down(&group);
        }

        // What was pasted is selected, if it is in one place.
        self.go(Reveal::Cursor, |selection, shown| {
            let find = |record: &EntityId| shown.outline.find(shown.view, record, first.record);
            let (Some(start), Some(end)) = (records.first().and_then(find), records.last().and_then(find)) else {
                return;
            };
            selection.select(shown, CellAt { record: start, field: first.field });
            if end + 1 == start + records.len() {
                selection.extend(shown, CellAt { record: end, field: first.field + fields.len().max(1) - 1 });
            }
        });
    }
}
