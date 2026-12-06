//! Typed field-presence bitmasks ([`LayoutMask`], [`StyleMask`], [`LayoutExtMask`]).

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

/// Typed bitmask tracking [`nativeview_tables::LayoutSnapshot`] fields set on a [`crate::TypedStyle`]
/// or overridden by a standalone layout modifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LayoutMask(u32);

impl LayoutMask {
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, bits: u32) -> bool {
        (self.0 & bits) == bits
    }

    #[inline]
    pub const fn intersects(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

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

impl Not for LayoutMask {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// Typed bitmask tracking [`nativeview_tables::VisualSnapshot`] fields set on a [`crate::TypedStyle`]
/// or overridden by a standalone visual/typography modifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StyleMask(u16);

impl StyleMask {
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, bits: u16) -> bool {
        (self.0 & bits) == bits
    }

    #[inline]
    pub const fn intersects(self, bits: u16) -> bool {
        (self.0 & bits) != 0
    }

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

impl BitOr<u16> for StyleMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: u16) -> Self {
        Self(self.0 | rhs)
    }
}

impl BitOrAssign for StyleMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitOrAssign<u16> for StyleMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: u16) {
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
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, bits: u32) -> bool {
        (self.0 & bits) == bits
    }

    #[inline]
    pub const fn intersects(self, bits: u32) -> bool {
        (self.0 & bits) != 0
    }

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

impl Not for LayoutExtMask {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self(!self.0)
    }
}

// LayoutSnapshot field presence bits (`LayoutMask`).
pub const L_WIDTH: u32 = 1 << 0;
pub const L_HEIGHT: u32 = 1 << 1;
pub const L_MIN_WIDTH: u32 = 1 << 2;
pub const L_MIN_HEIGHT: u32 = 1 << 3;
pub const L_MAX_WIDTH: u32 = 1 << 4;
pub const L_MAX_HEIGHT: u32 = 1 << 5;
pub const L_FLEX_DIR: u32 = 1 << 6;
pub const L_JUSTIFY: u32 = 1 << 7;
pub const L_ALIGN_ITEMS: u32 = 1 << 8;
pub const L_ALIGN_SELF: u32 = 1 << 9;
pub const L_FLEX_GROW: u32 = 1 << 10;
pub const L_FLEX_SHRINK: u32 = 1 << 11;
pub const L_GAP: u32 = 1 << 12;
pub const L_PAD_TOP: u32 = 1 << 13;
pub const L_PAD_RIGHT: u32 = 1 << 14;
pub const L_PAD_BOTTOM: u32 = 1 << 15;
pub const L_PAD_LEFT: u32 = 1 << 16;
pub const L_MAR_TOP: u32 = 1 << 17;
pub const L_MAR_RIGHT: u32 = 1 << 18;
pub const L_MAR_BOTTOM: u32 = 1 << 19;
pub const L_MAR_LEFT: u32 = 1 << 20;

pub const L_PAD_ALL: u32 = L_PAD_TOP | L_PAD_RIGHT | L_PAD_BOTTOM | L_PAD_LEFT;
pub const L_PAD_X: u32 = L_PAD_LEFT | L_PAD_RIGHT;
pub const L_PAD_Y: u32 = L_PAD_TOP | L_PAD_BOTTOM;
pub const L_MAR_ALL: u32 = L_MAR_TOP | L_MAR_RIGHT | L_MAR_BOTTOM | L_MAR_LEFT;
pub const L_MAR_X: u32 = L_MAR_LEFT | L_MAR_RIGHT;
pub const L_MAR_Y: u32 = L_MAR_TOP | L_MAR_BOTTOM;

// VisualSnapshot / Typography scalar field presence bits (`StyleMask`).
pub const S_BG: u16 = 1 << 0;
pub const S_BORDER_COLOR: u16 = 1 << 1;
pub const S_BORDER_WIDTH: u16 = 1 << 2;
pub const S_BORDER_RADIUS: u16 = 1 << 3;
pub const S_OPACITY: u16 = 1 << 4;
pub const S_Z_INDEX: u16 = 1 << 5;
pub const S_TEXT_COLOR: u16 = 1 << 6;
pub const S_FONT_SIZE: u16 = 1 << 7;
pub const S_OUTLINE_COLOR: u16 = 1 << 8;
pub const S_OUTLINE_WIDTH: u16 = 1 << 9;
pub const S_OUTLINE_OFFSET: u16 = 1 << 10;

pub const S_VISUAL_BITS: u16 = S_BG
    | S_BORDER_COLOR
    | S_BORDER_WIDTH
    | S_BORDER_RADIUS
    | S_OUTLINE_COLOR
    | S_OUTLINE_WIDTH
    | S_OUTLINE_OFFSET
    | S_OPACITY
    | S_Z_INDEX;
pub const S_TYPO_BITS: u16 = S_TEXT_COLOR | S_FONT_SIZE;

// LayoutExt field presence bits (`LayoutExtMask`).
pub const E_DISPLAY: u32 = 1 << 0;
pub const E_POSITION: u32 = 1 << 1;
pub const E_FLEX_BASIS: u32 = 1 << 2;
pub const E_INSET_TOP: u32 = 1 << 3;
pub const E_INSET_RIGHT: u32 = 1 << 4;
pub const E_INSET_BOTTOM: u32 = 1 << 5;
pub const E_INSET_LEFT: u32 = 1 << 6;
pub const E_ASPECT_RATIO: u32 = 1 << 7;
pub const E_DIRECTION: u32 = 1 << 8;
pub const E_PAD_INLINE_START: u32 = 1 << 9;
pub const E_PAD_INLINE_END: u32 = 1 << 10;
pub const E_MAR_INLINE_START: u32 = 1 << 11;
pub const E_MAR_INLINE_END: u32 = 1 << 12;
pub const E_GRID_COLS: u32 = 1 << 13;
pub const E_GRID_ROWS: u32 = 1 << 14;
pub const E_COL_GAP: u32 = 1 << 15;
pub const E_ROW_GAP: u32 = 1 << 16;
pub const E_GRID_COL_ITEM: u32 = 1 << 17;
pub const E_GRID_ROW_ITEM: u32 = 1 << 18;
pub const E_CONTAINER_TYPE: u32 = 1 << 19;

pub const E_PAD_INLINE_ANY: u32 = E_PAD_INLINE_START | E_PAD_INLINE_END;
pub const E_MAR_INLINE_ANY: u32 = E_MAR_INLINE_START | E_MAR_INLINE_END;
pub const E_GRID_LAYOUT_ANY: u32 = E_GRID_COLS | E_GRID_ROWS;
pub const E_GRID_ITEM_ANY: u32 = E_GRID_COL_ITEM | E_GRID_ROW_ITEM;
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
    | E_MAR_INLINE_ANY
    | E_COL_GAP
    | E_ROW_GAP
    | E_CONTAINER_TYPE;

// Overflow axis presence bits (`TypedStyle::overflow_axes`).
pub(crate) const OV_X: u8 = 1 << 0;
pub(crate) const OV_Y: u8 = 1 << 1;
pub(crate) const OV_BOTH: u8 = OV_X | OV_Y;
