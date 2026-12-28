//! Flat paint operations (`PaintOp`) and materialized `DisplayList` shared across software
//! rasterization, Skia GPU rendering, and oracle verification.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_store::Rgba;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{
    BlendMode, BorderStyle, CornerCurve, FadingEdgeExtents, MaskImage, ResolvedBoxBorders,
    ResolvedRing, TextAlign,
};

use crate::paragraph_arena::SceneParagraph;

/// One world-space 2D paint command materialized by [`crate::materialize_scene_display_list`].
#[derive(Debug, Clone, PartialEq)]
pub enum PaintOp {
    /// Saves a translucent layer with group opacity in `[0.0, 1.0]`.
    SaveOpacity(f32),
    /// Restores the most recently saved opacity layer.
    Restore,
    /// Pushes a CSS `mix-blend-mode` compositing group layer.
    PushBlendMode(BlendMode),
    /// Pops the most recently pushed `mix-blend-mode` compositing layer.
    PopBlendMode,
    /// Begins a CSS `mask-image` / `mask-mode` layer anchored to `rect`.
    PushMaskImage {
        /// World-space reference border box.
        rect: LayoutRect,
        /// Resolved mask image and mask mode.
        mask: MaskImage,
    },
    /// Completes and composites the most recently pushed `mask-image` layer.
    PopMaskImage,
    /// Begins a `filter` group applying `FilterStages` to everything until [`Self::PopFilter`].
    PushFilter(FilterStages),
    /// Completes and composites the most recently pushed `filter` group.
    PopFilter,
    /// Paints a `backdrop-filter` sampling behind `rect` clipped to `shape` (or `radius`/`curve`).
    PaintBackdropFilter {
        /// World-space reference border box.
        rect: LayoutRect,
        /// Corner radius in logical pixels when `shape` is `None`.
        radius: f32,
        /// Corner curve geometry (`Circular` vs `Continuous`).
        curve: CornerCurve,
        /// Optional unified box shape clipping the backdrop sample.
        shape: Option<BoxShape>,
        /// Lowered backdrop filter stage chain.
        stages: FilterStages,
    },
    /// Pushes a world-space rounded rectangle clip region.
    PushClip {
        /// World-space clip bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
    },
    /// Pushes a world-space rounded rectangle clip region with continuous squircle curve.
    PushContinuousClip {
        /// World-space clip bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
    },
    /// Pops the most recently pushed clip region.
    PopClip,
    /// Pushes a CSS `clip-path` shape clip anchored to `rect`.
    PushClipPath {
        /// World-space reference border box.
        rect: LayoutRect,
        /// Resolved clip-path basic shape.
        shape: BoxShape,
    },
    /// Pops the most recently pushed `clip-path` clip.
    PopClipPath,
    /// Pushes a `Visual::border_shape` overflow clip anchored to `rect` inset by `border_width`.
    PushBorderShapeClip {
        /// World-space reference border box.
        rect: LayoutRect,
        /// Resolved unified box shape.
        shape: BoxShape,
        /// Border width in logical pixels (insets overflow clip to inner border edge).
        border_width: f32,
    },
    /// Pops the most recently pushed `border_shape` overflow clip.
    PopBorderShapeClip,
    /// Begins a scroll fading-edge alpha-mask layer over `rect`.
    PushFadingEdge {
        /// World-space scroll viewport rectangle.
        rect: LayoutRect,
        /// Active per-edge fade extents in logical pixels.
        edges: FadingEdgeExtents,
    },
    /// Completes and composites the most recently pushed scroll fading-edge layer.
    PopFadingEdge,
    /// Pushes a 2D affine transform matrix (`[a, b, c, d, tx, ty]`).
    PushTransform {
        /// 2D affine matrix coefficients in column-major order.
        matrix: [f32; 6],
    },
    /// Pushes a 4×4 projective 3D transform matrix in column-major order.
    PushTransform3D {
        /// 4×4 projective matrix coefficients in column-major order (`m[col * 4 + row]`).
        matrix: [f32; 16],
    },
    /// Pops the most recently pushed 2D or 3D transform.
    PopTransform,
    /// Draws a CSS outset or inset box shadow.
    DrawShadow {
        /// World-space box rectangle casting the shadow.
        rect: LayoutRect,
        /// Box corner radius in logical pixels.
        radius: f32,
        /// Horizontal shadow offset in logical pixels.
        offset_x: f32,
        /// Vertical shadow offset in logical pixels.
        offset_y: f32,
        /// Gaussian blur radius in logical pixels.
        blur_radius: f32,
        /// Spread expansion radius in logical pixels.
        spread_radius: f32,
        /// Shadow RGBA color.
        color: ColorRgba,
        /// Border width (used to offset inset shadows inside the padding edge).
        border_width: f32,
        /// `true` for CSS `inset` shadows, `false` for drop shadows.
        inset: bool,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Fills a solid-color rounded rectangle.
    FillRoundedRect {
        /// World-space rectangle bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Fill RGBA color.
        color: ColorRgba,
    },
    /// Fills a rounded rectangle with a CSS linear/radial/conic gradient.
    FillRoundedRectGradient {
        /// World-space rectangle bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Resolved gradient fill description.
        gradient: BackgroundFill,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Strokes a rounded rectangle border or outline.
    StrokeRoundedRect {
        /// World-space rectangle bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Stroke width in logical pixels.
        width: f32,
        /// Stroke RGBA color.
        color: ColorRgba,
        /// Stroke pattern (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style: BorderStyle,
    },
    /// Fills a solid-color continuous squircle rounded rectangle (`CornerCurve::Continuous`).
    FillContinuousRoundedRect {
        /// World-space rectangle bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Fill RGBA color.
        color: ColorRgba,
        /// Corner curve geometry (always [`CornerCurve::Continuous`]).
        corner_curve: CornerCurve,
    },
    /// Strokes a continuous squircle rounded rectangle (`CornerCurve::Continuous`).
    StrokeContinuousRoundedRect {
        /// World-space rectangle bounds.
        rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Stroke width in logical pixels.
        width: f32,
        /// Stroke RGBA color.
        color: ColorRgba,
        /// Stroke pattern (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style: BorderStyle,
    },
    /// Fills a solid-color [`BoxShape`].
    FillShape {
        /// World-space box bounds.
        rect: LayoutRect,
        /// Resolved unified box shape.
        shape: BoxShape,
        /// Fill RGBA color.
        color: ColorRgba,
    },
    /// Fills a [`BoxShape`] with a CSS gradient fill.
    FillShapeGradient {
        /// World-space box bounds.
        rect: LayoutRect,
        /// Resolved unified box shape.
        shape: BoxShape,
        /// Resolved gradient fill description.
        gradient: BackgroundFill,
    },
    /// Strokes a [`BoxShape`] inner border (`inset_px = 0.0`) or concentric outline.
    StrokeShape {
        /// World-space box bounds.
        rect: LayoutRect,
        /// Resolved unified box shape.
        shape: BoxShape,
        /// Stroke width in logical pixels.
        width: f32,
        /// Signed concentric offset of the stroke's outer edge (`0.0` = border, `< 0.0` = outset outline).
        inset_px: f32,
        /// Stroke RGBA color.
        color: ColorRgba,
        /// Stroke pattern (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style: BorderStyle,
    },
    /// Strokes per-side borders (`Top`/`Right`/`Bottom`/`Left` widths, colors, styles).
    StrokeBoxBorders {
        /// World-space box bounds.
        rect: LayoutRect,
        /// Fallback corner radius in logical pixels.
        radius: f32,
        /// Resolved per-side borders.
        borders: ResolvedBoxBorders,
        /// Optional unified box shape (`Rect`, `Inset`, etc.).
        shape: Option<BoxShape>,
        /// Corner curve geometry (`Circular` vs `Continuous`).
        corner_curve: CornerCurve,
    },
    /// Draws a decoupled layout-neutral focus ring with optional offset band and inset mode.
    DrawFocusRing {
        /// World-space box bounds.
        rect: LayoutRect,
        /// Fallback corner radius in logical pixels.
        radius: f32,
        /// Resolved ring geometry and colors.
        ring: ResolvedRing,
        /// Optional unified box shape.
        shape: Option<BoxShape>,
        /// Corner curve geometry (`Circular` vs `Continuous`).
        corner_curve: CornerCurve,
    },
    /// Draws an outset or inset CSS box shadow matching a [`BoxShape`].
    DrawShapeShadow {
        /// World-space box rectangle casting the shadow.
        rect: LayoutRect,
        /// Resolved unified box shape.
        shape: BoxShape,
        /// Horizontal shadow offset in logical pixels.
        offset_x: f32,
        /// Vertical shadow offset in logical pixels.
        offset_y: f32,
        /// Gaussian blur radius in logical pixels.
        blur_radius: f32,
        /// Spread expansion radius in logical pixels.
        spread_radius: f32,
        /// Shadow RGBA color.
        color: ColorRgba,
        /// Border width (offsets inset shadows inside the inner border edge).
        border_width: f32,
        /// `true` for CSS `inset` shadows, `false` for drop shadows.
        inset: bool,
    },
    /// Draws a plain single-run UTF-8 text label.
    DrawText {
        /// World-space text box bounds.
        rect: LayoutRect,
        /// UTF-8 text content.
        text: String,
        /// Font size in logical pixels.
        font_size: f32,
        /// CSS numeric font weight (`100..=900`).
        font_weight: u16,
        /// Horizontal text alignment.
        text_align: TextAlign,
        /// Text RGBA color.
        color: ColorRgba,
    },
    /// Draws a rich multi-run shaped paragraph snapshot.
    DrawParagraph {
        /// World-space paragraph bounds.
        rect: LayoutRect,
        /// Shared self-contained paragraph snapshot.
        paragraph: Arc<SceneParagraph>,
    },
    /// Invokes table-system paint plugins in the `BeforeBackground` backdrop phase.
    PluginBeforeBackground {
        /// Owning node identifier.
        node_id: NodeId,
        /// World-space node border box.
        rect: LayoutRect,
        /// Node corner radius in logical pixels.
        radius: f32,
        /// Inherited foreground text color for `currentColor` plugins.
        inherited_text_color: Rgba,
        /// Monotonic plugin invalidation epoch for caching.
        plugin_epoch: u64,
        /// `true` when the node's resolved layout direction is RTL.
        is_rtl: bool,
        /// `true` when the node's resolved color scheme is dark.
        is_dark_color_scheme: bool,
    },
    /// Invokes table-system paint plugins in the `BeforeBorders` background phase.
    PluginBeforeBorders {
        /// Owning node identifier.
        node_id: NodeId,
        /// World-space node border box.
        rect: LayoutRect,
        /// Node corner radius in logical pixels.
        radius: f32,
        /// Inherited foreground text color for `currentColor` plugins.
        inherited_text_color: Rgba,
        /// Monotonic plugin invalidation epoch for caching.
        plugin_epoch: u64,
        /// `true` when the node's resolved layout direction is RTL.
        is_rtl: bool,
        /// `true` when the node's resolved color scheme is dark.
        is_dark_color_scheme: bool,
    },
    /// Invokes table-system paint plugins in the `Foreground` (Step 7) content phase.
    Plugin {
        /// Owning node identifier.
        node_id: NodeId,
        /// World-space node border box.
        rect: LayoutRect,
        /// Node corner radius in logical pixels.
        radius: f32,
        /// Inherited foreground text color for `currentColor` plugins.
        inherited_text_color: Rgba,
        /// Monotonic plugin invalidation epoch for caching.
        plugin_epoch: u64,
        /// `true` when the node's resolved layout direction is RTL.
        is_rtl: bool,
        /// `true` when the node's resolved color scheme is dark.
        is_dark_color_scheme: bool,
    },
}

/// Flat materialized sequence of world-space [`PaintOp`]s in CSS 2.1 Appendix E paint order.
#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    /// Ordered paint operations for one frame.
    pub ops: Vec<PaintOp>,
}
