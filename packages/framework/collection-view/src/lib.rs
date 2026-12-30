//! A [`Collection`] in an app: it follows a table of the store, and components that read it run again when what they
//! read changes.
//!
//! ```rust
//! use nativeview_collection_view::prelude::*;
//! use nativeview_query::{EntityStore, EntityValue, FieldMap, ManualClock, Shared};
//! use nativeview_reactive::ReactiveRuntime;
//!
//! # let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
//! # ReactiveRuntime::new().run(|| -> Result<(), Box<dyn std::error::Error>> {
//! let schema = Schema::new("deals", vec![
//!     Field::new("stage", FieldType::choice(["lead", "won"])),
//!     Field::new("amount", FieldType::Number),
//! ])?;
//! let deals = use_collection(&store, schema, Environment::default);
//! let board = deals.use_view(|| ViewSpec { groups: vec![Group::new("stage")], ..ViewSpec::default() });
//!
//! let ids = deals.insert([FieldMap::from([("stage".to_owned(), EntityValue::Text("lead".to_owned()))])])?;
//! let lead = [EntityValue::Text("lead".to_owned())];
//! assert_eq!(board.read(|view| view.group(&lead).unwrap().len()), Some(1));
//!
//! // Dropping the card in another column writes the field that puts it there.
//! let won = [EntityValue::Text("won".to_owned())];
//! let card = Moved { record: ids[0].clone(), from: lead.to_vec() };
//! board.place(&[card], Place { group: &won, ..Place::default() })?;
//! assert_eq!(board.read(|view| view.group(&won).unwrap().len()), Some(1));
//!
//! deals.undo()?;
//! assert_eq!(board.read(|view| view.group(&lead).unwrap().len()), Some(1));
//! # Ok(())
//! # }).unwrap();
//! ```
//!
//! [`UseCollection::use_table`] adds what a table needs that people work in: a cursor, a selection, an editor, copy and
//! paste.

mod clock;
mod hooks;
mod table;
mod titles;

pub use clock::use_now;
pub use hooks::{PlaceOrWriteError, UseCollection, UseView, use_collection};
pub use table::{Editing, Outcome, Problem, Rules, UseTable};
pub use titles::Titles;

/// Everything a component with a collection needs.
pub mod prelude {
    pub use crate::{
        Editing, Outcome, PlaceOrWriteError, Problem, Rules, Titles, UseCollection, UseTable, UseView, use_collection,
        use_now,
    };
    pub use nativeview_collection::*;
}
