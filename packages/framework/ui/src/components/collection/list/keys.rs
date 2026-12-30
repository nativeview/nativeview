//! What keys mean in a list. They are those of the table, but people go from line to line, also to headings.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_collection_view::prelude::{CellAt, Command, CursorStep, Line, Outcome};
use nativeview_query::EntityValue;
use nativeview_reactive::{Memo, untrack};
use nativeview_tables::tables::Interaction;
use nativeview_view::{Modifier, TypedEventModifier};

use super::{List, Stop};
use crate::components::collection::act::commands;
use crate::shortcuts::use_is_apple_platform;

/// | Keys | What they do |
/// | --- | --- |
/// | ↑ ↓, Page ↑ ↓, Home, End | Go to another line. With Shift, select the records in between |
/// | ← → | Close and open a group or a record, or go to what it is in |
/// | Enter | Open the record, or open and close the group |
/// | Space | Check the box of the selected records. Without one, the same as Enter |
/// | Alt Shift ↑ ↓ | Move the selected records up or down, where people set the order |
/// | Alt Shift ← → | Move them out of the record they are below, or below the one in front of them |
/// | ⌫, Delete | Delete the selected records |
/// | ⌘ Enter, Ctrl Enter | Add a record next to the line |
pub(super) fn keys(list: List) -> impl Modifier {
    (commands(list.frame, || false, move |command| untrack(|| list.run(command))), adds(list, || false))
}

/// Adds a record next to the line that people are in, unless something else `is_busy` with the keys.
pub(in crate::components::collection) fn adds(list: List, is_busy: impl Fn() -> bool + 'static) -> impl Modifier {
    let is_apple = Memo::new(use_is_apple_platform);
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            let primary = if untrack(|| is_apple.get()) { ev.meta() } else { ev.ctrl() };
            let is_edited = ev.is_composing() || ev.in_text_input() || untrack(|| list.frame.table.editing()).is_some();
            let is_free = !is_edited && !is_busy();
            if is_free && primary && ev.key() == "Enter" {
                cx.prevent_default();
                cx.stop_propagation();
                list.add_here();
            }
        }),
    }
}

impl List {
    pub(in crate::components::collection) fn run(self, command: Command<'_>) -> Outcome {
        let table = self.frame.table;
        let is_record = self.stop.with(Option::is_none);
        let outcome = match command {
            Command::Go { step: CursorStep::Before, .. } => self.outwards(),
            Command::Go { step: CursorStep::After, .. } => self.inwards(),
            Command::Go { step, extend: true } if is_record => {
                let step = match step {
                    CursorStep::First => CursorStep::Top,
                    CursorStep::Last => CursorStep::Bottom,
                    step => step,
                };
                table.run(Command::Go { step, extend: true })
            }
            Command::Go { step, .. } => self.step(step),
            Command::Press if is_record && self.check() => Outcome::Done,
            Command::Edit | Command::Press => self.open(),
            // On a heading, nobody thinks of the record that is still selected.
            Command::Clear if is_record && table.delete() => Outcome::Done,
            Command::Copy if is_record => table.copy_records().map_or(Outcome::Ignored, Outcome::Copied),
            Command::SelectAll => {
                // The records are what people mean now, wherever they were. If all groups are closed, there are none.
                if table.read(|shown| shown.outline.records()) > Some(0) {
                    self.stop.set(None);
                }
                table.run(command)
            }
            Command::Raise | Command::Lower | Command::Indent | Command::Outdent if is_record => table.run(command),
            Command::Collapse | Command::Undo | Command::Redo => table.run(command),
            _ => Outcome::Ignored,
        };
        if outcome != Outcome::Ignored {
            self.has_ring.set(true);
        }
        outcome
    }

    fn step(self, step: CursorStep) -> Outcome {
        let has_end = self.end.get().line.is_some();
        let Some((first, last)) = self.part.with(|part| part.ends(has_end)) else {
            return Outcome::Ignored;
        };
        self.go_to(match (step, self.cursor.get()) {
            (CursorStep::Bottom | CursorStep::Last, _) => last,
            (CursorStep::Up(by), Some(line)) => line.saturating_sub(by).max(first),
            (CursorStep::Down(by), Some(line)) => line.saturating_add(by).min(last),
            _ => first,
        });
        Outcome::Done
    }

