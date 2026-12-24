//! Cross-platform safe-area insets ([`SafeAreaInsets`]) and composable edge bitflags
//! ([`SafeAreaEdges`]) for edge-to-edge hosts and consumable UI inset containers.

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Sub};

use nativeview_abi_macros::NvAbi;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::num::finite_non_neg_f32;
use crate::EdgeInsets;

/// Bitflag set selecting which physical viewport edges respect or consume [`SafeAreaInsets`].
///
/// Defaults to [`Self::ALL`], making containers safe-by-default while allowing 1-line opt-outs
/// (`SafeAreaEdges::NONE`, `SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL`, etc.).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SafeAreaEdges(u8);

impl SafeAreaEdges {
    /// No edges (opt out to full edge-to-edge bleed).
    pub const NONE: Self = Self(0);
    /// Top viewport edge (status bar, notch, Dynamic Island).
    pub const TOP: Self = Self(1 << 0);
    /// Right viewport edge (landscape cutout / rounded corner).
    pub const RIGHT: Self = Self(1 << 1);
    /// Bottom viewport edge (home indicator, gesture navigation bar).
    pub const BOTTOM: Self = Self(1 << 2);
    /// Left viewport edge (landscape cutout / rounded corner).
    pub const LEFT: Self = Self(1 << 3);
    /// Left and right horizontal edges.
    pub const HORIZONTAL: Self = Self(Self::LEFT.0 | Self::RIGHT.0);
    /// Top and bottom vertical edges.
    pub const VERTICAL: Self = Self(Self::TOP.0 | Self::BOTTOM.0);
    /// All four viewport edges.
    pub const ALL: Self = Self(Self::TOP.0 | Self::RIGHT.0 | Self::BOTTOM.0 | Self::LEFT.0);

    /// Raw bitmask (`bits 0..=3` = top, right, bottom, left).
    #[inline]
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Constructs from raw bits, masking out unknown high bits.
    #[inline]
    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns `true` when no edge bits are set.
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every edge in `other` is set in `self`.
    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Combines edges from `self` and `other`.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Keeps only edges present in both `self` and `other`.
    #[inline]
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Removes any edges present in `other` from `self`.
    #[inline]
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl Default for SafeAreaEdges {
    #[inline]
    fn default() -> Self {
        Self::ALL
    }
}

impl BitOr for SafeAreaEdges {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for SafeAreaEdges {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for SafeAreaEdges {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for SafeAreaEdges {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Sub for SafeAreaEdges {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self::Output {
        self.without(rhs)
    }
}

/// Safe-area insets (in logical points/dp) propagated from host windows into child surfaces: the
/// little-endian `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload, byte for byte.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[nativeview_abi(name = "NvSafeAreaInsets", size = 16)]
pub struct SafeAreaInsets {
    /// Top inset (status bar / notch / dynamic island).
    #[nativeview_abi(offset = 0)]
    pub top: f32,
    /// Right edge inset.
    #[nativeview_abi(offset = 4)]
    pub right: f32,
    /// Bottom inset (home indicator / navigation bar).
    #[nativeview_abi(offset = 8)]
    pub bottom: f32,
    /// Left edge inset.
    #[nativeview_abi(offset = 12)]
    pub left: f32,
}

const _: () = {
    assert!(
        core::mem::size_of::<SafeAreaInsets>()
            == crate::NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize
    );
};

impl SafeAreaInsets {
    /// All-zero safe-area insets.
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// Constructs [`SafeAreaInsets`] from `(top, right, bottom, left)` logical point insets.
    #[inline]
    #[must_use]
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Clamps any non-finite or negative inset values to `0.0`.
    #[inline]
    #[must_use]
    pub const fn sanitized(self) -> Self {
        Self {
            top: finite_non_neg_f32(self.top),
            right: finite_non_neg_f32(self.right),
            bottom: finite_non_neg_f32(self.bottom),
            left: finite_non_neg_f32(self.left),
        }
    }

    /// Returns `true` when all four sanitized edge insets are `0.0`.
    #[inline]
    #[must_use]
    pub const fn is_zero(self) -> bool {
        let s = self.sanitized();
        s.top == 0.0 && s.right == 0.0 && s.bottom == 0.0 && s.left == 0.0
    }

