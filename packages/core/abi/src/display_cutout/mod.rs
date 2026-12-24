//! Single-source cross-platform hardware display cutout geometry (`DisplayCutout`,
//! `NvDisplayCutoutRect`, `DisplayCutoutKind`, `DisplayCutoutEdge`) carried over
//! `NV_SERVICE_WINDOW` / `NV_EVENT_WINDOW_DISPLAY_CUTOUT`.
//!
//! All coordinates and dimensions are in window-local logical points (`dp` / `pt`, top-left origin)
//! so UI components such as Island Toasts and safe-area layouts can anchor to or avoid exact
//! hardware cutouts (iPhone Dynamic Island, iPhone & MacBook Pro camera notches, Android
//! punch-holes and waterfall edges) with zero heap allocations.

use core::fmt;
use core::mem::{align_of, offset_of, size_of};
use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::num::finite_non_neg_f32;
use crate::{
    NV_DISPLAY_CUTOUT_FLAG_SIMULATED, NV_DISPLAY_CUTOUT_FLAG_WATERFALL,
    NV_DISPLAY_CUTOUT_HEADER_BYTES, NV_DISPLAY_CUTOUT_MAX_BYTES, NV_DISPLAY_CUTOUT_MAX_RECTS,
    NV_DISPLAY_CUTOUT_RECT_BYTES,
};

mod presets;
mod report;
#[cfg(test)]
mod tests;

pub use report::{DisplayCutoutSource, NvDisplayCutoutReport};

/// Hardware display cutout shape classification (`#[repr(u8)]`, single-sourced via `#[derive(NvAbi)]`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(name = "NvDisplayCutoutKind", c_prefix = "NV_DISPLAY_CUTOUT_KIND_")]
#[repr_enum(fallback = None)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DisplayCutoutKind {
    /// No hardware display cutout intersects this window.
    #[default]
    None = 0,
    /// Detached pill cutout (e.g. iPhone Dynamic Island, dual-camera pill).
    DynamicIsland = 1,
    /// Edge-attached camera/sensor housing notch (iPhone notch, MacBook Pro notch, Android notch).
    Notch = 2,
    /// Compact circular camera punch-hole cutout (e.g. Android Pixel / Galaxy).
    PunchHole = 3,
    /// Curved waterfall display edge inset (`DisplayCutout.getWaterfallInsets()`).
    Waterfall = 4,
}

impl DisplayCutoutKind {
    /// Stable lowercase identifier for diagnostics, data attributes, and tests.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::DynamicIsland => "dynamic-island",
            Self::Notch => "notch",
            Self::PunchHole => "punch-hole",
            Self::Waterfall => "waterfall",
        }
    }

    /// Human-readable display label.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::DynamicIsland => "Dynamic Island",
            Self::Notch => "Notch",
            Self::PunchHole => "Punch-Hole",
            Self::Waterfall => "Waterfall",
        }
    }
}

impl fmt::Display for DisplayCutoutKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Physical window edge that a hardware display cutout sits on or nearest to.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(name = "NvDisplayCutoutEdge", c_prefix = "NV_DISPLAY_CUTOUT_EDGE_")]
#[repr_enum(fallback = None)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DisplayCutoutEdge {
    /// No associated edge.
    #[default]
    None = 0,
    /// Top viewport edge.
    Top = 1,
    /// Right viewport edge.
    Right = 2,
    /// Bottom viewport edge.
    Bottom = 3,
    /// Left viewport edge.
    Left = 4,
}

impl DisplayCutoutEdge {
    /// Stable lowercase edge label.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }
}

