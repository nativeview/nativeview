//! What people can do in a table, and what comes of it.

use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use nativeview_collection::{Block, EditOn, Names, PlaceError};
use nativeview_query::{EntityId, OutboxError};

use crate::hooks::PlaceOrWriteError;

/// What people can change in a table, and how.
#[derive(Clone)]
pub struct Rules {
    /// What starts an edit.
    pub edit: EditOn,
    /// The same for single fields, by id.
    pub fields: BTreeMap<String, EditOn>,
    /// Whether people can add records, also by pasting more rows than there are.
    pub add: bool,
    /// Whether people can delete records.
    pub delete: bool,
    /// What the records are called that a field can refer to.
    pub names: Rc<dyn Names>,
}

impl Default for Rules {
    /// People can change everything. References have no names.
    fn default() -> Self {
        Self { edit: EditOn::default(), fields: BTreeMap::new(), add: true, delete: true, names: Rc::new(()) }
    }
}

impl Rules {
    /// People can look, select and copy, and nothing else.
    #[must_use]
    pub fn read_only() -> Self {
        Self { edit: EditOn::NEVER, add: false, delete: false, ..Self::default() }
    }

    /// What starts an edit in a field.
    #[must_use]
    pub fn of(&self, field: &str) -> EditOn {
        self.fields.get(field).copied().unwrap_or(self.edit)
    }
}

impl fmt::Debug for Rules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { edit, fields, add, delete, names: _ } = self;
        let mut out = f.debug_struct("Rules");
        out.field("edit", edit).field("fields", fields).field("add", add).field("delete", delete);
        out.finish_non_exhaustive()
    }
}

/// The cell that people edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    /// Which edit it is. It stays the same when the record gets another id, as it does once the server knows it, so an
    /// editor that is made anew for another number loses nothing.
    pub id: u64,
    /// Its record.
    pub record: EntityId,
    /// Id of its field.
    pub field: String,
    /// What is in the editor. For options and records, it is what people look for.
    pub text: String,
    /// The text is one that people typed, and not the value of the cell: there is nothing to select in the editor.
    pub is_changed: bool,
    /// People started it with a key, so they have a keyboard at hand.
    pub is_by_key: bool,
    /// The field cannot hold the text.
    pub is_refused: bool,
}

/// What a layout has to do after a key or a click.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Nothing happened. The key can mean something to whoever is around the table.
    Ignored,
    /// It is done.
    Done,
    /// Put this on the clipboard.
    Copied(Block),
    /// Hand the text on the clipboard to [`UseTable::paste`](crate::UseTable::paste).
    Paste,
    /// Show the record.
    Open(EntityId),
}

/// Why something was not done, or not all of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// So many cells were left alone, because they cannot hold what was meant for them, or cannot be changed here.
    Refused(usize),
    /// The new record is there, but this view does not show it.
    NotShown,
    /// No record can be there, or the changes do not fit into the outbox.
    Failed(PlaceOrWriteError),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(1) => f.write_str("one cell could not take the value"),
            Self::Refused(count) => write!(f, "{count} cells could not take the value"),
            Self::NotShown => f.write_str("the new record is not in this view"),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Problem {}

impl From<OutboxError> for Problem {
    fn from(error: OutboxError) -> Self {
        Self::Failed(error.into())
    }
}

impl From<PlaceError> for Problem {
    fn from(error: PlaceError) -> Self {
        Self::Failed(error.into())
    }
}
