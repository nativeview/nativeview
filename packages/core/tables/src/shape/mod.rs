//! Minimal responsive box-shape IR (`BoxShape`, `RectShape`) and flat wire codec (`BoxShapeRes`,
//! `BoxShapeView`) for `Visual::border_shape` and `Visual::clip_path`.
//!
//! Geometry emission, G2 squircle curves, hit-testing, corner morphing, and high-level
//! `Cutout`/`EdgeNotch`/`Callout` lowering live in `nativeview_engine::shape`.

mod ctor;
mod rect;
pub mod resource;
pub mod types;
mod view;

pub use rect::{RECT_SHAPE_WORDS, RectShape, RectShapeWords};
pub use resource::BoxShapeRes;
pub use view::{BoxShapeView, PolyVerticesView, ShapeCmdsView};
pub use types::{
    BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, ShapeFillRule,
    ShapePath, pct, px,
};