    /// Keeps only the sanitized insets selected by `edges`, zeroing unselected edges.
    #[inline]
    #[must_use]
    pub const fn masked(self, edges: SafeAreaEdges) -> Self {
        let s = self.sanitized();
        Self {
            top: if edges.contains(SafeAreaEdges::TOP) {
                s.top
            } else {
                0.0
            },
            right: if edges.contains(SafeAreaEdges::RIGHT) {
                s.right
            } else {
                0.0
            },
            bottom: if edges.contains(SafeAreaEdges::BOTTOM) {
                s.bottom
            } else {
                0.0
            },
            left: if edges.contains(SafeAreaEdges::LEFT) {
                s.left
            } else {
                0.0
            },
        }
    }

    /// Returns the remaining unconsumed safe-area insets for descendants after applying `edges`.
    #[inline]
    #[must_use]
    pub const fn consuming(self, edges: SafeAreaEdges) -> Self {
        self.masked(SafeAreaEdges::ALL.without(edges))
    }

    /// Converts sanitized insets directly into [`EdgeInsets`].
    #[inline]
    #[must_use]
    pub const fn to_edge_insets(self) -> EdgeInsets {
        let s = self.sanitized();
        EdgeInsets {
            top: s.top,
            right: s.right,
            bottom: s.bottom,
            left: s.left,
        }
    }

    /// Adds these sanitized insets onto `base` padding without losing any base edge values.
    #[inline]
    #[must_use]
    pub const fn add_to_edge_insets(self, base: EdgeInsets) -> EdgeInsets {
        let s = self.sanitized();
        EdgeInsets {
            top: finite_non_neg_f32(base.top) + s.top,
            right: finite_non_neg_f32(base.right) + s.right,
            bottom: finite_non_neg_f32(base.bottom) + s.bottom,
            left: finite_non_neg_f32(base.left) + s.left,
        }
    }

    /// Encodes the sanitized insets into the canonical 16-byte little-endian
    /// `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload (`top, right, bottom, left`).
    #[inline]
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 16] {
        let s = self.sanitized();
        let (t, r, b, l) = (s.top.to_le_bytes(), s.right.to_le_bytes(), s.bottom.to_le_bytes(), s.left.to_le_bytes());
        [
            t[0], t[1], t[2], t[3], r[0], r[1], r[2], r[3], b[0], b[1], b[2], b[3], l[0], l[1], l[2], l[3],
        ]
    }

    /// Reads an `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload, sanitizing every edge.
    #[inline]
    #[must_use]
    pub const fn from_le_bytes(b: [u8; 16]) -> Self {
        Self {
            top: f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            right: f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            bottom: f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            left: f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
        }
        .sanitized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_area_edges_mask_and_consume_round_trip() {
        let raw = SafeAreaInsets::new(59.0, 12.0, 34.0, 8.0);
        let top_h = SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL;
        assert_eq!(raw.masked(top_h), SafeAreaInsets::new(59.0, 12.0, 0.0, 8.0));
        let remaining = raw.consuming(top_h);
        assert_eq!(remaining, SafeAreaInsets::new(0.0, 0.0, 34.0, 0.0));
        assert_eq!(remaining.consuming(SafeAreaEdges::BOTTOM), SafeAreaInsets::ZERO);
        assert!(remaining.consuming(SafeAreaEdges::BOTTOM).is_zero());
    }

    #[test]
    fn safe_area_sanitizes_non_finite_and_negative_values() {
        let dirty = SafeAreaInsets::new(f32::NAN, -5.0, f32::INFINITY, 16.0);
        assert_eq!(dirty.sanitized(), SafeAreaInsets::new(0.0, 0.0, 0.0, 16.0));
        let sum = dirty.add_to_edge_insets(EdgeInsets {
            top: 4.0,
            right: -2.0,
            bottom: 8.0,
            left: 10.0,
        });
        assert_eq!(
            sum,
            EdgeInsets {
                top: 4.0,
                right: 0.0,
                bottom: 8.0,
                left: 26.0,
            }
        );
    }
}
