//! Single-source zero-allocation geometry kernel, G2 continuous corner curves ([`squircle`]),
//! corner-shape morphing ([`morph`]), and ergonomic high-level builders (`Cutout`, `EdgeNotch`,
//! `Callout`) for [`nativeview_tables::shape::BoxShape`].
//!
//! Used for both `Visual::border_shape` (redefining fill, inner border, shadow, outline, child
//! overflow clip, and hit-testing) and `Visual::clip_path` (CSS `clip-path`).

pub mod builders;
mod corner;
pub mod dash;
pub mod geometry;
pub mod morph;
mod polygon;
pub mod shadow;
pub mod squircle;

pub use builders::{BoxShapeExt, BoxShapeViewExt, Callout, Cutout, EdgeNotch};
pub use corner::superellipse_corner_cubics;
pub use dash::{ResolvedDash, box_shape_perimeter, resolve_dash_pattern, rrect_perimeter};
pub use geometry::{
    box_shape_contains_point, box_shape_view_contains_point, emit_box_shape, emit_box_shape_view,
    mask_image_view_contains_point, rect_shape_contains_point, resolve_circle_radius_px,
};
pub use morph::{
    CornerKindExt, ShapeLerp, lerp_box_shape, superellipse_from_half_corner,
    superellipse_half_corner,
};
pub use shadow::{
    InsetGeometry, MAX_BLUR_SIGMA, OuterShadowGeometry, linear_ctm_scales, physical_blur_sigma,
    resolve_inset_geometry, resolve_outer_shadow_geometry,
};
pub use squircle::{
    CONTINUOUS_CORNER_EXTENSION, ContinuousCornerParams, PathVerb, emit_continuous_rrect,
    rrect_contains_point,
};
