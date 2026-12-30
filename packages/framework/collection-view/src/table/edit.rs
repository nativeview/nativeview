//! How people change what is in a [`UseTable`].

use nativeview_collection::{CellAt, Cells, Collection, Command, Edit, FieldType, Records, Shown, Towards};
use nativeview_query::{EntityId, EntityValue, TableWatch};
use nativeview_reactive::untrack;

use super::{Editing, Outcome, Problem, Reveal, UseTable};

/// What an edit has left to write when it ended.
pub(super) struct Left {
    record: EntityId,
    field: String,
    value: Option<EntityValue>,
}

impl UseTable {
    pub(super) fn kind(self, field: &str) -> Option<FieldType> {
        self.collection().examine(|collection, _| Some(collection.schema().field(field)?.kind.clone()))
    }

    pub(super) fn can_change(self, field: &str) -> bool {
        self.state.with(|state| state.can_change(field))
    }

    /// The selected records and fields.
    pub(super) fn cells(self) -> (Vec<EntityId>, Vec<String>) {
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
}

/// Whether people look for a value of this kind instead of typing it.
fn is_looked_for(kind: &FieldType) -> bool {
    matches!(kind, FieldType::Choice { .. } | FieldType::Reference { .. })
}

pub(super) fn ids_at(shown: Shown<'_>, at: impl IntoIterator<Item = usize>) -> Vec<EntityId> {
    at.into_iter().filter_map(|at| shown.outline.record(shown.view, at).cloned()).collect()
}
