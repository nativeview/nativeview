//! [`CollectionView`]: the records of a collection as a table, a list, or in a way of the app.

mod act;
mod cell;
mod column;
mod footer;
pub mod frame;
pub mod list;
mod look;
mod parts;
mod phrase;
pub mod table;
pub mod view;

pub use column::{CellContext, Column, ValueFormat};
pub use frame::{CollectionFrame, CollectionLayout, CollectionParts};
pub(crate) use frame::focus_with;
pub use look::{CollectionLook, GridLines, RowSize};
pub use phrase::{Phrase, Phrases};
pub use view::CollectionView;

/// Below this width in logical pixels, a collection is a list unless its view says something else.
pub const LIST_BELOW: f32 = 560.0;