impl fmt::Display for DisplayCutoutEdge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Packed `u16` metadata flags on [`DisplayCutout`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DisplayCutoutFlags(pub u16);

impl DisplayCutoutFlags {
    /// No flags set.
    pub const NONE: Self = Self(0);
    /// Display has curved waterfall edge insets.
    pub const WATERFALL: Self = Self(NV_DISPLAY_CUTOUT_FLAG_WATERFALL as u16);
    /// Cutout geometry is simulated / preview-overridden rather than physical hardware.
    pub const SIMULATED: Self = Self(NV_DISPLAY_CUTOUT_FLAG_SIMULATED as u16);
    /// Mask of every defined flag bit.
    pub const ALL: Self = Self(Self::WATERFALL.0 | Self::SIMULATED.0);

    /// Raw `u16` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Constructs flags truncating undefined high bits.
    #[inline(always)]
    pub const fn from_bits_truncate(bits: u16) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns `true` when every bit in `other` is set in `self`.
    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns bitwise union (`self | other`).
    #[inline(always)]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for DisplayCutoutFlags {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for DisplayCutoutFlags {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for DisplayCutoutFlags {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for DisplayCutoutFlags {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// One hardware display cutout bounding rectangle in window-local logical points (`24` bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, nativeview_codec::NvCodec, NvAbi)]
#[nativeview_abi(size = 24)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NvDisplayCutoutRect {
    /// Left offset in logical points from the window's left edge.
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    /// Top offset in logical points from the window's top edge.
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    /// Cutout bounding width in logical points.
    #[nativeview_abi(offset = 8)]
    pub width: f32,
    /// Cutout bounding height in logical points.
    #[nativeview_abi(offset = 12)]
    pub height: f32,
    /// Nominal corner radius in logical points (e.g. `height * 0.5` for a pill/punch-hole).
    #[nativeview_abi(offset = 16)]
    pub corner_radius: f32,
    /// Shape classification (`NV_DISPLAY_CUTOUT_KIND_*`).
    #[nativeview_abi(offset = 20)]
    pub kind: u8,
    /// Physical edge (`NV_DISPLAY_CUTOUT_EDGE_*`).
    #[nativeview_abi(offset = 21)]
    pub edge: u8,
    /// Reserved padding (`0`).
    #[nativeview_abi(offset = 22)]
    pub reserved: u16,
}

const _: () = {
    assert!(size_of::<NvDisplayCutoutRect>() == NV_DISPLAY_CUTOUT_RECT_BYTES as usize);
    assert!(align_of::<NvDisplayCutoutRect>() == 4);
    assert!(offset_of!(NvDisplayCutoutRect, x) == 0);
    assert!(offset_of!(NvDisplayCutoutRect, y) == 4);
    assert!(offset_of!(NvDisplayCutoutRect, width) == 8);
    assert!(offset_of!(NvDisplayCutoutRect, height) == 12);
    assert!(offset_of!(NvDisplayCutoutRect, corner_radius) == 16);
    assert!(offset_of!(NvDisplayCutoutRect, kind) == 20);
    assert!(offset_of!(NvDisplayCutoutRect, edge) == 21);
    assert!(offset_of!(NvDisplayCutoutRect, reserved) == 22);
    assert!(
        NV_DISPLAY_CUTOUT_MAX_BYTES as usize
            == NV_DISPLAY_CUTOUT_HEADER_BYTES as usize
                + (NV_DISPLAY_CUTOUT_MAX_RECTS as usize) * (NV_DISPLAY_CUTOUT_RECT_BYTES as usize)
    );
};

impl NvDisplayCutoutRect {
    /// Empty zero rect.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
        corner_radius: 0.0,
        kind: DisplayCutoutKind::None as u8,
        edge: DisplayCutoutEdge::None as u8,
        reserved: 0,
    };

    /// Constructs a sanitized cutout rect.
    #[inline]
    #[must_use]
    pub const fn new(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        corner_radius: f32,
        kind: DisplayCutoutKind,
        edge: DisplayCutoutEdge,
    ) -> Self {
        Self {
            x: finite_non_neg_f32(x),
            y: finite_non_neg_f32(y),
            width: finite_non_neg_f32(width),
            height: finite_non_neg_f32(height),
            corner_radius: finite_non_neg_f32(corner_radius),
            kind: kind as u8,
            edge: edge as u8,
            reserved: 0,
        }
    }

    /// Returns the typed [`DisplayCutoutKind`].
    #[inline]
    pub const fn cutout_kind(self) -> DisplayCutoutKind {
        DisplayCutoutKind::from_u8(self.kind)
    }

    /// Returns the typed [`DisplayCutoutEdge`].
    #[inline]
    pub const fn cutout_edge(self) -> DisplayCutoutEdge {
        DisplayCutoutEdge::from_u8(self.edge)
    }

    /// Right edge (`x + width`).
    #[inline]
    pub const fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    #[inline]
    pub const fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Horizontal center (`x + width * 0.5`).
    #[inline]
    pub const fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }

    /// Vertical center (`y + height * 0.5`).
    #[inline]
    pub const fn center_y(self) -> f32 {
        self.y + self.height * 0.5
    }

    /// Returns `true` when both `width` and `height` are strictly positive.
    #[inline]
    pub const fn is_non_empty(self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// Returns `true` when this rect (inflated by `margin` on all sides) intersects `(x, y, w, h)`.
    #[inline]
    pub const fn intersects_with_margin(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        margin: f32,
    ) -> bool {
        if !self.is_non_empty() || width <= 0.0 || height <= 0.0 {
            return false;
        }
        let m = finite_non_neg_f32(margin);
        let ax0 = self.x - m;
        let ay0 = self.y - m;
        let ax1 = self.x + self.width + m;
        let ay1 = self.y + self.height + m;
        let bx1 = x + width;
        let by1 = y + height;
        ax0 < bx1 && ax1 > x && ay0 < by1 && ay1 > y
    }

    /// Returns a sanitized copy with non-finite/negative floats clamped to `0.0`.
    #[inline]
    #[must_use]
    pub const fn sanitized(self) -> Self {
        Self {
            x: finite_non_neg_f32(self.x),
            y: finite_non_neg_f32(self.y),
            width: finite_non_neg_f32(self.width),
            height: finite_non_neg_f32(self.height),
            corner_radius: finite_non_neg_f32(self.corner_radius),
            kind: DisplayCutoutKind::from_u8(self.kind) as u8,
            edge: DisplayCutoutEdge::from_u8(self.edge) as u8,
            reserved: 0,
        }
    }
}

