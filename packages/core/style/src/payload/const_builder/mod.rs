//! Compile-time (`const fn`) [`ConstStyleBuilder`] for emitting AOT [`super::ConstPackedStyle`]
//! descriptors directly from `tw!`, `class: "..."`, and `recipe!` without duplicating a single
//! `NvTable` word index, shift, or bitmask.

mod paint;

use nativeview_abi::FlexDirection;
use nativeview_store::{
    ConstPatchBuf, GridLine, Length, NvTable, Prop, Rgba, ScalarField, SemanticColorSlot,
};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, ContainerType, Direction, Display, FlexWrap, GridAutoFlow, GridItem,
    GridLayout, JustifyContent, Layout, Position, ScrollSnapAlign, ScrollSnapStop,
};

use crate::mask::overrides::{
    ExtraOverrideMask, OVERRIDE_FLEX_WRAP, OVERRIDE_SCROLL_SNAP_ALIGN, OVERRIDE_SCROLL_SNAP_STOP,
};
use crate::mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION,
    E_DISPLAY, E_FLEX_BASIS, E_GRID_AUTO_FLOW, E_GRID_COL_ITEM, E_GRID_ROW_ITEM, E_INSET_BOTTOM,
    E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_MAR_INLINE_END, E_MAR_INLINE_START, E_ORDER,
    E_PAD_INLINE_END, E_PAD_INLINE_START, E_POSITION, E_ROW_GAP, L_ALIGN_ITEMS, L_ALIGN_SELF,
    L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT,
    L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT, L_MAX_WIDTH, L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM,
    L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_WIDTH,
};

/// Compile-time (`const fn`) style builder pairing [`ConstPatchBuf`] with exact override/clear
/// masks so rustc evaluates pure-scalar and semantic-color styles into flat `.rodata` slices.
#[derive(Debug, Clone, Copy)]
pub struct ConstStyleBuilder {
    pub(super) buf: ConstPatchBuf,
    pub(super) layout_mask: LayoutMask,
    pub(super) style_mask: StyleMask,
    pub(super) layout_ext_mask: LayoutExtMask,
    pub(super) extra_mask: ExtraOverrideMask,
}

#[inline(always)]
pub(super) const fn set_prop<T: NvTable, V: ScalarField>(
    buf: ConstPatchBuf,
    prop: Prop<T, V>,
    bits: u32,
) -> ConstPatchBuf {
    buf.set_scalar_raw(
        T::DESC.key,
        prop.word(),
        prop.shift(),
        prop.mask(),
        bits,
        prop.explicit_bit(),
    )
}

#[inline(always)]
pub(super) const fn set_wide_opt<T: NvTable, V: ScalarField>(
    buf: ConstPatchBuf,
    prop: Prop<T, V>,
    present: bool,
    bits: u32,
) -> ConstPatchBuf {
    buf.set_wide_opt_raw(
        T::DESC.key,
        prop.word(),
        prop.shift(),
        prop.mask(),
        prop.val_word(),
        present,
        bits,
        prop.explicit_bit(),
    )
}

#[inline(always)]
pub(super) const fn set_sem<T: NvTable>(
    buf: ConstPatchBuf,
    prop: Prop<T, Rgba>,
    slot: SemanticColorSlot,
) -> ConstPatchBuf {
    buf.set_semantic_color_raw(T::DESC.key, prop.word(), slot, prop.explicit_bit())
}

#[inline(always)]
pub(super) const fn sanitize_f32(v: f32) -> f32 {
    let max = nativeview_abi::num::MAX_STYLE_SCALAR;
    if !v.is_finite() {
        0.0
    } else if v > max {
        max
    } else if v < -max {
        -max
    } else {
        v
    }
}

#[inline(always)]
pub(super) const fn sanitize_non_neg(v: f32) -> f32 {
    let s = sanitize_f32(v);
    if s < 0.0 { 0.0 } else { s }
}

