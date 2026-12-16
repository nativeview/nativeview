//! Optional paint effects for a node's contents, background, and backdrop.

use nativeview_store::{NvTable, Rgba, WordEnum};

mod patch;
pub use patch::PaintEffectPatchExt;

#[cfg(feature = "style")]
mod style;
#[cfg(feature = "style")]
pub use style::TypedStylePaintExt;

/// Alpha-channel drop shadow (`filter: drop-shadow(...)` on the Web). Follows transparent image/SVG silhouettes instead of the rectangular border box.
#[derive(NvTable)]
#[nv_table(name = "nv.drop_shadow", storage = "sparse", flags = "publish")]
pub struct DropShadow {
    /// Horizontal shadow offset in logical pixels.
    #[effect(paint)]
    pub offset_x: f32,
    /// Vertical shadow offset in logical pixels.
    #[effect(paint)]
    pub offset_y: f32,
    /// Non-negative Gaussian blur radius in logical pixels.
    #[effect(paint)]
    pub blur_radius: f32,
    /// Shadow fill color (`a == 0` disables the drop shadow).
    #[effect(paint)]
    pub color: Rgba,
}

/// Repeating geometric background pattern kind.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum PatternKind {
    /// No background pattern (mask-only if `mask_end > mask_start`).
    #[default]
    None = 0,
    /// Repeating dot matrix (`radial-gradient` + `background-size`).
    Dots = 1,
    /// Repeating orthogonal line grid (`linear-gradient` horizontal + vertical + `background-size`).
    Grid = 2,
    /// Repeating diagonal stripes (`repeating-linear-gradient`).
    Stripes = 3,
    /// Repeating concentric rings (`repeating-radial-gradient`).
    Rings = 4,
}

/// Repeating geometric background pattern and/or linear gradient fade mask (`mask-image`).
#[derive(NvTable)]
#[nv_table(name = "nv.background_pattern", storage = "sparse", flags = "publish")]
pub struct BackgroundPattern {
    /// Pattern geometry kind.
    #[effect(paint)]
    pub kind: PatternKind,
    /// Pattern foreground color.
    #[effect(paint)]
    pub color: Rgba,
    /// Cell spacing / repeat period in logical pixels (`> 0`).
    #[effect(paint)]
    pub spacing: f32,
    /// Dot radius or line thickness in logical pixels (`> 0`).
    #[effect(paint)]
    pub stroke: f32,
    /// Stripe angle in CSS degrees (`0°` = bottom->top, `45°` = diagonal).
    #[effect(paint)]
    pub angle_deg: f32,
    /// Normalized horizontal center (`0.0..=1.0`, default `0.5`) for concentric rings.
    #[effect(paint)]
    #[default(0.5)]
    pub center_x: f32,
    /// Normalized vertical center (`0.0..=1.0`, default `0.5`) for concentric rings.
    #[effect(paint)]
    #[default(0.5)]
    pub center_y: f32,
    /// Linear fade mask angle in CSS degrees.
    #[effect(paint)]
    pub mask_angle_deg: f32,
    /// Normalized transparent-end stop (`0.0..=1.0`) for `mask-image`.
    #[effect(paint)]
    pub mask_start: f32,
    /// Normalized opaque-start stop (`0.0..=1.0`) for `mask-image` (`> mask_start` enables mask).
    #[effect(paint)]
    pub mask_end: f32,
}

/// Backdrop filter effects (`backdrop-filter: blur(...) saturate(...)` on the Web).
#[derive(NvTable)]
#[nv_table(name = "nv.backdrop_filter", storage = "sparse", flags = "publish")]
pub struct BackdropFilter {
    /// Gaussian blur radius in logical pixels (`<= 0` disables blur).
    #[effect(paint)]
    pub blur_radius: f32,
    /// Color saturation multiplier (`1.0` = unchanged, `1.8` = `saturate(180%)`).
    #[effect(paint)]
    #[default(1.0)]
    pub saturate: f32,
}
