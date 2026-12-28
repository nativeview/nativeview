//! Strongly typed `#[repr(transparent)]` bitmask wrappers for [`super::BoxBorders`].

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

/// 4-bit per-side presence mask (`bit 0=Top, 1=Right, 2=Bottom, 3=Left`) for [`super::BoxBorders`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BorderSideMask(pub u8);

impl BorderSideMask {
    /// Empty mask (no side overrides).
    pub const EMPTY: Self = Self(0);
    /// All four sides set (`0b1111`).
    pub const ALL: Self = Self(0x0F);

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns `true` when no bits in the lower nibble are set.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        (self.0 & 0x0F) == 0
    }

    /// Returns `true` when side `idx` (`0..4`) has its bit set.
    #[inline(always)]
    pub const fn has_side(self, idx: usize) -> bool {
        idx < 4 && (self.0 & (1u8 << idx)) != 0
    }

    /// Sets side `idx` (`0..4`) in place.
    #[inline(always)]
    pub fn set_side(&mut self, idx: usize) {
        if idx < 4 {
            self.0 |= 1u8 << idx;
        }
    }
}

impl From<u8> for BorderSideMask {
    #[inline(always)]
    fn from(v: u8) -> Self {
        Self(v)
    }
}

impl BitOr for BorderSideMask {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for BorderSideMask {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for BorderSideMask {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for BorderSideMask {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// Presence bitflags (`NV_BOX_BORDERS_FLAG_RING_*`) for decoupled focus ring channels in
/// [`super::BoxBorders`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RingFlags(pub u32);

impl RingFlags {
    /// Empty ring flag mask (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u32` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns `true` when all bits in `mask` are set.
    #[inline(always)]
    pub const fn contains_bits(self, mask: u32) -> bool {
        (self.0 & mask) == mask
    }

    /// Returns `true` when any bit in `mask` is set.
    #[inline(always)]
    pub const fn intersects_bits(self, mask: u32) -> bool {
        (self.0 & mask) != 0
    }
}

impl From<u32> for RingFlags {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl BitOr for RingFlags {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for RingFlags {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for RingFlags {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for RingFlags {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}