impl ConstStyleBuilder {
    /// Creates an empty [`ConstStyleBuilder`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: ConstPatchBuf::new(),
            layout_mask: LayoutMask::EMPTY,
            style_mask: StyleMask::EMPTY,
            layout_ext_mask: LayoutExtMask::EMPTY,
            extra_mask: ExtraOverrideMask::EMPTY,
        }
    }

    /// Exact encoded `u32` word length for [`Self::write_into`].
    #[inline]
    pub const fn word_len(&self) -> usize {
        self.buf.word_len()
    }

    /// Encodes all staged operations into a flat canonical `[u32; N]` slice.
    #[inline]
    pub const fn write_into<const N: usize>(&self) -> [u32; N] {
        self.buf.write_into::<N>()
    }

    /// Returns the accumulated core `LayoutMask` bits.
    #[inline]
    pub const fn layout_mask(&self) -> u32 {
        self.layout_mask.bits()
    }

    /// Returns the accumulated core `StyleMask` bits.
    #[inline]
    pub const fn style_mask(&self) -> u32 {
        self.style_mask.bits()
    }

    /// Returns the accumulated `LayoutExtMask` bits.
    #[inline]
    pub const fn layout_ext_mask(&self) -> u32 {
        self.layout_ext_mask.bits()
    }

    /// Returns the accumulated `OVERRIDE_*` extra bits.
    #[inline]
    pub const fn extra_mask(&self) -> u64 {
        self.extra_mask.bits()
    }

    // ---- Layout ----

    /// Sets `Layout::DISPLAY`.
    pub const fn display(mut self, v: Display) -> Self {
        self.buf = set_prop(self.buf, Layout::DISPLAY, v as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_DISPLAY);
        self
    }

    /// Sets `Layout::POSITION`.
    pub const fn position(mut self, v: Position) -> Self {
        self.buf = set_prop(self.buf, Layout::POSITION, v as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_POSITION);
        self
    }

    /// Sets `Layout::WIDTH`.
    pub const fn width(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::WIDTH, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_WIDTH);
        self
    }

    /// Sets `Layout::HEIGHT`.
    pub const fn height(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::HEIGHT, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_HEIGHT);
        self
    }

    /// Sets `Layout::MIN_WIDTH`.
    pub const fn min_width(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::MIN_WIDTH, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_MIN_WIDTH);
        self
    }

    /// Sets `Layout::MIN_HEIGHT`.
    pub const fn min_height(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::MIN_HEIGHT, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_MIN_HEIGHT);
        self
    }

    /// Sets `Layout::MAX_WIDTH`.
    pub const fn max_width(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::MAX_WIDTH, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_MAX_WIDTH);
        self
    }

    /// Sets `Layout::MAX_HEIGHT`.
    pub const fn max_height(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::MAX_HEIGHT, v.0);
        self.layout_mask = self.layout_mask.or_bits(L_MAX_HEIGHT);
        self
    }

    /// Sets `Layout::FLEX_DIRECTION`.
    pub const fn flex_direction(mut self, v: FlexDirection) -> Self {
        self.buf = set_prop(self.buf, Layout::FLEX_DIRECTION, v as u32);
        self.layout_mask = self.layout_mask.or_bits(L_FLEX_DIR);
        self
    }

    /// Sets `Layout::FLEX_WRAP`.
    pub const fn flex_wrap(mut self, v: FlexWrap) -> Self {
        self.buf = set_prop(self.buf, Layout::FLEX_WRAP, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_FLEX_WRAP);
        self
    }

    /// Sets `Layout::FLEX_GROW`.
    pub const fn flex_grow(mut self, v: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::FLEX_GROW, sanitize_non_neg(v).to_bits());
        self.layout_mask = self.layout_mask.or_bits(L_FLEX_GROW);
        self
    }

    /// Sets `Layout::FLEX_SHRINK`.
    pub const fn flex_shrink(mut self, v: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::FLEX_SHRINK, sanitize_non_neg(v).to_bits());
        self.layout_mask = self.layout_mask.or_bits(L_FLEX_SHRINK);
        self
    }

    /// Sets `Layout::FLEX_BASIS`.
    pub const fn flex_basis(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::FLEX_BASIS, v.0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_FLEX_BASIS);
        self
    }

    /// Sets `Layout::JUSTIFY_CONTENT`.
    pub const fn justify_content(mut self, v: JustifyContent) -> Self {
        self.buf = set_prop(self.buf, Layout::JUSTIFY_CONTENT, v as u32);
        self.layout_mask = self.layout_mask.or_bits(L_JUSTIFY);
        self
    }

    /// Sets `Layout::ALIGN_ITEMS`.
    pub const fn align_items(mut self, v: AlignItems) -> Self {
        self.buf = set_prop(self.buf, Layout::ALIGN_ITEMS, v as u32);
        self.layout_mask = self.layout_mask.or_bits(L_ALIGN_ITEMS);
        self
    }

    /// Sets `Layout::ALIGN_SELF`.
    pub const fn align_self(mut self, v: AlignSelf) -> Self {
        self.buf = set_prop(self.buf, Layout::ALIGN_SELF, v as u32);
        self.layout_mask = self.layout_mask.or_bits(L_ALIGN_SELF);
        self
    }

    /// Sets both `Layout::ROW_GAP` and `Layout::COLUMN_GAP`.
    pub const fn gap(mut self, px: f32) -> Self {
        let g = Length::points(sanitize_non_neg(px));
        self.buf = set_prop(self.buf, Layout::ROW_GAP, g.0);
        self.buf = set_prop(self.buf, Layout::COLUMN_GAP, g.0);
        self.layout_mask = self.layout_mask.or_bits(L_GAP);
        self
    }

    /// Sets `Layout::ROW_GAP`.
    pub const fn row_gap(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::ROW_GAP, Length::points(sanitize_non_neg(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_ROW_GAP);
        self
    }

    /// Sets `Layout::COLUMN_GAP`.
    pub const fn column_gap(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::COLUMN_GAP, Length::points(sanitize_non_neg(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_COL_GAP);
        self
    }

    /// Sets `Layout::PADDING_TOP`.
    pub const fn padding_top(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_TOP, Length::points(sanitize_non_neg(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_PAD_TOP);
        self
    }

    /// Sets `Layout::PADDING_RIGHT` (clearing logical inline padding mode to match `TypedStyle`).
    pub const fn padding_right(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_INLINE_LOGICAL, 0);
        self.buf = set_prop(self.buf, Layout::PADDING_RIGHT, Length::points(sanitize_non_neg(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_PAD_RIGHT);
        self
    }

    /// Sets `Layout::PADDING_BOTTOM`.
    pub const fn padding_bottom(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_BOTTOM, Length::points(sanitize_non_neg(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_PAD_BOTTOM);
        self
    }

    /// Sets `Layout::PADDING_LEFT` (clearing logical inline padding mode to match `TypedStyle`).
    pub const fn padding_left(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_INLINE_LOGICAL, 0);
        self.buf = set_prop(self.buf, Layout::PADDING_LEFT, Length::points(sanitize_non_neg(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_PAD_LEFT);
        self
    }

    /// Sets uniform padding on all four edges.
    pub const fn padding(self, px: f32) -> Self {
        self.padding_top(px).padding_right(px).padding_bottom(px).padding_left(px)
    }

    /// Sets logical inline-start padding (`ps-*`).
    pub const fn padding_inline_start(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_INLINE_LOGICAL, 1);
        self.buf = set_prop(self.buf, Layout::PADDING_LEFT, Length::points(sanitize_non_neg(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_PAD_INLINE_START);
        self
    }

    /// Sets logical inline-end padding (`pe-*`).
    pub const fn padding_inline_end(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::PADDING_INLINE_LOGICAL, 1);
        self.buf = set_prop(self.buf, Layout::PADDING_RIGHT, Length::points(sanitize_non_neg(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_PAD_INLINE_END);
        self
    }

    /// Sets `Layout::MARGIN_TOP`.
    pub const fn margin_top(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_TOP, Length::points(sanitize_f32(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_MAR_TOP);
        self
    }

    /// Sets `Layout::MARGIN_RIGHT` (clearing logical inline margin mode to match `TypedStyle`).
    pub const fn margin_right(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_INLINE_LOGICAL, 0);
        self.buf = set_prop(self.buf, Layout::MARGIN_RIGHT, Length::points(sanitize_f32(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_MAR_RIGHT);
        self
    }

    /// Sets `Layout::MARGIN_BOTTOM`.
    pub const fn margin_bottom(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_BOTTOM, Length::points(sanitize_f32(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_MAR_BOTTOM);
        self
    }

    /// Sets `Layout::MARGIN_LEFT` (clearing logical inline margin mode to match `TypedStyle`).
    pub const fn margin_left(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_INLINE_LOGICAL, 0);
        self.buf = set_prop(self.buf, Layout::MARGIN_LEFT, Length::points(sanitize_f32(px)).0);
        self.layout_mask = self.layout_mask.or_bits(L_MAR_LEFT);
        self
    }

    /// Sets logical inline-start margin (`ms-*`).
    pub const fn margin_inline_start(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_INLINE_LOGICAL, 1);
        self.buf = set_prop(self.buf, Layout::MARGIN_LEFT, Length::points(sanitize_f32(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_MAR_INLINE_START);
        self
    }

    /// Sets logical inline-end margin (`me-*`).
    pub const fn margin_inline_end(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Layout::MARGIN_INLINE_LOGICAL, 1);
        self.buf = set_prop(self.buf, Layout::MARGIN_RIGHT, Length::points(sanitize_f32(px)).0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_MAR_INLINE_END);
        self
    }

    /// Sets `Layout::INSET_TOP`.
    pub const fn inset_top(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::INSET_TOP, v.0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_INSET_TOP);
        self
    }

    /// Sets `Layout::INSET_RIGHT`.
    pub const fn inset_right(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::INSET_RIGHT, v.0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_INSET_RIGHT);
        self
    }

    /// Sets `Layout::INSET_BOTTOM`.
    pub const fn inset_bottom(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::INSET_BOTTOM, v.0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_INSET_BOTTOM);
        self
    }

    /// Sets `Layout::INSET_LEFT`.
    pub const fn inset_left(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Layout::INSET_LEFT, v.0);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_INSET_LEFT);
        self
    }

    /// Sets `Layout::ASPECT_RATIO`.
    pub const fn aspect_ratio(mut self, ratio: f32) -> Self {
        let r = sanitize_non_neg(ratio);
        self.buf = set_wide_opt(self.buf, Layout::ASPECT_RATIO, r > 0.0, r.to_bits());
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_ASPECT_RATIO);
        self
    }

    /// Sets `Layout::DIRECTION`.
    pub const fn direction(mut self, dir: Direction) -> Self {
        self.buf = set_prop(self.buf, Layout::DIRECTION, dir as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_DIRECTION);
        self
    }

    /// Sets `Layout::CONTAINER_TYPE`.
    pub const fn container_type(mut self, v: ContainerType) -> Self {
        self.buf = set_prop(self.buf, Layout::CONTAINER_TYPE, v as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_CONTAINER_TYPE);
        self
    }

    /// Sets `Layout::ORDER`.
    pub const fn order(mut self, v: i32) -> Self {
        self.buf = set_prop(self.buf, Layout::ORDER, v as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_ORDER);
        self
    }

    /// Sets `Layout::SCROLL_SNAP_ALIGN`.
    pub const fn scroll_snap_align(mut self, v: ScrollSnapAlign) -> Self {
        self.buf = set_prop(self.buf, Layout::SCROLL_SNAP_ALIGN, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_SCROLL_SNAP_ALIGN);
        self
    }

    /// Sets `Layout::SCROLL_SNAP_STOP`.
    pub const fn scroll_snap_stop(mut self, v: ScrollSnapStop) -> Self {
        self.buf = set_prop(self.buf, Layout::SCROLL_SNAP_STOP, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_SCROLL_SNAP_STOP);
        self
    }

    // ---- Grid scalars ----

    /// Sets `GridItem::COLUMN_START`.
    pub const fn grid_column_start(mut self, v: GridLine) -> Self {
        self.buf = set_prop(self.buf, GridItem::COLUMN_START, v.to_word());
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_GRID_COL_ITEM);
        self
    }

    /// Sets `GridItem::COLUMN_END`.
    pub const fn grid_column_end(mut self, v: GridLine) -> Self {
        self.buf = set_prop(self.buf, GridItem::COLUMN_END, v.to_word());
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_GRID_COL_ITEM);
        self
    }

    /// Sets `GridItem::ROW_START`.
    pub const fn grid_row_start(mut self, v: GridLine) -> Self {
        self.buf = set_prop(self.buf, GridItem::ROW_START, v.to_word());
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_GRID_ROW_ITEM);
        self
    }

    /// Sets `GridItem::ROW_END`.
    pub const fn grid_row_end(mut self, v: GridLine) -> Self {
        self.buf = set_prop(self.buf, GridItem::ROW_END, v.to_word());
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_GRID_ROW_ITEM);
        self
    }

    /// Sets `GridLayout::AUTO_FLOW`.
    pub const fn grid_auto_flow(mut self, v: GridAutoFlow) -> Self {
        self.buf = set_prop(self.buf, GridLayout::AUTO_FLOW, v as u32);
        self.layout_ext_mask = self.layout_ext_mask.or_bits(E_GRID_AUTO_FLOW);
        self
    }
}

impl Default for ConstStyleBuilder {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
