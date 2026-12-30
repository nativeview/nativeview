//! A view that people work in cell by cell: [`UseTable`].

mod adding;
mod clipboard;
mod edit;
mod moving;
mod nested;
mod rules;

pub use rules::{Editing, Outcome, Problem, Rules};

use nativeview_collection::{
    Block, CellAt, CellTotals, Cells, Line, Order, Outline, Schema, Selection, Shown, CursorStep, ViewId, ViewRef, ViewSpec,
};
use nativeview_query::{EntityId, EntityValue, FieldMap};
use nativeview_reactive::{
    LocalSignal, StoredValue, Trigger, batch, create_effect, notify_triggers, untrack,
};

use crate::hooks::{UseCollection, UseView};

/// A view of a [`UseCollection`] as lines and columns, with a cursor, a selection and an editor. It is `Copy`.
///
/// It draws nothing. A layout shows [`lines`](Self::lines) and [`fields`](Self::fields), and hands on what people do:
/// [`run`](Self::run) for keys, [`press`](Self::press) and [`extend`](Self::extend) for the pointer.
///
/// ```rust
/// use nativeview_collection_view::prelude::*;
/// use nativeview_query::{EntityStore, EntityValue, FieldMap, ManualClock, Shared};
/// use nativeview_reactive::{LocalSignal, ReactiveRuntime};
///
/// # let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
/// # ReactiveRuntime::new().run(|| -> Result<(), Box<dyn std::error::Error>> {
/// let schema = Schema::new("deals", vec![
///     Field::new("title", FieldType::Text),
///     Field::new("amount", FieldType::Number),
/// ])?;
/// let deals = use_collection(&store, schema, Environment::default);
/// let table = deals.use_table(LocalSignal::new(ViewSpec::default()), Rules::default);
///
/// // Three rows from another program make three records.
/// let rows = [["Harbour", "10"], ["Kestrel", "20"], ["Alder", ""]];
/// table.paste(rows.map(|row| row.map(str::to_owned).to_vec()).to_vec());
/// assert_eq!(table.lines(), 3);
///
/// // The corner of 10 and 20 is dragged down.
/// table.select(CellAt { record: 0, field: 1 });
/// table.extend(CellAt { record: 1, field: 1 });
/// table.fill(2);
/// assert_eq!(table.totals().map(|totals| totals.sum), Some(60.0));
///
/// deals.undo()?;
/// assert_eq!(table.totals().map(|totals| totals.sum), Some(30.0));
/// # Ok(())
/// # }).unwrap();
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseTable {
    view: UseView,
    spec: LocalSignal<ViewSpec>,
    state: StoredValue<State>,
}

struct State {
    rules: Rules,
    /// What the outline and the selection are up to date with.
    version: Option<(ViewId, u64)>,
    outline: Outline,
    fields: Vec<String>,
    /// Fields that the layout shows in another way than as a column.
    aside: Vec<String>,
    selection: Selection,
    editing: Option<Editing>,
    /// How many edits there were.
    edits: u64,
    /// How many of them were not ended by people.
    interruptions: u64,
    /// What was copied last, with the values that a text can say less about.
    copied: Option<Block>,
    problem: Option<Problem>,
    reveal: Reveal,
    told: Triggers,
}

/// What to show after people went somewhere.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Nothing,
    Cursor,
    /// The end of a selection that people pull.
    End,
}

/// Runs those who read a part of the state.
#[derive(Clone, Copy)]
struct Triggers {
    lines: Trigger,
    selection: Trigger,
    editing: Trigger,
    problem: Trigger,
    /// People went somewhere, so the cursor has to be on the screen.
    reveal: Trigger,
}

impl State {
    fn can_change(&self, field: &str) -> bool {
        self.rules.of(field).is_possible()
    }

