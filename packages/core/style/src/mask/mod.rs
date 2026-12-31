//! Typed field-presence bitmasks ([`LayoutMask`], [`StyleMask`], [`LayoutExtMask`]).

pub(crate) mod overrides;
pub use overrides::ExtraOverrideMask;
pub(crate) use overrides::{OVERRIDE_MASK_IMAGE, OVERRIDE_MIX_BLEND_MODE};

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

/// Typed bitmask tracking [`nativeview_engine::LayoutSnapshot`] fields set on a [`crate::TypedStyle`]
/// or overridden by a standalone layout modifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LayoutMask(u32);

impl LayoutMask {
    /// Empty mask with no layout fields set.
    pub const EMPTY: Self = Self(0);

    /// Wraps raw `L_*` bit flags into a [`LayoutMask`].
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Returns the raw `u32` bit flags.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` if no layout bits are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if every bit in `bits` is set in `self`.
    #[inline]
    pub const fn contains(self, bits: u32) -> bool {
        (self.0 & bits) == bits
    }

    /// Returns `true` if any bit in `bits` is set in `self`.
    #[inline]
    pub const fn intersects(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

    /// Returns `self` with `bits` set.
    #[inline]
    pub const fn or_bits(self, bits: u32) -> Self {
        Self(self.0 | bits)
    }

    /// Returns `self` with every bit present in `mask` cleared.
    #[inline]
    pub const fn without(self, mask: Self) -> Self {
        Self(self.0 & !mask.0)
    }
}

impl BitOr for LayoutMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOr<u32> for LayoutMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: u32) -> Self {
        Self(self.0 | rhs)
    }
}

impl BitOrAssign for LayoutMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitOrAssign<u32> for LayoutMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: u32) {
        self.0 |= rhs;
    }
}

impl BitAnd for LayoutMask {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for LayoutMask {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitAndAssign<u32> for LayoutMask {
    #[inline]
    fn bitand_assign(&mut self, rhs: u32) {
        self.0 &= rhs;
    }
}

impl Not for LayoutMask {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// Typed bitmask tracking [`nativeview_engine::VisualSnapshot`] fields set on a [`crate::TypedStyle`]
/// or overridden by a standalone visual/typography modifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StyleMask(u32);

impl StyleMask {
    /// Empty mask with no visual or typography scalar fields set.
    pub const EMPTY: Self = Self(0);

    /// Wraps raw `S_*` bit flags into a [`StyleMask`].
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Returns the raw `u32` bit flags.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` if no visual/typography bits are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if every bit in `bits` is set in `self`.
    #[inline]
    pub const fn contains(self, bits: u32) -> bool {
        (self.0 & bits) == bits
    }

    /// Returns `true` if any bit in `bits` is set in `self`.
    #[inline]
    pub const fn intersects(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

    /// Returns `self` with `bits` set.
    #[inline]
    pub const fn or_bits(self, bits: u32) -> Self {
        Self(self.0 | bits)
    }

    /// Returns `self` with every bit present in `mask` cleared.
    #[inline]
    pub const fn without(self, mask: Self) -> Self {
        Self(self.0 & !mask.0)
    }
}

impl BitOr for StyleMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOr<u32> for StyleMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: u32) -> Self {
        Self(self.0 | rhs)
    }
}

impl BitOrAssign for StyleMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitOrAssign<u32> for StyleMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: u32) {
        self.0 |= rhs;
    }
}

impl BitAnd for StyleMask {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for StyleMask {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for StyleMask {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// Typed bitmask tracking [`nativeview_tables::layout_ext::LayoutExt`] fields set on a
/// [`crate::TypedStyle`] or overridden by a standalone extended-layout modifier (such as `.display`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LayoutExtMask(u32);

impl LayoutExtMask {
    /// Empty mask with no extended layout fields set.
    pub const EMPTY: Self = Self(0);