/// Complete, zero-allocation window display-cutout snapshot in logical points.
///
/// Carries cutout-specific safe insets (`safe_top/right/bottom/left`), primary [`DisplayCutoutKind`],
/// [`DisplayCutoutFlags`], and up to `4` inline [`NvDisplayCutoutRect`] bounding rects.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DisplayCutout {
    /// Cutout safe inset from the top edge in logical points.
    pub safe_top: f32,
    /// Cutout safe inset from the right edge in logical points.
    pub safe_right: f32,
    /// Cutout safe inset from the bottom edge in logical points.
    pub safe_bottom: f32,
    /// Cutout safe inset from the left edge in logical points.
    pub safe_left: f32,
    /// Primary cutout shape classification for this window.
    pub kind: DisplayCutoutKind,
    /// Cutout metadata flags (`WATERFALL`, `SIMULATED`).
    pub flags: DisplayCutoutFlags,
    rect_count: u8,
    rects: [NvDisplayCutoutRect; NV_DISPLAY_CUTOUT_MAX_RECTS as usize],
}

impl Default for DisplayCutout {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl DisplayCutout {
    /// Empty display cutout snapshot (no hardware cutout intersecting the window).
    pub const NONE: Self = Self {
        safe_top: 0.0,
        safe_right: 0.0,
        safe_bottom: 0.0,
        safe_left: 0.0,
        kind: DisplayCutoutKind::None,
        flags: DisplayCutoutFlags::NONE,
        rect_count: 0,
        rects: [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize],
    };

    /// Constructs a [`DisplayCutout`] from safe insets, primary kind, flags, and up to 4 rects.
    #[must_use]
    pub const fn new(
        safe_top: f32,
        safe_right: f32,
        safe_bottom: f32,
        safe_left: f32,
        kind: DisplayCutoutKind,
        flags: DisplayCutoutFlags,
        rects_slice: &[NvDisplayCutoutRect],
    ) -> Self {
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut count = 0usize;
        let mut i = 0usize;
        while i < rects_slice.len() && count < NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            let r = rects_slice[i].sanitized();
            if r.is_non_empty() {
                rects[count] = r;
                count += 1;
            }
            i += 1;
        }
        let resolved_kind = if matches!(kind, DisplayCutoutKind::None) && count > 0 {
            rects[0].cutout_kind()
        } else {
            kind
        };
        Self {
            safe_top: finite_non_neg_f32(safe_top),
            safe_right: finite_non_neg_f32(safe_right),
            safe_bottom: finite_non_neg_f32(safe_bottom),
            safe_left: finite_non_neg_f32(safe_left),
            kind: resolved_kind,
            flags: DisplayCutoutFlags::from_bits_truncate(flags.bits()),
            rect_count: count as u8,
            rects,
        }
    }
}
