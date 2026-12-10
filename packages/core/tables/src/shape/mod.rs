//! Unified responsive box-shape IR (`BoxShape`, `BoxShapeRes`), single-source zero-allocation
//! geometry kernel, G2 continuous corner curves ([`squircle`]), and ergonomic builders.
//!
//! Used for both `Visual::border_shape` (redefining fill, inner border, shadow, outline, child
//! overflow clip, and hit-testing) and `Visual::clip_path` (CSS `clip-path`).

pub mod builders;
pub mod geometry;
mod polygon;
pub mod resource;
pub mod squircle;
pub mod types;

pub use builders::{Callout, Cutout, EdgeNotch};
pub use geometry::{
    box_shape_contains_point, box_shape_view_contains_point, emit_box_shape, emit_box_shape_view,
};
pub use resource::{BoxShapeRes, BoxShapeView, PolyVerticesView, ShapeCmdsView};
pub use squircle::{
    CONTINUOUS_CORNER_EXTENSION, ContinuousCornerParams, PathVerb, emit_continuous_rrect,
    rrect_contains_point,
};
pub use types::{
    BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, pct, px,
};