    /// Wraps raw `E_*` bit flags into a [`LayoutExtMask`].
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Returns the raw `u32` bit flags.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` if no extended layout bits are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if every bit in `bits` is set in `self`.
    #[inline]
    pub const fn contains(self, bits: u32) -> bool {
        (self.0 & bits) == bits
    }

    /// Returns `true` if any bit in `bits` is set in `self`.
    #[inline]
    pub const fn intersects(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

    /// Returns `self` with `bits` set.
    #[inline]
    pub const fn or_bits(self, bits: u32) -> Self {
        Self(self.0 | bits)
    }

    /// Returns `self` with every bit present in `mask` cleared.
    #[inline]
    pub const fn without(self, mask: Self) -> Self {
        Self(self.0 & !mask.0)
    }
}

impl BitOr for LayoutExtMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOr<u32> for LayoutExtMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: u32) -> Self {
        Self(self.0 | rhs)
    }
}

impl BitOrAssign for LayoutExtMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitOrAssign<u32> for LayoutExtMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: u32) {
        self.0 |= rhs;
    }
}

impl BitAnd for LayoutExtMask {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for LayoutExtMask {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitAndAssign<u32> for LayoutExtMask {
    #[inline]
    fn bitand_assign(&mut self, rhs: u32) {
        self.0 &= rhs;
    }
}

impl Not for LayoutExtMask {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// `LayoutMask` bit for `width`.
pub const L_WIDTH: u32 = 1 << 0;
/// `LayoutMask` bit for `height`.
pub const L_HEIGHT: u32 = 1 << 1;
/// `LayoutMask` bit for `min_width`.
pub const L_MIN_WIDTH: u32 = 1 << 2;
/// `LayoutMask` bit for `min_height`.
pub const L_MIN_HEIGHT: u32 = 1 << 3;
/// `LayoutMask` bit for `max_width`.
pub const L_MAX_WIDTH: u32 = 1 << 4;
/// `LayoutMask` bit for `max_height`.
pub const L_MAX_HEIGHT: u32 = 1 << 5;
/// `LayoutMask` bit for `flex_direction`.
pub const L_FLEX_DIR: u32 = 1 << 6;
/// `LayoutMask` bit for `justify_content`.
pub const L_JUSTIFY: u32 = 1 << 7;
/// `LayoutMask` bit for `align_items`.
pub const L_ALIGN_ITEMS: u32 = 1 << 8;
/// `LayoutMask` bit for `align_self`.
pub const L_ALIGN_SELF: u32 = 1 << 9;
/// `LayoutMask` bit for `flex_grow`.
pub const L_FLEX_GROW: u32 = 1 << 10;
/// `LayoutMask` bit for `flex_shrink`.
pub const L_FLEX_SHRINK: u32 = 1 << 11;
/// `LayoutMask` bit for `gap`.
pub const L_GAP: u32 = 1 << 12;
/// `LayoutMask` bit for `padding.top`.
pub const L_PAD_TOP: u32 = 1 << 13;
/// `LayoutMask` bit for `padding.right`.
pub const L_PAD_RIGHT: u32 = 1 << 14;
/// `LayoutMask` bit for `padding.bottom`.
pub const L_PAD_BOTTOM: u32 = 1 << 15;
/// `LayoutMask` bit for `padding.left`.
pub const L_PAD_LEFT: u32 = 1 << 16;
/// `LayoutMask` bit for `margin.top`.
pub const L_MAR_TOP: u32 = 1 << 17;
/// `LayoutMask` bit for `margin.right`.
pub const L_MAR_RIGHT: u32 = 1 << 18;
/// `LayoutMask` bit for `margin.bottom`.
pub const L_MAR_BOTTOM: u32 = 1 << 19;
/// `LayoutMask` bit for `margin.left`.
pub const L_MAR_LEFT: u32 = 1 << 20;

/// Combined `LayoutMask` bits for all four padding edges.
pub const L_PAD_ALL: u32 = L_PAD_TOP | L_PAD_RIGHT | L_PAD_BOTTOM | L_PAD_LEFT;
/// Combined `LayoutMask` bits for horizontal (`left | right`) padding.
pub const L_PAD_X: u32 = L_PAD_LEFT | L_PAD_RIGHT;
/// Combined `LayoutMask` bits for vertical (`top | bottom`) padding.
pub const L_PAD_Y: u32 = L_PAD_TOP | L_PAD_BOTTOM;
/// Combined `LayoutMask` bits for all four margin edges.
pub const L_MAR_ALL: u32 = L_MAR_TOP | L_MAR_RIGHT | L_MAR_BOTTOM | L_MAR_LEFT;
/// Combined `LayoutMask` bits for horizontal (`left | right`) margin.
pub const L_MAR_X: u32 = L_MAR_LEFT | L_MAR_RIGHT;
/// Combined `LayoutMask` bits for vertical (`top | bottom`) margin.
pub const L_MAR_Y: u32 = L_MAR_TOP | L_MAR_BOTTOM;

/// `StyleMask` bit for `Visual::background`.
pub const S_BG: u32 = 1 << 0;
/// `StyleMask` bit for `Visual::border_color`.
pub const S_BORDER_COLOR: u32 = 1 << 1;
/// `StyleMask` bit for `Visual::border_width`.
pub const S_BORDER_WIDTH: u32 = 1 << 2;
/// `StyleMask` bit for `Visual::border_radius`.
pub const S_BORDER_RADIUS: u32 = 1 << 3;
/// `StyleMask` bit for `Visual::opacity`.
pub const S_OPACITY: u32 = 1 << 4;
/// `StyleMask` bit for `Visual::z_index`.
pub const S_Z_INDEX: u32 = 1 << 5;
/// `StyleMask` bit for `Typography::color`.
pub const S_TEXT_COLOR: u32 = 1 << 6;
/// `StyleMask` bit for `Typography::font_size`.
pub const S_FONT_SIZE: u32 = 1 << 7;
/// `StyleMask` bit for `Visual::outline_color`.
pub const S_OUTLINE_COLOR: u32 = 1 << 8;
/// `StyleMask` bit for `Visual::outline_width`.
pub const S_OUTLINE_WIDTH: u32 = 1 << 9;
/// `StyleMask` bit for `Visual::outline_offset`.
pub const S_OUTLINE_OFFSET: u32 = 1 << 10;
/// `StyleMask` bit for `Visual::corner_curve`.
pub const S_CORNER_CURVE: u32 = 1 << 11;
/// `StyleMask` bit for `Visual::color_scheme`.
pub const S_COLOR_SCHEME: u32 = 1 << 12;
/// `StyleMask` bit for `Visual::corner_shape`.
pub const S_CORNER_SHAPE: u32 = 1 << 13;
/// `StyleMask` bit for `Visual::border_style`.
pub const S_BORDER_STYLE: u32 = 1 << 14;
/// `StyleMask` bit for `Visual::outline_style`.
pub const S_OUTLINE_STYLE: u32 = 1 << 15;
/// `StyleMask` bit for `Visual::corners_logical`.
pub const S_CORNERS_LOGICAL: u32 = 1 << 16;
/// `StyleMask` bit for `Visual::corner_radius_mode`.
pub const S_CORNER_RADIUS_MODE: u32 = 1 << 17;
/// `StyleMask` bit for `Visual::border_corner_join`.
pub const S_BORDER_CORNER_JOIN: u32 = 1 << 18;

/// Combined `StyleMask` bits targeting the `Visual` table.
pub const S_VISUAL_BITS: u32 = S_BG
    | S_BORDER_COLOR
    | S_BORDER_WIDTH
    | S_BORDER_RADIUS
    | S_CORNER_CURVE
    | S_CORNER_SHAPE
    | S_BORDER_STYLE
    | S_OUTLINE_STYLE
    | S_CORNERS_LOGICAL
    | S_CORNER_RADIUS_MODE
    | S_BORDER_CORNER_JOIN
    | S_COLOR_SCHEME
    | S_OUTLINE_COLOR
    | S_OUTLINE_WIDTH
    | S_OUTLINE_OFFSET
    | S_OPACITY
    | S_Z_INDEX;
/// Combined `StyleMask` bits targeting the `Typography` table.
pub const S_TYPO_BITS: u32 = S_TEXT_COLOR | S_FONT_SIZE;

/// `LayoutExtMask` bit for `display`.
pub const E_DISPLAY: u32 = 1 << 0;
/// `LayoutExtMask` bit for `position`.
pub const E_POSITION: u32 = 1 << 1;
/// `LayoutExtMask` bit for `flex_basis`.
pub const E_FLEX_BASIS: u32 = 1 << 2;
/// `LayoutExtMask` bit for `inset_top`.
pub const E_INSET_TOP: u32 = 1 << 3;
/// `LayoutExtMask` bit for `inset_right`.
pub const E_INSET_RIGHT: u32 = 1 << 4;
/// `LayoutExtMask` bit for `inset_bottom`.
pub const E_INSET_BOTTOM: u32 = 1 << 5;
/// `LayoutExtMask` bit for `inset_left`.
pub const E_INSET_LEFT: u32 = 1 << 6;
/// `LayoutExtMask` bit for `aspect_ratio`.
pub const E_ASPECT_RATIO: u32 = 1 << 7;
/// `LayoutExtMask` bit for `direction` (LTR/RTL).
pub const E_DIRECTION: u32 = 1 << 8;
/// `LayoutExtMask` bit for `padding_inline_start`.
pub const E_PAD_INLINE_START: u32 = 1 << 9;
/// `LayoutExtMask` bit for `padding_inline_end`.
pub const E_PAD_INLINE_END: u32 = 1 << 10;
/// `LayoutExtMask` bit for `margin_inline_start`.
pub const E_MAR_INLINE_START: u32 = 1 << 11;
/// `LayoutExtMask` bit for `margin_inline_end`.
pub const E_MAR_INLINE_END: u32 = 1 << 12;
/// `LayoutExtMask` bit for `grid_template_columns`.
pub const E_GRID_COLS: u32 = 1 << 13;
/// `LayoutExtMask` bit for `grid_template_rows`.
pub const E_GRID_ROWS: u32 = 1 << 14;
/// `LayoutExtMask` bit for `column_gap`.
pub const E_COL_GAP: u32 = 1 << 15;
/// `LayoutExtMask` bit for `row_gap`.
pub const E_ROW_GAP: u32 = 1 << 16;
/// `LayoutExtMask` bit for `grid_column` item placement.
pub const E_GRID_COL_ITEM: u32 = 1 << 17;
/// `LayoutExtMask` bit for `grid_row` item placement.
pub const E_GRID_ROW_ITEM: u32 = 1 << 18;
/// `LayoutExtMask` bit for `container_type`.
pub const E_CONTAINER_TYPE: u32 = 1 << 19;
/// `LayoutExtMask` bit for additive physical horizontal padding (`Layout::padding_phys_{left,right}`).
pub const E_PAD_PHYS_X: u32 = 1 << 20;
/// `LayoutExtMask` bit for `grid-auto-columns`.
pub const E_GRID_AUTO_COLS: u32 = 1 << 21;
/// `LayoutExtMask` bit for `grid-auto-rows`.
pub const E_GRID_AUTO_ROWS: u32 = 1 << 22;
/// `LayoutExtMask` bit for `grid-auto-flow`.
pub const E_GRID_AUTO_FLOW: u32 = 1 << 23;
/// `LayoutExtMask` bit for `Layout::calc_exprs`.
pub const E_CALC_EXPRS: u32 = 1 << 24;
/// `LayoutExtMask` bit for `Layout::row_gap` driven by a `calc()` expression.
pub const E_ROW_GAP_CALC: u32 = 1 << 25;
/// `LayoutExtMask` bit for `Layout::column_gap` driven by a `calc()` expression.
pub const E_COL_GAP_CALC: u32 = 1 << 26;
/// `LayoutExtMask` bit for CSS Flex/Grid item visual order (`Layout::order`).
pub const E_ORDER: u32 = 1 << 27;

/// Combined `LayoutExtMask` bits for logical inline padding.
pub const E_PAD_INLINE_ANY: u32 = E_PAD_INLINE_START | E_PAD_INLINE_END;
/// Combined `LayoutExtMask` bits for logical inline margin.
pub const E_MAR_INLINE_ANY: u32 = E_MAR_INLINE_START | E_MAR_INLINE_END;
/// Combined `LayoutExtMask` bits targeting the `GridLayout` table.
pub const E_GRID_LAYOUT_ANY: u32 =
    E_GRID_COLS | E_GRID_ROWS | E_GRID_AUTO_COLS | E_GRID_AUTO_ROWS | E_GRID_AUTO_FLOW;
/// Combined `LayoutExtMask` bits targeting the `GridItem` table.
pub const E_GRID_ITEM_ANY: u32 = E_GRID_COL_ITEM | E_GRID_ROW_ITEM;
/// Combined `LayoutExtMask` bits written to the core `Layout` table.
pub const E_LAYOUT_TABLE_BITS: u32 = E_DISPLAY
    | E_POSITION
    | E_FLEX_BASIS
    | E_INSET_TOP
    | E_INSET_RIGHT
    | E_INSET_BOTTOM
    | E_INSET_LEFT
    | E_ASPECT_RATIO
    | E_DIRECTION
    | E_PAD_INLINE_ANY
    | E_PAD_PHYS_X
    | E_MAR_INLINE_ANY
    | E_COL_GAP
    | E_ROW_GAP
    | E_CONTAINER_TYPE
    | E_CALC_EXPRS
    | E_ROW_GAP_CALC
    | E_COL_GAP_CALC
    | E_ORDER;

// Overflow axis presence bits (`TypedStyle::overflow_axes`).
pub(crate) const OV_X: u8 = 1 << 0;
pub(crate) const OV_Y: u8 = 1 << 1;
pub(crate) const OV_BOTH: u8 = OV_X | OV_Y;