    /// Takes in what is new in the view and in the columns.
    fn refresh(&mut self, table: UseTable, force: bool) -> Vec<Trigger> {
        let version = table.view.version();
        let fields = table.collection().examine(|collection, _| table.spec.with_untracked(|spec| {
            let is_column = |field: &&String| !self.aside.contains(field);
            let fields = || spec.shown_fields(collection.schema()).filter(is_column);
            let is_new = force || version != self.version || !fields().eq(&self.fields);
            is_new.then(|| fields().cloned().collect())
        }));
        let Some(fields) = fields else {
            return Vec::new();
        };
        (self.version, self.fields) = (version, fields);
        // A new record has another id once the server knows it. Who is in it stays there.
        let named = |record: &EntityId| table.collection().named(record);
        self.outline.rename(named);
        self.selection.rename(named);
        let before = self.selection.clone();
        table.look(|view| {
            self.outline.update(view);
            self.selection.follow(Shown { view, outline: &self.outline, fields: &self.fields });
        });
        let mut told = vec![self.told.lines];
        if self.selection != before {
            told.push(self.told.selection);
        }
        if let Some(editing) = &mut self.editing
            && let Some(id) = named(&editing.record)
        {
            editing.record = id;
            told.push(self.told.editing);
        }
        // The editor is where the cursor is. If its record has left the view, there is no place for it.
        let is_there = |editing: &Editing| self.selection.current() == Some((&editing.record, &*editing.field));
        if self.editing.as_ref().is_some_and(|editing| !is_there(editing)) {
            self.editing = None;
            self.interruptions += 1;
            told.push(self.told.editing);
        }
        told
    }
}

impl UseCollection {
    /// Opens a view for the current component that people work in cell by cell.
    ///
    /// `spec` is what it shows. When people sort by a column, move, hide or resize it, the table writes that there.
    /// `rules` runs again when something reactive in it changes.
    pub fn use_table(self, spec: LocalSignal<ViewSpec>, rules: impl Fn() -> Rules + 'static) -> UseTable {
        let view = self.use_view(move || spec.get());
        let state = StoredValue::new(State {
            rules: untrack(&rules),
            version: None,
            outline: Outline::default(),
            fields: Vec::new(),
            aside: Vec::new(),
            selection: Selection::default(),
            editing: None,
            edits: 0,
            interruptions: 0,
            copied: None,
            problem: None,
            reveal: Reveal::Nothing,
            told: Triggers {
                lines: Trigger::new(),
                selection: Trigger::new(),
                editing: Trigger::new(),
                problem: Trigger::new(),
                reveal: Trigger::new(),
            },
        });
        let table = UseTable { view, spec, state };
        table.refresh();
        create_effect(move || {
            let rules = rules();
            table.change(|state| {
                state.rules = rules;
                vec![state.told.lines]
            });
            // What was typed cannot be written any more, and people get to know that.
            let is_locked = |state: &State| state.editing.as_ref().is_some_and(|edit| !state.can_change(&edit.field));
            if state.with(is_locked) {
                untrack(|| table.leave());
                table.change(|state| {
                    state.interruptions += 1;
                    vec![state.told.editing]
                });
            }
        });
        // After the effect of the view, so that both have the same columns and records.
        create_effect(move || {
            spec.with(|_| ());
            view.read(|_| ());
            untrack(|| table.refresh());
        });
        table
    }
}

impl UseTable {
    fn change(self, change: impl FnOnce(&mut State) -> Vec<Trigger>) {
        notify_triggers(&self.state.with_mut(change));
    }

    fn refresh(self) {
        self.change(|state| state.refresh(self, false));
    }

