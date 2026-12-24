//! Strictly `Copy` node-local paint operations ([`LocalPaintOp`]), resolved chunk typography
//! ([`ResolvedChunkText`]), and typed operation counts ([`OpCount`]).

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, ResourceId, Rgba};
use nativeview_tables::tables::{BorderStyle, CornerCurve, TextAlign};

use crate::hooks::PluginPaintPhase;

/// Resolved typography fields cached per chunk for inherited-typography stop-pruning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedChunkText {
    /// CSS numeric font weight (`100..=900`).
    pub font_weight: u16,
    /// Horizontal text alignment.
    pub text_align: TextAlign,
    /// Resolved RGBA foreground text color.
    pub text_color: ColorRgba,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Inherited `nv.res.font_variations` resource id (`ResourceId::NONE` = normal).
    pub font_variations: ResourceId,
}

impl Default for ResolvedChunkText {
    fn default() -> Self {
        Self {
            font_weight: 400,
            text_align: TextAlign::Left,
            text_color: ColorRgba::BLACK,
            font_size: 16.0,
            font_variations: ResourceId::NONE,
        }
    }
}

/// Strictly `Copy` node-local paint op (all coordinates relative to `(0, 0)` of the owning node).
///
/// Variable-length strings and gradients live in [`super::ChunkArenas`], so chunks contain zero heap
/// pointers or per-op allocations.
#[derive(Debug, Clone, Copy)]
pub enum LocalPaintOp {
    /// Draws an outset or inset CSS box shadow relative to the node's border box.
    DrawShadow {
        /// Border corner radius in logical pixels.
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
        /// Border width (offsets inset shadows inside the padding box).
        border_width: f32,
        /// `true` for CSS `inset` shadows, `false` for drop shadows.
        inset: bool,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Fills a solid-color rounded rectangle in node-local coordinates.
    FillRoundedRect {
        /// Node-local rectangle bounds.
        local_rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Fill RGBA color.
        color: ColorRgba,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Caret rectangle whose translated world coordinates snap to the physical pixel grid at
    /// replay time (`(v * scale).round() / scale`), clamped horizontally inside `[min_local_x,
    /// max_local_x]` so snapped carets never overhang their clip box.
    FillSnappedRect {
        /// Node-local caret rectangle bounds.
        local_rect: LayoutRect,
        /// Minimum allowed node-local X coordinate after snapping.
        min_local_x: f32,
        /// Maximum allowed node-local X coordinate after snapping.
        max_local_x: f32,
        /// Caret fill RGBA color.
        color: ColorRgba,
    },
    /// Fills a rounded rectangle using a gradient stored in [`super::ChunkArenas::grad_arena`].
    FillRoundedRectGradient {
        /// Node-local rectangle bounds.
        local_rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Index into [`super::ChunkArenas::grad_arena`].
        gradient_idx: u32,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Strokes a rounded rectangle border or outline in node-local coordinates.
    StrokeRoundedRect {
        /// Node-local stroke rectangle bounds.
        local_rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Stroke width in logical pixels.
        width: f32,
        /// Stroke RGBA color.
        color: ColorRgba,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
        /// Stroke pattern (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style: BorderStyle,
    },
    /// Fills a solid-color [`nativeview_tables::shape::BoxShape`] stored in [`super::ChunkArenas::shape_arena`].
    FillShape {
        /// Node-local box bounds.
        local_rect: LayoutRect,
        /// Index into [`super::ChunkArenas::shape_arena`].
        shape_idx: u32,
        /// Fill RGBA color.
        color: ColorRgba,
    },
    /// Fills a [`nativeview_tables::shape::BoxShape`] using a gradient in [`super::ChunkArenas::grad_arena`].
    FillShapeGradient {
        /// Node-local box bounds.
        local_rect: LayoutRect,
        /// Index into [`super::ChunkArenas::shape_arena`].
        shape_idx: u32,
        /// Index into [`super::ChunkArenas::grad_arena`].
        gradient_idx: u32,
    },
    /// Strokes a [`nativeview_tables::shape::BoxShape`] inner border (`inset_px = 0.0`) or
    /// concentric outline (`inset_px = -(outline_offset + outline_width)`).
    StrokeShape {
        /// Node-local box bounds.
        local_rect: LayoutRect,
        /// Index into [`super::ChunkArenas::shape_arena`].
        shape_idx: u32,
        /// Stroke thickness in logical pixels (inward from `inset_px` to `inset_px + width`).
        width: f32,
        /// Signed concentric offset of the stroke's outer edge (`0.0` = border, `< 0.0` = outset outline).
        inset_px: f32,
        /// Stroke RGBA color.
        color: ColorRgba,
        /// Stroke pattern (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style: BorderStyle,
    },
    /// Strokes per-side borders from [`super::ChunkArenas::box_borders_arena`].
    StrokeBoxBorders {
        /// Node-local box bounds.
        local_rect: LayoutRect,
        /// Uniform fallback corner radius in logical pixels.
        radius: f32,
        /// Index into [`super::ChunkArenas::box_borders_arena`].
        borders_idx: u32,
        /// Optional index into [`super::ChunkArenas::shape_arena`] (`u32::MAX` when unset).
        shape_idx: u32,
        /// Corner curve geometry (`Circular` vs `Continuous`).
        corner_curve: CornerCurve,
    },
    /// Paints a decoupled layout-neutral focus ring from [`super::ChunkArenas::box_borders_arena`].
    DrawFocusRing {
        /// Node-local box bounds.
        local_rect: LayoutRect,
        /// Uniform fallback corner radius in logical pixels.
        radius: f32,
        /// Index into [`super::ChunkArenas::box_borders_arena`].
        borders_idx: u32,
        /// Optional index into [`super::ChunkArenas::shape_arena`] (`u32::MAX` when unset).
        shape_idx: u32,
        /// Corner curve geometry (`Circular` vs `Continuous`).
        corner_curve: CornerCurve,
    },
    /// Draws an outset or inset CSS box shadow matching a [`nativeview_tables::shape::BoxShape`].
    DrawShapeShadow {
        /// Index into [`super::ChunkArenas::shape_arena`].
        shape_idx: u32,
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
    /// Pushes a node-local rounded clip rectangle (e.g. for inner text clipping).
    PushLocalClip {
        /// Node-local clip rectangle bounds.
        local_rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Corner curve geometry (`Circular` arc vs `Continuous` squircle).
        corner_curve: CornerCurve,
    },
    /// Pops the most recently pushed node-local clip rectangle.
    PopLocalClip,
    /// Draws a plain single-run UTF-8 string stored in [`super::ChunkArenas::str_arena`].
    DrawText {
        /// Node-local text layout bounds.
        local_rect: LayoutRect,
        /// Byte offset into [`super::ChunkArenas::str_arena`].
        str_off: u32,
        /// UTF-8 byte length within [`super::ChunkArenas::str_arena`].
        str_len: u32,
        /// Font size in logical pixels.
        font_size: f32,
        /// CSS numeric font weight (`100..=900`).
        font_weight: u16,
        /// Horizontal text alignment.
        text_align: TextAlign,
        /// Text RGBA color.
        color: ColorRgba,
    },
    /// Rich multi-run (or styled/decorated/focused) paragraph backed by [`super::ChunkArenas::paragraphs`].
    DrawParagraph {
        /// Node-local paragraph layout bounds.
        local_rect: LayoutRect,
        /// Slot index into [`super::ChunkArenas::paragraphs`].
        para_slot: u32,
        /// Content + styling + focus hash for renderer text-blob caching.
        paint_hash: u64,
    },
    /// Placeholder invoking table-system paint plugins for `node_id` during `phase`.
    Plugin {
        /// Owning node identifier.
        node_id: NodeId,
        /// Node-local border-box rectangle.
        local_rect: LayoutRect,
        /// Corner radius in logical pixels.
        radius: f32,
        /// Inherited foreground text color for `currentColor` plugins.
        inherited_text_color: Rgba,
        /// Monotonic plugin invalidation epoch for caching.
        plugin_epoch: u64,
        /// Paint phase relative to borders and text.
        phase: PluginPaintPhase,
        /// `true` when the node's resolved layout direction is RTL.
        is_rtl: bool,
        /// `true` when the node's resolved color scheme is dark.
        is_dark_color_scheme: bool,
    },
}

/// Strongly-typed count of [`LocalPaintOp`] entries in a node chunk slice (zero-cost `u32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpCount(pub u32);

impl OpCount {
    /// Zero operations.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` operation count.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the operation count widened to `usize`.
    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

const _: () = assert!(std::mem::size_of::<LocalPaintOp>() == 40);
