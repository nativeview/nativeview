//! [`CollectionView`]: the records of a collection as a table, a list, a board, a gallery, or in a way of
//! the app.

mod act;
pub mod board;
mod cards;
mod cell;
mod column;
mod edges;
mod footer;
pub mod frame;
pub mod gallery;
mod group;
pub mod list;
mod look;
mod parts;
mod phrase;
pub mod table;
pub mod view;

pub use column::{CellContext, Column, ValueFormat};
pub use frame::{CollectionFrame, CollectionLayout, CollectionParts};
pub use look::{CollectionLook, GridLines, RowSize};
pub use phrase::{Phrase, Phrases};
pub use view::CollectionView;

/// Below this width in logical pixels, a collection is a list unless its view says something else, and a board shows one
/// stage at a time.
pub const LIST_BELOW: f32 = 560.0;
