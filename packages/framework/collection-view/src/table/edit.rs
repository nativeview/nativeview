//! How people change what is in a [`UseTable`].

use std::collections::HashMap;

use nativeview_collection::{
    Block, CellAt, Cells, Collection, Command, Edit, FieldType, Group, Place, Records, Shown, Towards,
};
use nativeview_query::{EntityId, EntityValue, FieldMap, MutationKind, TableWatch, apply_field_patch};
use nativeview_reactive::untrack;

use super::{Editing, Outcome, Problem, Reveal, UseTable};

/// What an edit has left to write when it ended.
pub(super) struct Left {
    record: EntityId,
    field: String,
    value: Option<EntityValue>,
}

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
    fn kind(self, field: &str) -> Option<FieldType> {
        self.collection().examine(|collection, _| Some(collection.schema().field(field)?.kind.clone()))
    }

    pub(super) fn can_change(self, field: &str) -> bool {
        self.state.with(|state| state.can_change(field))
    }

    /// The selected records and fields.
    fn cells(self) -> (Vec<EntityId>, Vec<String>) {
        let cells = self.now(|state, shown| {
            let (records, fields) = state.selection.cells(shown);
            (records, fields.to_vec())
        });
        cells.unwrap_or_default()
    }

    pub(super) fn report(self, problem: Option<Problem>) {
        self.change(|state| {
            let is_new = state.problem != problem;
            state.problem = problem;
            if is_new { vec![state.told.problem] } else { Vec::new() }
        });
    }

    /// Says that a layout has shown the [`problem`](Self::problem) long enough.
    pub fn forget_problem(self) {
        self.report(None);
    }

    /// Changes cells, except those that cannot be changed here, and says whether that worked.
    pub(super) fn write(self, edit: impl FnOnce(&Collection, &TableWatch) -> Edit) -> bool {
        let written = self.collection().edit(|collection, records| {
            edit(collection, records).only(|field| self.can_change(field))
        });
        self.report(match &written {
            Ok(0) => None,
            Ok(refused) => Some(Problem::Refused(*refused)),
            Err(error) => Some(error.clone().into()),
        });
        self.refresh();
        written.is_ok()
    }

    /// Puts a value into a cell, whether it is selected or not. This is what a checkbox in a cell does, or an editor
    /// of an app.
    pub fn set(self, record: &EntityId, field: &str, value: &EntityValue) -> bool {
        let (records, fields) = ([self.collection().known_as(record)], [field.to_owned()]);
        self.write(|collection, all| collection.set(Cells { records: &records, fields: &fields }, value, all))
    }

    /// Puts a value into this field of all selected records, whether the field is selected or not. One undo takes it back.
    pub fn set_selected(self, field: &str, value: &EntityValue) -> bool {
        let ((records, _), fields) = (self.cells(), [field.to_owned()]);
        self.write(|collection, all| collection.set(Cells { records: &records, fields: &fields }, value, all))
    }

    /// Starts to edit the cell of the cursor with its value, or with a text that replaces it, whatever the rules say
    /// about how an edit starts. Says whether it has an editor.
    pub fn edit(self, text: Option<&str>) -> bool {
        self.start(text, text.is_some())
    }

    fn start(self, text: Option<&str>, is_by_key: bool) -> bool {
        self.leave();
        let current = self.now(|state, _| {
            let (record, field) = state.selection.current()?;
            Some((record.clone(), field.to_owned()))
        });
        let Some((record, field)) = current.flatten().filter(|(_, field)| self.can_change(field)) else {
            return false;
        };
        let Some(kind) = self.kind(&field).filter(|kind| *kind != FieldType::Checkbox) else {
            return false;
        };
        let written = || {
            if is_looked_for(&kind) {
                return String::new();
            }
            let names = self.state.with(|state| state.rules.names.clone());
            self.collection().examine(|collection, records| {
                let value = records.value(&record, &field);
                kind.write(&value.unwrap_or(EntityValue::Null), collection.environment(), &*names)
            })
        };
        let (text, is_changed) = (text.map_or_else(written, str::to_owned), text.is_some());
        self.go(Reveal::Cursor, |selection, _| selection.collapse());
        self.report(None);
        self.change(|state| {
            state.edits += 1;
            let id = state.edits;
            state.editing = Some(Editing { id, record, field, text, is_changed, is_by_key, is_refused: false });
            vec![state.told.editing]
        });
        true
    }

    /// Notes what is in the editor.
    pub fn type_text(self, text: String) {
        self.change(|state| match &mut state.editing {
            Some(editing) if editing.text != text => {
                (editing.text, editing.is_changed, editing.is_refused) = (text, true, false);
                vec![state.told.editing]
            }
            _ => Vec::new(),
        });
    }

    /// The value that is meant by the text in the editor. `None` if it stays as it was, `Some(None)` if the field
    /// cannot hold it.
    fn meant(self, editing: &Editing) -> Option<Option<EntityValue>> {
        let kind = self.kind(&editing.field).filter(|kind| editing.is_changed && !is_looked_for(kind))?;
        let names = self.state.with(|state| state.rules.names.clone());
        let read = |collection: &Collection, _: &_| kind.read(&editing.text, collection.environment(), &*names);
        Some(self.collection().examine(read))
    }

    /// Ends the edit without writing it.
    pub(super) fn take_edit(self) -> Option<Left> {
        let mut editing = None;
        self.change(|state| {
            editing = state.editing.take();
            if editing.is_some() { vec![state.told.editing] } else { Vec::new() }
        });
        let editing = editing?;
        let value = self.meant(&editing)?;
        Some(Left { record: editing.record, field: editing.field, value })
    }

    pub(super) fn write_left(self, left: Option<Left>) {
        match left {
            Some(Left { record, field, value: Some(value) }) => drop(self.set(&record, &field, &value)),
            Some(Left { value: None, .. }) => self.report(Some(Problem::Refused(1))),
            None => {}
        }
    }

    /// Ends the edit and writes what was typed. What the field cannot hold is dropped, and is a
    /// [`problem`](Self::problem). This is what happens when people click somewhere else.
    pub fn leave(self) {
        let left = self.take_edit();
        self.write_left(left);
    }

    /// Whether this cell is the one that is edited now, also if its record had another id when somebody asked for it.
    /// The caller does not run again.
    #[must_use]
    pub fn is_edited(self, record: &EntityId, field: &str) -> bool {
        let edited = self.state.with(|state| {
            state.editing.as_ref().filter(|editing| editing.field == field).map(|editing| editing.record.clone())
        });
        let known_as = |record: &EntityId| self.collection().known_as(record);
        edited.is_some_and(|edited| edited == *record || known_as(&edited) == known_as(record))
    }

    /// Ends the edit of this cell, if it still is the one that is edited: an editor can hear that it lost the focus
    /// after the next one is open.
    pub fn leave_cell(self, record: &EntityId, field: &str) {
        if self.is_edited(record, field) {
            self.leave();
        }
    }

    /// Ends the edit. The cell stays as it was.
    pub fn cancel(self) {
        self.change(|state| match state.editing.take() {
            Some(_) => vec![state.told.editing],
            None => Vec::new(),
        });
    }

    /// Ends the edit, writes what was typed, and goes to the next cell: with `down` as Enter does, and else as Tab
    /// does. If the field cannot hold the text, the edit goes on and this returns `false`.
    pub fn commit(self, down: bool, back: bool) -> bool {
        self.refresh();
        let editing = self.state.with(|state| state.editing.clone());
        if editing.is_some_and(|editing| self.meant(&editing) == Some(None)) {
            self.change(|state| {
                state.editing.iter_mut().for_each(|editing| editing.is_refused = true);
                vec![state.told.editing]
            });
            return false;
        }
        // The cursor goes first. The change can sort the record elsewhere, and people mean the one they see below.
        let left = self.take_edit();
        self.go(Reveal::Cursor, |selection, shown| selection.next(shown, down, back));
        self.write_left(left);
        true
    }

    /// Picks an option or a record in the editor, or takes it away if the cell has it already. If the cell can have
    /// several, the editor stays open.
    pub fn pick(self, value: &EntityValue) {
        let Some(Editing { record, field, .. }) = self.state.with(|state| state.editing.clone()) else {
            return;
        };
        let is_many = self.kind(&field).is_some_and(|kind| kind.is_many());
        let before = untrack(|| self.value(&record, &field));
        let next = match before {
            EntityValue::List(mut values) if is_many => {
                match values.iter().position(|known| known == value) {
                    Some(at) => drop(values.remove(at)),
                    None => values.push(value.clone()),
                }
                EntityValue::List(values)
            }
            _ if is_many => EntityValue::List(vec![value.clone()]),
            before if before == *value => EntityValue::Null,
            _ => value.clone(),
        };
        if !is_many {
            self.cancel();
        }
        self.set(&record, &field, &next);
    }

    /// Checks the box of the cursor, or unchecks it, and does the same with all others that are selected.
    fn check(self) -> bool {
        let Some((record, field)) = self.current().filter(|(_, field)| self.kind(field) == Some(FieldType::Checkbox))
        else {
            return false;
        };
        let is_checked = untrack(|| self.value(&record, &field)) == EntityValue::Bool(true);
        let (records, mut fields) = self.cells();
        fields.retain(|field| self.kind(field) == Some(FieldType::Checkbox));
        let cells = Cells { records: &records, fields: &fields };
        self.write(|collection, all| collection.set(cells, &EntityValue::Bool(!is_checked), all))
    }

    fn current(self) -> Option<(EntityId, String)> {
        self.now(|state, _| state.selection.current().map(|(record, field)| (record.clone(), field.to_owned()))).flatten()
    }

    /// Does what a key means, see [`Key::command`](nativeview_collection::Key::command).
    pub fn run(self, command: Command<'_>) -> Outcome {
        let done = |is_done| if is_done { Outcome::Done } else { Outcome::Ignored };
        match command {
            Command::Go { step, extend } => self.step(step, extend),
            Command::Next { back } => {
                done(self.go(Reveal::Cursor, |selection, shown| selection.next(shown, false, back)) == Some(true))
            }
            Command::Edit => {
                let Some((record, field)) = self.current() else {
                    return Outcome::Ignored;
                };
                let starts = self.state.with(|state| state.rules.of(&field).enter);
                // Enter on what cannot be edited here leads to where more can be done.
                if starts && (self.check() || self.start(None, true)) { Outcome::Done } else { Outcome::Open(record) }
            }
            Command::Type(text) => {
                let starts = |field: String| self.state.with(|state| state.rules.of(&field).typing);
                done(self.current().is_some_and(|(_, field)| starts(field)) && self.edit(Some(text)))
            }
            Command::Press => match self.current() {
                Some(_) if self.check() => Outcome::Done,
                Some((record, _)) => Outcome::Open(record),
                None => Outcome::Ignored,
            },
            Command::Clear => {
                let (records, fields) = self.cells();
                let cells = Cells { records: &records, fields: &fields };
                done(!records.is_empty() && self.write(|collection, all| collection.clear(cells, all)))
            }
            Command::Copy => self.copy().map_or(Outcome::Ignored, Outcome::Copied),
            Command::Cut => {
                let block = self.copy();
                self.run(Command::Clear);
                block.map_or(Outcome::Ignored, Outcome::Copied)
            }
            Command::Paste => Outcome::Paste,
            Command::FillDown => done(self.fill_down()),
            Command::SelectAll => {
                done(self.go(Reveal::Nothing, |selection, shown| selection.select_all(shown)).is_some())
            }
            Command::Collapse => done(self.go(Reveal::Nothing, |selection, _| selection.collapse()) == Some(true)),
            Command::SetOpen(open) => self.fold(open),
            Command::Indent => self.indent(),
            Command::Outdent => self.outdent(),
            Command::Raise => self.raise(),
            Command::Lower => self.lower(),
            Command::Undo => self.history(true),
            Command::Redo => self.history(false),
        }
    }

    fn history(self, back: bool) -> Outcome {
        self.leave();
        let collection = self.collection();
        let result = if back { collection.undo() } else { collection.redo() };
        self.report(result.err().map(Problem::from));
        self.refresh();
        Outcome::Done
    }

    /// Does what a click on a cell means. `clicks` counts those in quick succession.
    pub fn press(self, cell: CellAt, clicks: u32, extend: bool) -> Outcome {
        if extend {
            self.extend(cell);
            return Outcome::Done;
        }
        self.select(cell);
        let Some((record, field)) = self.current() else {
            return Outcome::Ignored;
        };
        let on = self.state.with(|state| state.rules.of(&field));
        if (on.click || (clicks > 1 && on.double_click)) && self.edit(None) {
            Outcome::Done
        } else if clicks > 1 && !on.is_possible() {
            Outcome::Open(record)
        } else {
            Outcome::Done
        }
    }

    /// Copies the selected cells. The next [`paste`](Self::paste) of the same text puts in the same values.
    fn copy(self) -> Option<Block> {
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
        self.leave();
        let copied = self.state.with(|state| state.copied.clone().filter(|block| block.has_text(&rows)));
        let block = copied.unwrap_or_else(|| Block::from_text(rows));
        let target = self.now(|state, shown| {
            let (first, last) = state.selection.range().unwrap_or_default();
            let selected = (last.record - first.record + 1, last.field - first.field + 1);
            let (rows, columns) = block.size_over(selected.0, selected.1);
            let there = (first.record..shown.outline.records()).take(rows);
            let records = ids_at(shown, there);
            let fields: Vec<String> = shown.fields.iter().skip(first.field).take(columns).cloned().collect();
            // New records belong where the last one is, beside it.
            let end = shown.outline.records().checked_sub(1);
            let line = end.and_then(|last| shown.outline.line_of(last));
            let group = self.group_near(shown, line);
            let below = end.and_then(|last| shown.view.above(shown.outline.record(shown.view, last)?)).cloned();
            let lost = rows * (columns - fields.len());
            (first, rows, records, fields, (group, below), lost, state.rules.add)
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
            collection.paste(&block, cells, &all, &*names)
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

    /// Drags the corner of the selection to a record above or below it: the values go on there, see
    /// [`Collection::extend`].
    pub fn fill(self, to: usize) {
        self.leave();
        let plan = self.now(|state, shown| {
            let (first, last) = state.selection.range()?;
            let to = to.min(shown.outline.records() - 1);
            let (into, towards) = if to > last.record {
                (ids_at(shown, last.record + 1..=to), Towards::End)
            } else {
                (ids_at(shown, (to..first.record).rev()), Towards::Start)
            };
            let from = CellAt { record: first.record.min(to), field: first.field };
            let until = CellAt { record: last.record.max(to), field: last.field };
            (!into.is_empty()).then_some((into, towards, from, until))
        });
        let Some((into, towards, from, until)) = plan.flatten() else {
            return;
        };
        let (records, fields) = self.cells();
        // Selected first, so that the selection stays with the records if they are sorted elsewhere.
        self.go(Reveal::End, |selection, shown| {
            selection.select(shown, from);
            selection.extend(shown, until);
        });
        let cells = Cells { records: &records, fields: &fields };
        self.write(|collection, all| collection.extend(cells, &into, towards, all));
    }

    /// Repeats the first of the selected records in the others, or the record above in a single one.
    fn fill_down(self) -> bool {
        let plan = self.now(|state, shown| {
            let (first, last) = state.selection.range()?;
            let from = if first.record == last.record { first.record.checked_sub(1)? } else { first.record };
            Some((ids_at(shown, [from]), shown.fields[first.field..=last.field].to_vec()))
        });
        let Some((from, fields)) = plan.flatten() else {
            return false;
        };
        let (into, _) = self.cells();
        let cells = Cells { records: &from, fields: &fields };
        self.write(|collection, all| collection.extend(cells, &into, Towards::End, all))
    }

    /// The value of the group for records without one. A box that nobody checked is not checked.
    fn nothing(self, field: &str) -> EntityValue {
        if self.kind(field) == Some(FieldType::Checkbox) { EntityValue::Bool(false) } else { EntityValue::Null }
    }

    /// The group that a new record comes to: the one around a line, or without one the first there is.
    fn group_near(self, Shown { view, outline, .. }: Shown<'_>, line: Option<usize>) -> Vec<EntityValue> {
        let mut path = line.map(|line| outline.path(view, line)).unwrap_or_default();
        let mut group = view.group(&path);
        // Around the heading of a group that has others in it, people mean the first of those.
        for Group { field, .. } in view.spec().groups.iter().skip(path.len()) {
            group = group.and_then(|group| group.groups().next());
            // If there is none at all, the record makes the one for those without a value.
            path.push(group.map_or_else(|| self.nothing(field), |group| group.value()));
        }
        path
    }

    /// Opens a group and those it is in.
    fn open_down(self, group: &[EntityValue]) {
        for depth in 1..=group.len() {
            self.set_open(&group[..depth], true);
        }
    }

    /// Adds a record where people are: to the group around a line, or without one to the first group there is. Starts to
    /// edit its first cell.
    pub fn add_near(self, line: Option<usize>) -> Option<EntityId> {
        self.add_record(&self.now(|_, shown| self.group_near(shown, line))?)
    }

    /// Adds a record to a group, or to the whole table with an empty path, and starts to edit its first cell.
    pub fn add_record(self, group: &[EntityValue]) -> Option<EntityId> {
        self.add(Place { group, ..Place::default() })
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

/// Whether people look for a value of this kind instead of typing it.
fn is_looked_for(kind: &FieldType) -> bool {
    matches!(kind, FieldType::Choice { .. } | FieldType::Reference { .. })
}

fn ids_at(shown: Shown<'_>, at: impl IntoIterator<Item = usize>) -> Vec<EntityId> {
    at.into_iter().filter_map(|at| shown.outline.record(shown.view, at).cloned()).collect()
}
