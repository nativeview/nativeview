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
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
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

    /// Standard iPhone Dynamic Island geometry centered inside `viewport_width` logical points.
    #[must_use]
    pub const fn dynamic_island(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let pill_w = 126.0f32;
        let pill_h = 37.0f32;
        let pill_y = 11.0f32;
        let pill_x = if vw > pill_w { (vw - pill_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            pill_h * 0.5,
            DisplayCutoutKind::DynamicIsland,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            59.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::DynamicIsland,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard iPhone camera notch geometry centered inside `viewport_width` logical points.
    #[must_use]
    pub const fn iphone_notch(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let notch_w = 162.0f32;
        let notch_h = 34.0f32;
        let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            notch_x,
            0.0,
            notch_w,
            notch_h,
            18.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            47.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard MacBook Pro 14"/16" top camera notch geometry centered inside `viewport_width`.
    #[must_use]
    pub const fn macbook_notch(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let notch_w = 196.0f32;
        let notch_h = 37.0f32;
        let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            notch_x,
            0.0,
            notch_w,
            notch_h,
            10.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            notch_h,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::Notch,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Standard Android centered top camera punch-hole (e.g. Pixel / Galaxy) inside `viewport_width`.
    #[must_use]
    pub const fn android_punch_hole(viewport_width: f32) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let diameter = 28.0f32;
        let y = 10.0f32;
        let x = if vw > diameter { (vw - diameter) * 0.5 } else { 0.0 };
        let rect = NvDisplayCutoutRect::new(
            x,
            y,
            diameter,
            diameter,
            diameter * 0.5,
            DisplayCutoutKind::PunchHole,
            DisplayCutoutEdge::Top,
        );
        Self::new(
            y + diameter + 4.0,
            0.0,
            0.0,
            0.0,
            DisplayCutoutKind::PunchHole,
            DisplayCutoutFlags::NONE,
            &[rect],
        )
    }

    /// Marks this cutout snapshot as simulated (for desktop/web preview switchers).
    #[inline]
    #[must_use]
    pub const fn as_simulated(mut self) -> Self {
        self.flags = self.flags.union(DisplayCutoutFlags::SIMULATED);
        self
    }

    /// Infers iPhone Dynamic Island or Notch geometry from window dimensions and safe-area insets
    /// (shared across iOS fallback, Web `env(safe-area-inset-*)`, and Flutter iOS).
    #[must_use]
    pub const fn from_ios_safe_area(
        viewport_width: f32,
        viewport_height: f32,
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
    ) -> Self {
        let vw = finite_non_neg_f32(viewport_width);
        let vh = finite_non_neg_f32(viewport_height);
        let t = finite_non_neg_f32(top);
        let r = finite_non_neg_f32(right);
        let b = finite_non_neg_f32(bottom);
        let l = finite_non_neg_f32(left);

        if vw <= 0.0 || vh <= 0.0 {
            return Self::NONE;
        }
        // Portrait top cutout (Dynamic Island >= 54pt; Notch 40..54pt).
        if t >= 54.0 {
            let pill_w = 126.0f32;
            let pill_h = 37.0f32;
            let pill_y = if t >= 61.0 { 14.0 } else { 11.0 };
            let pill_x = if vw > pill_w { (vw - pill_w) * 0.5 } else { 0.0 };
            let rect = NvDisplayCutoutRect::new(
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                pill_h * 0.5,
                DisplayCutoutKind::DynamicIsland,
                DisplayCutoutEdge::Top,
            );
            return Self::new(
                t,
                0.0,
                0.0,
                0.0,
                DisplayCutoutKind::DynamicIsland,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        if t >= 40.0 && vw <= 460.0 {
            let notch_w = if t <= 44.5 && vw <= 415.0 { 209.0 } else { 162.0 };
            let notch_h = if t <= 44.5 { 30.0 } else { 34.0 };
            let notch_x = if vw > notch_w { (vw - notch_w) * 0.5 } else { 0.0 };
            let rect = NvDisplayCutoutRect::new(
                notch_x,
                0.0,
                notch_w,
                notch_h,
                18.0,
                DisplayCutoutKind::Notch,
                DisplayCutoutEdge::Top,
            );
            return Self::new(
                t,
                0.0,
                0.0,
                0.0,
                DisplayCutoutKind::Notch,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        // Landscape Dynamic Island or Notch on left or right edge.
        if (l >= 40.0 || r >= 40.0) && vh <= 460.0 {
            let on_left = l >= r;
            let inset = if on_left { l } else { r };
            let is_island = inset >= 54.0;
            let kind = if is_island {
                DisplayCutoutKind::DynamicIsland
            } else {
                DisplayCutoutKind::Notch
            };
            let edge = if on_left {
                DisplayCutoutEdge::Left
            } else {
                DisplayCutoutEdge::Right
            };
            let thickness = if is_island { 37.0 } else { 34.0 };
            let span = if is_island { 126.0 } else { 162.0 };
            let offset_from_edge = if is_island {
                if inset >= 61.0 { 14.0 } else { 11.0 }
            } else {
                0.0
            };
            let x = if on_left {
                offset_from_edge
            } else if vw > thickness + offset_from_edge {
                vw - thickness - offset_from_edge
            } else {
                0.0
            };
            let y = if vh > span { (vh - span) * 0.5 } else { 0.0 };
            let radius = if is_island { thickness * 0.5 } else { 18.0 };
            let rect = NvDisplayCutoutRect::new(x, y, thickness, span, radius, kind, edge);
            return Self::new(
                0.0,
                if on_left { 0.0 } else { r },
                if b > 0.0 && l == 0.0 && r == 0.0 { b } else { 0.0 },
                if on_left { l } else { 0.0 },
                kind,
                DisplayCutoutFlags::NONE,
                &[rect],
            );
        }
        Self::NONE
    }

    /// Classifies an arbitrary hardware cutout rect inside `(viewport_w, viewport_h)` into
    /// `(DisplayCutoutKind, DisplayCutoutEdge, corner_radius)`.
    #[must_use]
    pub const fn classify_rect(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> (DisplayCutoutKind, DisplayCutoutEdge, f32) {
        let w = finite_non_neg_f32(width);
        let h = finite_non_neg_f32(height);
        if w <= 0.0 || h <= 0.0 {
            return (DisplayCutoutKind::None, DisplayCutoutEdge::None, 0.0);
        }
        let x = finite_non_neg_f32(x);
        let y = finite_non_neg_f32(y);
        let vw = finite_non_neg_f32(viewport_w);
        let vh = finite_non_neg_f32(viewport_h);

        let dist_top = y;
        let dist_left = x;
        let dist_right = if vw > x + w { vw - (x + w) } else { 0.0 };
        let dist_bottom = if vh > y + h { vh - (y + h) } else { 0.0 };

        let edge = if dist_top <= dist_left && dist_top <= dist_right && dist_top <= dist_bottom {
            DisplayCutoutEdge::Top
        } else if dist_left <= dist_right && dist_left <= dist_bottom {
            DisplayCutoutEdge::Left
        } else if dist_right <= dist_bottom {
            DisplayCutoutEdge::Right
        } else {
            DisplayCutoutEdge::Bottom
        };

        let (major, minor, edge_gap) = match edge {
            DisplayCutoutEdge::Top => (w, h, dist_top),
            DisplayCutoutEdge::Bottom => (w, h, dist_bottom),
            DisplayCutoutEdge::Left => (h, w, dist_left),
            DisplayCutoutEdge::Right => (h, w, dist_right),
            DisplayCutoutEdge::None => (w, h, 0.0),
        };
        let aspect = if minor > 0.0 { major / minor } else { 1.0 };

        if major <= 56.0 && minor <= 56.0 && aspect <= 1.65 {
            return (DisplayCutoutKind::PunchHole, edge, minor * 0.5);
        }
        if edge_gap >= 4.0 && aspect >= 1.65 && major <= 180.0 {
            return (DisplayCutoutKind::DynamicIsland, edge, minor * 0.5);
        }
        let r = if minor * 0.4 < 16.0 { minor * 0.4 } else { 16.0 };
        (DisplayCutoutKind::Notch, edge, r)
    }

    /// Slice of valid cutout bounding rectangles (`0..=4`).
    #[inline]
    pub fn rects(&self) -> &[NvDisplayCutoutRect] {
        let len = (self.rect_count as usize).min(NV_DISPLAY_CUTOUT_MAX_RECTS as usize);
        &self.rects[..len]
    }

    /// Number of valid cutout bounding rectangles (`0..=4`).
    #[inline]
    pub const fn rect_count(&self) -> usize {
        let c = self.rect_count as usize;
        if c > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            NV_DISPLAY_CUTOUT_MAX_RECTS as usize
        } else {
            c
        }
    }

    /// Returns `true` when any hardware cutout or waterfall inset is present.
    #[inline]
    pub const fn has_cutout(&self) -> bool {
        !matches!(self.kind, DisplayCutoutKind::None)
            || self.rect_count > 0
            || self.flags.contains(DisplayCutoutFlags::WATERFALL)
    }

    /// Returns `true` when this snapshot represents a simulated preview cutout.
    #[inline]
    pub const fn is_simulated(&self) -> bool {
        self.flags.contains(DisplayCutoutFlags::SIMULATED)
    }

    /// Returns the first cutout bounding rect located on [`DisplayCutoutEdge::Top`], if any.
    #[inline]
    pub fn primary_top_rect(&self) -> Option<NvDisplayCutoutRect> {
        self.rects()
            .iter()
            .copied()
            .find(|r| r.cutout_edge() == DisplayCutoutEdge::Top && r.is_non_empty())
    }

    /// Returns `true` when a top Dynamic Island pill is active.
    #[inline]
    pub fn is_top_dynamic_island(&self) -> bool {
        self.primary_top_rect()
            .is_some_and(|r| r.cutout_kind() == DisplayCutoutKind::DynamicIsland)
    }

    /// Returns `true` when a top camera notch is active.
    #[inline]
    pub fn is_top_notch(&self) -> bool {
        self.primary_top_rect()
            .is_some_and(|r| r.cutout_kind() == DisplayCutoutKind::Notch)
    }

    /// Returns a sanitized copy clamping all non-finite/negative values to `0.0`.
    #[must_use]
    pub const fn sanitized(self) -> Self {
        let len = self.rect_count();
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut i = 0;
        let mut out_len = 0;
        while i < len {
            let r = self.rects[i].sanitized();
            if r.is_non_empty() {
                rects[out_len] = r;
                out_len += 1;
            }
            i += 1;
        }
        Self {
            safe_top: finite_non_neg_f32(self.safe_top),
            safe_right: finite_non_neg_f32(self.safe_right),
            safe_bottom: finite_non_neg_f32(self.safe_bottom),
            safe_left: finite_non_neg_f32(self.safe_left),
            kind: self.kind,
            flags: DisplayCutoutFlags::from_bits_truncate(self.flags.bits()),
            rect_count: out_len as u8,
            rects,
        }
    }

    /// Encodes this snapshot into a stack buffer (`20 + rect_count * 24` bytes, zero heap allocs).
    #[must_use]
    pub const fn to_le_bytes(self) -> ([u8; NV_DISPLAY_CUTOUT_MAX_BYTES as usize], usize) {
        let s = self.sanitized();
        let mut out = [0u8; NV_DISPLAY_CUTOUT_MAX_BYTES as usize];
        write_f32_le(&mut out, 0, s.safe_top);
        write_f32_le(&mut out, 4, s.safe_right);
        write_f32_le(&mut out, 8, s.safe_bottom);
        write_f32_le(&mut out, 12, s.safe_left);
        out[16] = s.kind as u8;
        out[17] = s.rect_count;
        let [fl0, fl1] = s.flags.bits().to_le_bytes();
        out[18] = fl0;
        out[19] = fl1;

        let count = s.rect_count();
        let mut i = 0;
        while i < count {
            let base = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize
                + i * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
            let r = s.rects[i];
            write_f32_le(&mut out, base, r.x);
            write_f32_le(&mut out, base + 4, r.y);
            write_f32_le(&mut out, base + 8, r.width);
            write_f32_le(&mut out, base + 12, r.height);
            write_f32_le(&mut out, base + 16, r.corner_radius);
            out[base + 20] = r.kind;
            out[base + 21] = r.edge;
            out[base + 22] = 0;
            out[base + 23] = 0;
            i += 1;
        }
        let len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize
            + count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
        (out, len)
    }

    /// Validates and decodes an `NV_EVENT_WINDOW_DISPLAY_CUTOUT` wire payload with zero allocations.
    #[must_use]
    pub fn decode_le(payload: &[u8]) -> Option<Self> {
        let header_len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize;
        if payload.len() < header_len {
            return None;
        }
        let rect_count = payload[17] as usize;
        if rect_count > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            return None;
        }
        let expected_len = header_len + rect_count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
        if payload.len() != expected_len {
            return None;
        }
        let safe_top = read_f32_le(payload, 0);
        let safe_right = read_f32_le(payload, 4);
        let safe_bottom = read_f32_le(payload, 8);
        let safe_left = read_f32_le(payload, 12);
        let kind = DisplayCutoutKind::from_u8(payload[16]);
        let flags = DisplayCutoutFlags::from_bits_truncate(u16::from_le_bytes([
            payload[18],
            payload[19],
        ]));
        let mut rects = [NvDisplayCutoutRect::ZERO; NV_DISPLAY_CUTOUT_MAX_RECTS as usize];
        let mut out_count = 0usize;
        for i in 0..rect_count {
            let base = header_len + i * NV_DISPLAY_CUTOUT_RECT_BYTES as usize;
            let r = NvDisplayCutoutRect::new(
                read_f32_le(payload, base),
                read_f32_le(payload, base + 4),
                read_f32_le(payload, base + 8),
                read_f32_le(payload, base + 12),
                read_f32_le(payload, base + 16),
                DisplayCutoutKind::from_u8(payload[base + 20]),
                DisplayCutoutEdge::from_u8(payload[base + 21]),
            );
            if r.is_non_empty() {
                rects[out_count] = r;
                out_count += 1;
            }
        }
        let resolved_kind = if matches!(kind, DisplayCutoutKind::None) && out_count > 0 {
            rects[0].cutout_kind()
        } else {
            kind
        };
        Some(Self {
            safe_top: finite_non_neg_f32(safe_top),
            safe_right: finite_non_neg_f32(safe_right),
            safe_bottom: finite_non_neg_f32(safe_bottom),
            safe_left: finite_non_neg_f32(safe_left),
            kind: resolved_kind,
            flags,
            rect_count: out_count as u8,
            rects,
        })
    }

    /// Checks whether `payload` has a structurally valid `NV_EVENT_WINDOW_DISPLAY_CUTOUT` framing.
    #[inline]
    pub const fn is_valid_payload_len(payload: &[u8]) -> bool {
        let header_len = NV_DISPLAY_CUTOUT_HEADER_BYTES as usize;
        if payload.len() < header_len {
            return false;
        }
        let rect_count = payload[17] as usize;
        if rect_count > NV_DISPLAY_CUTOUT_MAX_RECTS as usize {
            return false;
        }
        payload.len() == header_len + rect_count * NV_DISPLAY_CUTOUT_RECT_BYTES as usize
    }
}

#[inline]
const fn write_f32_le(dst: &mut [u8], offset: usize, v: f32) {
    let b = v.to_le_bytes();
    dst[offset] = b[0];
    dst[offset + 1] = b[1];
    dst[offset + 2] = b[2];
    dst[offset + 3] = b[3];
}

#[inline]
fn read_f32_le(src: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        src[offset],
        src[offset + 1],
        src[offset + 2],
        src[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_round_trip_dynamic_island_and_multi_rect() {
        let di = DisplayCutout::dynamic_island(393.0);
        let (buf, len) = di.to_le_bytes();
        assert_eq!(len, 20 + 24);
        assert!(DisplayCutout::is_valid_payload_len(&buf[..len]));
        let decoded = DisplayCutout::decode_le(&buf[..len]).expect("decode");
        assert_eq!(decoded, di);
        assert!(decoded.is_top_dynamic_island());
        assert_eq!(decoded.primary_top_rect().unwrap().width, 126.0);

        let dual = DisplayCutout::new(
            32.0,
            0.0,
            0.0,
            12.0,
            DisplayCutoutKind::PunchHole,
            DisplayCutoutFlags::WATERFALL,
            &[
                NvDisplayCutoutRect::new(
                    180.0,
                    8.0,
                    28.0,
                    28.0,
                    14.0,
                    DisplayCutoutKind::PunchHole,
                    DisplayCutoutEdge::Top,
                ),
                NvDisplayCutoutRect::new(
                    0.0,
                    0.0,
                    12.0,
                    800.0,
                    0.0,
                    DisplayCutoutKind::Waterfall,
                    DisplayCutoutEdge::Left,
                ),
            ],
        );
        let (buf2, len2) = dual.to_le_bytes();
        assert_eq!(len2, 20 + 48);
        assert_eq!(DisplayCutout::decode_le(&buf2[..len2]), Some(dual));
    }

    #[test]
    fn rejects_malformed_payloads() {
        assert_eq!(DisplayCutout::decode_le(&[]), None);
        assert_eq!(DisplayCutout::decode_le(&[0u8; 19]), None);
        let mut bad_count = [0u8; 20];
        bad_count[17] = 5;
        assert_eq!(DisplayCutout::decode_le(&bad_count), None);
        let mut truncated = [0u8; 24];
        truncated[17] = 1;
        assert_eq!(DisplayCutout::decode_le(&truncated), None);
    }

    #[test]
    fn ios_safe_area_inference_handles_portrait_and_landscape() {
        let di = DisplayCutout::from_ios_safe_area(393.0, 852.0, 59.0, 0.0, 34.0, 0.0);
        assert_eq!(di.kind, DisplayCutoutKind::DynamicIsland);
        assert!(di.is_top_dynamic_island());
        assert!((di.primary_top_rect().unwrap().x - 133.5).abs() < 0.01);

        let di_land = DisplayCutout::from_ios_safe_area(852.0, 393.0, 0.0, 0.0, 21.0, 59.0);
        assert_eq!(di_land.kind, DisplayCutoutKind::DynamicIsland);
        assert_eq!(di_land.rects()[0].cutout_edge(), DisplayCutoutEdge::Left);

        let notch = DisplayCutout::from_ios_safe_area(390.0, 844.0, 47.0, 0.0, 34.0, 0.0);
        assert_eq!(notch.kind, DisplayCutoutKind::Notch);
        assert!(notch.is_top_notch());

        let ipad = DisplayCutout::from_ios_safe_area(1024.0, 768.0, 24.0, 0.0, 20.0, 0.0);
        assert_eq!(ipad, DisplayCutout::NONE);
    }

    #[test]
    fn classify_rect_distinguishes_punch_hole_pill_and_notch() {
        let (k1, e1, _) = DisplayCutout::classify_rect(192.0, 10.0, 28.0, 28.0, 412.0, 915.0);
        assert_eq!((k1, e1), (DisplayCutoutKind::PunchHole, DisplayCutoutEdge::Top));

        let (k2, e2, _) = DisplayCutout::classify_rect(133.5, 11.0, 126.0, 37.0, 393.0, 852.0);
        assert_eq!((k2, e2), (DisplayCutoutKind::DynamicIsland, DisplayCutoutEdge::Top));

        let (k3, e3, _) = DisplayCutout::classify_rect(114.0, 0.0, 162.0, 34.0, 390.0, 844.0);
        assert_eq!((k3, e3), (DisplayCutoutKind::Notch, DisplayCutoutEdge::Top));
    }
}
