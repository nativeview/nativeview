//! CSS filter lists (`filter` / `backdrop-filter`, Filter Effects Module Level 1): typed
//! [`Filter`] functions in a bounded inline [`FilterList`], lowered by [`FilterList::lower`] to a
//! chain of three primitive [`FilterStage`]s (blur, 4×5 color matrix, drop shadow) that every host
//! implements, interpolated by [`FilterList::interpolate`] with the spec's list rules, and stored
//! as the [`FilterListRes`] resource of `Visual::filter` / `Visual::backdrop_filter`.
//!
//! ```rust
//! use nativeview_tables::filter::{Filter, FilterList, FilterStage};
//!
//! let list = FilterList::from_slice(&[Filter::Grayscale(1.0), Filter::Invert(1.0), Filter::Blur(4.0)]);
//! let stages = list.lower();
//! // grayscale + invert fold into one matrix stage, followed by the blur.
//! assert_eq!(stages.len(), 2);
//! assert!(matches!(stages.as_slice()[1], FilterStage::Blur { sigma } if sigma == 4.0));
//! ```

mod interp;
mod list;
mod lower;
mod material;
mod matrix;
mod resource;

#[cfg(test)]
mod tests;

pub use list::{Filter, FilterKind, FilterList};
pub use lower::{FilterStage, FilterStages};
pub use material::{sanitize_blur_intensity, BlurMaterial};
pub use matrix::ColorMatrix;
pub use resource::{FilterListRes, FilterListView};