    fn look<R>(self, read: impl FnOnce(ViewRef<'_>) -> R) -> Option<R> {
        untrack(|| self.view.read(read))
    }

    /// Reads what the table shows now, without running again when that changes.
    fn now<R>(self, read: impl FnOnce(&State, Shown<'_>) -> R) -> Option<R> {
        self.refresh();
        self.state.with(|state| {
            self.look(|view| read(state, Shown { view, outline: &state.outline, fields: &state.fields }))
        })
    }

    /// The collection that the records are in.
    #[must_use]
    pub const fn collection(self) -> UseCollection {
        self.view.collection()
    }

    /// The view behind the table.
    #[must_use]
    pub const fn view(self) -> UseView {
        self.view
    }

    /// What the view shows, and how.
    #[must_use]
    pub const fn spec(self) -> LocalSignal<ViewSpec> {
        self.spec
    }

    /// Reads the lines and columns. The caller runs again when they change, but not when only a value in a cell does.
    pub fn read<R>(self, read: impl FnOnce(Shown<'_>) -> R) -> Option<R> {
        self.state.with(|state| {
            state.told.lines.track();
            self.look(|view| read(Shown { view, outline: &state.outline, fields: &state.fields }))
        })
    }

    /// How many lines there are. The caller runs again when the lines change.
    #[must_use]
    pub fn lines(self) -> usize {
        self.read(|shown| shown.outline.len()).unwrap_or(0)
    }

    /// Reads what is in a line. The caller runs again when the lines change.
    pub fn line<R>(self, at: usize, read: impl FnOnce(Shown<'_>, Line<'_>) -> R) -> Option<R> {
        self.read(|shown| Some(read(shown, shown.outline.line(shown.view, at)?))).flatten()
    }

    /// The fields that have a column, in order. The caller runs again when they change.
    #[must_use]
    pub fn fields(self) -> Vec<String> {
        self.state.with(|state| {
            state.told.lines.track();
            state.fields.clone()
        })
    }

    /// Takes fields out of the columns that a layout shows in another way, as a picture. The keys do not go there, and
    /// nobody changes, copies or empties a value without a place on the screen. An empty list brings them back.
    pub fn set_aside(self, fields: Vec<String>) {
        self.change(|state| {
            if state.aside == fields {
                return Vec::new();
            }
            state.aside = fields;
            state.refresh(self, true)
        });
    }

    /// Reads what people can do. The caller runs again when that changes.
    pub fn rules<R>(self, read: impl FnOnce(&Rules) -> R) -> R {
        self.state.with(|state| {
            state.told.lines.track();
            read(&state.rules)
        })
    }

    /// Reads what is selected. The caller runs again when that changes.
    pub fn selection<R>(self, read: impl FnOnce(&Selection) -> R) -> R {
        self.state.with(|state| {
            state.told.selection.track();
            read(&state.selection)
        })
    }

    /// The cell that is edited. The caller runs again when another one is, or its text changes.
    #[must_use]
    pub fn editing(self) -> Option<Editing> {
        self.state.with(|state| {
            state.told.editing.track();
            state.editing.clone()
        })
    }

    /// How many edits ended because their cell went away or was locked, and not because people were done. A layout gives
    /// the focus back to the collection then. The caller runs again when that changes, or the edit does.
    #[must_use]
    pub fn interruptions(self) -> u64 {
        self.state.with(|state| {
            state.told.editing.track();
            state.interruptions
        })
    }

    /// Why the last thing people did was not done, or not completely. The caller runs again when that changes.
    #[must_use]
    pub fn problem(self) -> Option<Problem> {
        self.state.with(|state| {
            state.told.problem.track();
            state.problem.clone()
        })
    }

    /// The line and the column people went to. The caller runs again whenever they go somewhere, to scroll there.
    #[must_use]
    pub fn place_to_reveal(self) -> Option<(usize, usize)> {
        self.state.with(|state| {
            state.told.reveal.track();
            let cell = match state.reveal {
                Reveal::Nothing => None,
                Reveal::Cursor => state.selection.cursor(),
                Reveal::End => state.selection.end(),
            }?;
            Some((state.outline.line_of(cell.record)?, cell.field))
        })
    }

    /// What the selected cells add up to, or none if it is only one. The caller runs again when that changes.
    #[must_use]
    pub fn totals(self) -> Option<CellTotals> {
        if !self.selection(Selection::is_range) {
            return None;
        }
        self.collection().with(|_| ());
        let (records, fields) = self.read(|shown| self.state.with(|state| {
            let (records, fields) = state.selection.cells(shown);
            (records, fields.to_vec())
        }))?;
        let cells = Cells { records: &records, fields: &fields };
        Some(self.collection().examine(|collection, records| collection.add_up(cells, records)))
    }

    /// The value of a cell. The caller runs again when it changes.
    #[must_use]
    pub fn value(self, record: &EntityId, field: &str) -> EntityValue {
        let value = |fields: Option<&FieldMap>| fields?.get(field).cloned();
        self.collection().with_record(record, value).unwrap_or(EntityValue::Null)
    }

    /// Changes the selection.
    fn go<R>(self, reveal: Reveal, go: impl FnOnce(&mut Selection, Shown<'_>) -> R) -> Option<R> {
        self.refresh();
        // The records and columns stay the same here, so the places say all.
        let places = |selection: &Selection| (selection.cursor(), selection.range(), selection.end());
        let (result, told) = self.state.with_mut(|state| {
            let before = places(&state.selection);
            let result = self.look(|view| {
                go(&mut state.selection, Shown { view, outline: &state.outline, fields: &state.fields })
            });
            state.reveal = reveal;
            let is_new = places(&state.selection) != before;
            let is_shown = reveal != Reveal::Nothing;
            (result, [is_shown.then_some(state.told.reveal), is_new.then_some(state.told.selection)])
        });
        batch(|| told.into_iter().flatten().for_each(Trigger::notify));
        result
    }

    /// Selects a cell, or the closest one there is. An edit in another one ends.
    pub fn select(self, cell: CellAt) {
        let left = self.take_edit();
        self.go(Reveal::Cursor, |selection, shown| selection.select(shown, cell));
        self.write_left(left);
    }

    /// Selects everything from the cursor to a cell, as a drag does, or a click with Shift.
    pub fn extend(self, cell: CellAt) {
        let left = self.take_edit();
        self.go(Reveal::End, |selection, shown| selection.extend(shown, cell));
        self.write_left(left);
    }

    /// Selects a record, and says whether the table shows it. The cursor stays in its column.
    pub fn select_record(self, record: &EntityId) -> bool {
        let left = self.take_edit();
        let record = self.collection().known_as(record);
        let is_there = self.go(Reveal::Cursor, |selection, shown| {
            let before = selection.cursor().unwrap_or_default();
            let at = shown.outline.find(shown.view, &record, before.record)?;
            selection.select(shown, CellAt { record: at, field: before.field });
            Some(())
        });
        self.write_left(left);
        is_there.flatten().is_some()
    }

    /// Sorts by a field, then the other way round, then not any more. With `also`, the other sorts still count.
    pub fn sort_next(self, field: &str, also: bool) {
        self.leave();
        self.spec.with_mut(|spec| spec.sort_next(field, also));
    }

    /// Sorts only by a field, or not by this one any more.
    pub fn sort_by(self, field: &str, order: Option<Order>) {
        self.leave();
        self.spec.with_mut(|spec| spec.sort_by(field, order, order.is_none()));
    }

    /// Hides the column of a field, unless it is the last one.
    pub fn hide(self, field: &str) {
        self.leave();
        self.arrange(|spec, schema| spec.hide(schema, field));
    }

    /// Puts the column of a field in front of the one at `to` among the others. A hidden one is shown there.
    pub fn show(self, field: &str, to: usize) {
        self.leave();
        self.arrange(|spec, schema| spec.show(schema, field, to));
    }

    fn arrange(self, arrange: impl FnOnce(&mut ViewSpec, &Schema) -> bool) {
        let mut spec = self.spec.with_untracked(Clone::clone);
        if self.collection().examine(|collection, _| arrange(&mut spec, collection.schema())) {
            self.spec.set(spec);
            self.refresh();
        }
    }

    /// How wide people made the column of a field. The caller runs again when the view changes.
    #[must_use]
    pub fn width(self, field: &str) -> Option<f32> {
        self.spec.with(|spec| spec.layout.width(field))
    }

    /// Makes the column of a field as wide as this, or as wide as it was at first.
    pub fn resize(self, field: &str, width: Option<f32>) {
        let mut layout = self.spec.with_untracked(|spec| spec.layout.clone());
        if layout.set_width(field, width) {
            self.spec.with_mut(|spec| spec.layout = layout);
        }
    }

    /// Goes to another cell, or selects everything on the way there too.
    fn step(self, step: CursorStep, extend: bool) -> Outcome {
        let is_somewhere = self.go(if extend { Reveal::End } else { Reveal::Cursor }, |selection, shown| {
            selection.go(shown, step, extend);
            selection.cursor().is_some()
        });
        if is_somewhere == Some(true) { Outcome::Done } else { Outcome::Ignored }
    }
}
