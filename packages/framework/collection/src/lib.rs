//! Headless collections: what is behind a table, a board, a calendar and a chart of the same records.
//!
//! A view puts records in places. What a person does in it — dropping a card in another column, an appointment on
//! another day, a row between two others — changes the fields that define the place. This crate is both directions,
//! without anything that draws:
//!
//! - [`Schema`] says what the fields of the records hold. Their kind decides how values compare, group and add up.
//! - [`ViewSpec`] says which records a view shows, in which order, divided into which groups, and with which totals. It
//!   is plain data. [`View`] stores it as a record, so views are synced, shared and undone like everything else.
//! - [`Formula`] is the language of filters.
//! - [`Collection`] keeps any number of views up to date, edit by edit.
//! - [`Collection::place`] says what to write so that records are in another place, and [`Collection::fields_at`] what a
//!   new record needs to be there.
//! - [`ViewSpec::nest`] shows records below others, as a task and what it is made of. [`Collection::indent`] and
//!   [`outdent`](Collection::outdent) move them a level down or up.
//! - [`Collection::copy`], [`paste`](Collection::paste), [`clear`](Collection::clear) and [`extend`](Collection::extend)
//!   work on [`Cells`] next to each other, as in a spreadsheet.
//! - [`Outline`] is a view as lines from top to bottom, for everything that scrolls.
//! - [`Selection`] is where a person is in a table and which cells they mean, and [`Key::command`] what a key does.
//!
//! The records stay where they are, for example in the `EntityStore` of `nativeview-query`. Changes come in as the
//! fields a record has now, and go out as the `FieldPatch` that its outbox, its undo and its conflict rules work with.

mod arrange;
mod batch;
mod cells;
mod collection;
mod column;
mod environment;
mod formula;
mod keys;
mod live;
mod named;
mod near;
mod outline;
mod place;
mod rank;
mod read;
mod schema;
mod selection;
mod stored;
mod view;

pub use cells::{Block, CellTotals, Cells, Edit, Names, Towards};
pub use collection::{Collection, Records, ViewId};
pub use environment::Environment;
pub use formula::{Arithmetic, Comparison, Formula, FormulaError, field};
pub use keys::{Command, EditOn, Key};
pub use live::ViewError;
pub use named::Named;
pub use near::Near;
pub use outline::{Line, Outline};
pub use place::{Changes, Moved, Place, PlaceError};
pub use rank::{rank_between, ranks_between};
pub use read::{GroupRef, ViewRef};
pub use schema::{ChoiceOption, Field, FieldType, Schema, SchemaError, Tint};
pub use selection::{CellAt, Selection, Shown, CursorStep};
pub use view::{Aggregate, Group, GroupBy, Layout, Order, Sort, Total, View, ViewSpec};