    /// Goes to a line, whatever is in it.
    pub(in crate::components::collection) fn go_to(self, line: usize) {
        let table = self.frame.table;
        let found = table.line(line, |shown, found| match found {
            Line::Heading { .. } => Err(shown.outline.path(shown.view, line)),
            Line::Record { at, .. } => Ok(at),
        });
        match found {
            Some(Ok(at)) => {
                table.select(CellAt { record: at, field: self.fields.with(|fields| fields.title_at) });
            }
            Some(Err(path)) => self.stop.set(Some(Stop::Heading(path.into()))),
            None => self.stop.set(self.end.get().line.map(|_| Stop::New(self.group()))),
        }
        self.reveal(line);
    }

    /// Checks the box in front of the selected records, or unchecks it, and says whether there is one.
    fn check(self) -> bool {
        let table = self.frame.table;
        let Some(field) = self.fields.with(|fields| fields.check.clone()) else {
            return false;
        };
        let record = table.selection(|selection| selection.current().map(|(record, _)| record.clone()));
        let Some(record) = record.filter(|_| table.rules(|rules| rules.of(&field.id).is_possible())) else {
            return false;
        };
        let is_checked = table.value(&record, &field.id).as_bool() == Some(true);
        table.set_selected(&field.id, &EntityValue::Bool(!is_checked));
        true
    }

    /// Enter, and Space where there is no box.
    fn open(self) -> Outcome {
        let table = self.frame.table;
        match self.stop.get() {
            Some(Stop::New(group)) => self.add(group.as_deref().unwrap_or_default()),
            Some(Stop::Heading(path)) => {
                let is_open = table.read(|shown| shown.outline.is_open(&path));
                self.set_open(&path, is_open == Some(false));
            }
            None => {
                let record = table.selection(|selection| selection.current().map(|(record, _)| record.clone()));
                return record.map_or(Outcome::Ignored, Outcome::Open);
            }
        }
        Outcome::Done
    }

    /// Closes what is open in the line, or goes to what the line is in.
    fn outwards(self) -> Outcome {
        let Some(line) = self.cursor.get() else {
            return Outcome::Ignored;
        };
        if self.fold(line, false) {
            return Outcome::Done;
        }
        let Some(around) = self.around(line) else {
            return Outcome::Ignored;
        };
        self.go_to(around);
        Outcome::Done
    }

    /// Opens what is closed in the line, or goes into it.
    fn inwards(self) -> Outcome {
        let Some(line) = self.cursor.get() else {
            return Outcome::Ignored;
        };
        if self.fold(line, true) {
            return Outcome::Done;
        }
        if self.around(line + 1) != Some(line) {
            return Outcome::Ignored;
        }
        self.go_to(line + 1);
        Outcome::Done
    }

    /// Opens or closes what is in a line, and says whether that is something new.
    fn fold(self, line: usize, open: bool) -> bool {
        let table = self.frame.table;
        let found = table.line(line, |shown, found| match found {
            Line::Heading { is_open, .. } => (is_open != open).then(|| Err(shown.outline.path(shown.view, line))),
            Line::Record { id, children, is_open, .. } => (children > 0 && is_open != open).then(|| Ok(id.clone())),
        });
        match found.flatten() {
            Some(Err(path)) => self.set_open(&path.into(), open),
            Some(Ok(record)) => table.set_record_open(&record, open),
            None => return false,
        }
        true
    }

    /// The line of the heading or the record that a line is right below, as people see it.
    fn around(self, line: usize) -> Option<usize> {
        self.frame.table.read(|shown| shown.outline.above(shown.view, line)).flatten()
    }

    /// Adds a record to the group people are in.
    fn add_here(self) {
        if let Some(Stop::New(Some(group))) = untrack(|| self.stop.get()) {
            return self.add(&group);
        }
        let line = untrack(|| self.cursor.get());
        self.name_new(|table| table.add_near(line));
    }
}
