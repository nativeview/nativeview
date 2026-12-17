//! Unified responsive box-shape IR (`BoxShape`, `BoxShapeRes`), single-source zero-allocation
//! geometry kernel, G2 continuous corner curves ([`squircle`]), and ergonomic builders.
//!
//! Used for both `Visual::border_shape` (redefining fill, inner border, shadow, outline, child
//! overflow clip, and hit-testing) and `Visual::clip_path` (CSS `clip-path`).

pub mod builders;
mod corner;
pub mod geometry;
mod morph;
mod rect_shape;
mod polygon;
pub mod resource;
pub mod squircle;
pub mod types;

pub use builders::{Callout, Cutout, EdgeNotch};
pub use corner::superellipse_corner_cubics;
pub use geometry::{
    box_shape_contains_point, box_shape_view_contains_point, emit_box_shape, emit_box_shape_view,
};
pub use morph::{superellipse_from_half_corner, superellipse_half_corner};
pub use rect_shape::{RECT_SHAPE_WORDS, RectShape, RectShapeWords};
pub use resource::{BoxShapeRes, BoxShapeView, PolyVerticesView, ShapeCmdsView};
pub use squircle::{
    CONTINUOUS_CORNER_EXTENSION, ContinuousCornerParams, PathVerb, emit_continuous_rrect,
    rrect_contains_point,
};
pub use types::{
    BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, pct, px,
};
