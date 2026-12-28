//! Hardware display corner radii ([`DisplayCornerRadii`]), device corner presets, and
//! pure-Rust iPhone/Safari viewport alignment ([`BrowserViewportAlignment`]) reported by hosts
//! via `NV_EVENT_WINDOW_DISPLAY_CORNERS` on `NV_SERVICE_WINDOW`.

mod profiles;
mod safari;

use nativeview_abi_macros::NvAbi;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::num::finite_non_neg_f32;
use crate::NV_WINDOW_DISPLAY_CORNERS_BYTES;

pub use profiles::*;
pub use safari::*;

#[inline(always)]
pub(crate) const fn f32_max(a: f32, b: f32) -> f32 {
    if a >= b { a } else { b }
}

#[inline(always)]
pub(crate) const fn f32_min(a: f32, b: f32) -> f32 {
    if a <= b { a } else { b }
}

#[inline(always)]
pub(crate) const fn f32_abs(v: f32) -> f32 {
    if v < 0.0 { -v } else { v }
}

#[inline(always)]
const fn concentric_corner(outer: f32, edge_a: f32, edge_b: f32, min_radius: f32) -> f32 {
    let min_r = finite_non_neg_f32(min_radius);
    let d = f32_max(edge_a, edge_b);
    if outer > 0.0 && d < outer {
        f32_max(outer - d, min_r)
    } else {
        min_r
    }
}

/// Physical display corner radii (in logical points/dp) and corner continuity reported by a host
/// window: the little-endian 20-byte `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload, byte for byte.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[nativeview_abi(name = "NvDisplayCornerRadii", size = 20)]
pub struct DisplayCornerRadii {
    /// Top-left display corner radius in logical points (`>= 0.0`).
    #[nativeview_abi(offset = 0)]
    pub top_left: f32,
    /// Top-right display corner radius in logical points (`>= 0.0`).
    #[nativeview_abi(offset = 4)]
    pub top_right: f32,
    /// Bottom-right display corner radius in logical points (`>= 0.0`).
    #[nativeview_abi(offset = 8)]
    pub bottom_right: f32,
    /// Bottom-left display corner radius in logical points (`>= 0.0`).
    #[nativeview_abi(offset = 12)]
    pub bottom_left: f32,
    /// Corner continuity flag (`0` = circular/square, `1` = Apple continuous G2 squircle).
    #[nativeview_abi(offset = 16)]
    pub continuous: u32,
}

const _: () = {
    assert!(core::mem::size_of::<DisplayCornerRadii>() == NV_WINDOW_DISPLAY_CORNERS_BYTES as usize);
};

impl DisplayCornerRadii {
    /// All-zero square display corners (`continuous = 0`).
    pub const ZERO: Self = Self {
        top_left: 0.0,
        top_right: 0.0,
        bottom_right: 0.0,
        bottom_left: 0.0,
        continuous: 0,
    };

    /// Constructs [`DisplayCornerRadii`] from per-corner logical point radii and continuity flag.
    #[inline]
    #[must_use]
    pub const fn new(
        top_left: f32,
        top_right: f32,
        bottom_right: f32,
        bottom_left: f32,
        continuous: bool,
    ) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
            continuous: if continuous { 1 } else { 0 },
        }
    }

    /// Constructs uniform [`DisplayCornerRadii`] with identical radius on all four corners.
    #[inline]
    #[must_use]
    pub const fn uniform(radius: f32, continuous: bool) -> Self {
        Self::new(radius, radius, radius, radius, continuous)
    }

    /// Clamps any non-finite, negative, or `-0.0` radii to `+0.0` and normalizes `continuous` to
    /// `0` or `1`.
    #[inline]
    #[must_use]
    pub const fn sanitized(self) -> Self {
        Self {
            top_left: finite_non_neg_f32(self.top_left),
            top_right: finite_non_neg_f32(self.top_right),
            bottom_right: finite_non_neg_f32(self.bottom_right),
            bottom_left: finite_non_neg_f32(self.bottom_left),
            continuous: if self.continuous != 0 { 1 } else { 0 },
        }
    }

    /// Returns `true` when the display corners use continuous G2 squircle curvature (`continuous != 0`).
    #[inline]
    #[must_use]
    pub const fn is_continuous(self) -> bool {
        self.continuous != 0
    }

    /// Returns `true` when all four sanitized corner radii are `0.0`.
    #[inline]
    #[must_use]
    pub const fn is_zero(self) -> bool {
        let s = self.sanitized();
        s.top_left == 0.0
            && s.top_right == 0.0
            && s.bottom_right == 0.0
            && s.bottom_left == 0.0
    }

    /// Returns sanitized radii in CSS clockwise order `[top_left, top_right, bottom_right, bottom_left]`.
    #[inline]
    #[must_use]
    pub const fn as_array(self) -> [f32; 4] {
        let s = self.sanitized();
        [s.top_left, s.top_right, s.bottom_right, s.bottom_left]
    }

    /// Masks this window's display corner radii to a sub-surface positioned at
    /// `(surface_x, surface_y, surface_w, surface_h)` inside a `(window_w, window_h)` window.
    ///
    /// Each corner keeps its display radius only when both meeting edges are flush with the
    /// corresponding window edge within a `1.0` logical point tolerance; otherwise it becomes
    /// `0.0`. Sets `continuous = 0` when all masked corners become `0.0` or inputs are invalid.
    #[inline]
    #[must_use]
    pub const fn for_surface_in_window(
        self,
        window_w: f32,
        window_h: f32,
        surface_x: f32,
        surface_y: f32,
        surface_w: f32,
        surface_h: f32,
    ) -> Self {
        const EDGE_TOL: f32 = 1.0;
        if !window_w.is_finite()
            || !window_h.is_finite()
            || window_w <= 0.0
            || window_h <= 0.0
            || !surface_x.is_finite()
            || !surface_y.is_finite()
            || !surface_w.is_finite()
            || !surface_h.is_finite()
            || surface_w <= 0.0
            || surface_h <= 0.0
        {
            return Self::ZERO;
        }
        let s = self.sanitized();
        let right_edge = surface_x + surface_w;
        let bottom_edge = surface_y + surface_h;
        if !right_edge.is_finite() || !bottom_edge.is_finite() {
            return Self::ZERO;
        }
        let flush_left = f32_abs(surface_x) <= EDGE_TOL;
        let flush_top = f32_abs(surface_y) <= EDGE_TOL;
        let flush_right = f32_abs(right_edge - window_w) <= EDGE_TOL;
        let flush_bottom = f32_abs(bottom_edge - window_h) <= EDGE_TOL;

        let top_left = if flush_top && flush_left { s.top_left } else { 0.0 };
        let top_right = if flush_top && flush_right { s.top_right } else { 0.0 };
        let bottom_right = if flush_bottom && flush_right { s.bottom_right } else { 0.0 };
        let bottom_left = if flush_bottom && flush_left { s.bottom_left } else { 0.0 };
        let any = top_left > 0.0 || top_right > 0.0 || bottom_right > 0.0 || bottom_left > 0.0;
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
            continuous: if any { s.continuous } else { 0 },
        }
    }

    /// Computes concentric inner corner radii `[TL, TR, BR, BL]` for per-edge insets
    /// `(top, right, bottom, left)` and per-corner minimum fallbacks `min_radii`.
    ///
    /// For each corner, `d = max(edge_a, edge_b)` (sanitized non-negative). When
    /// `outer > 0.0 && d < outer`, returns `max(outer - d, min_i)`; otherwise returns `min_i`.
    #[inline]
    #[must_use]
    pub const fn concentric_for_insets(
        self,
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
        min_radii: [f32; 4],
    ) -> [f32; 4] {
        let s = self.sanitized();
        let t = finite_non_neg_f32(top);
        let r = finite_non_neg_f32(right);
        let b = finite_non_neg_f32(bottom);
        let l = finite_non_neg_f32(left);
        [
            concentric_corner(s.top_left, t, l, min_radii[0]),
            concentric_corner(s.top_right, t, r, min_radii[1]),
            concentric_corner(s.bottom_right, b, r, min_radii[2]),
            concentric_corner(s.bottom_left, b, l, min_radii[3]),
        ]
    }

    /// Applies a uniform `inset` and `min_radius` concentrically across all four corners,
    /// preserving `continuous` when any resulting corner radius is positive.
    #[inline]
    #[must_use]
    pub const fn concentric_uniform(self, inset: f32, min_radius: f32) -> Self {
        let s = self.sanitized();
        let arr = s.concentric_for_insets(inset, inset, inset, inset, [min_radius; 4]);
        let any = arr[0] > 0.0 || arr[1] > 0.0 || arr[2] > 0.0 || arr[3] > 0.0;
        Self {
            top_left: arr[0],
            top_right: arr[1],
            bottom_right: arr[2],
            bottom_left: arr[3],
            continuous: if any { s.continuous } else { 0 },
        }
    }

    /// Returns the maximum of the four sanitized corner radii.
    #[inline]
    #[must_use]
    pub const fn max_radius(self) -> f32 {
        let s = self.sanitized();
        f32_max(f32_max(s.top_left, s.top_right), f32_max(s.bottom_right, s.bottom_left))
    }

    /// Encodes the sanitized display corner radii into the canonical 20-byte little-endian
    /// `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload (`tl, tr, br, bl, continuous`).
    #[inline]
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 20] {
        let s = self.sanitized();
        let tl = s.top_left.to_le_bytes();
        let tr = s.top_right.to_le_bytes();
        let br = s.bottom_right.to_le_bytes();
        let bl = s.bottom_left.to_le_bytes();
        let c = s.continuous.to_le_bytes();
        [
            tl[0], tl[1], tl[2], tl[3], tr[0], tr[1], tr[2], tr[3], br[0], br[1], br[2], br[3],
            bl[0], bl[1], bl[2], bl[3], c[0], c[1], c[2], c[3],
        ]
    }

    /// Reads a 20-byte little-endian `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload, sanitizing every
    /// radius and normalizing any out-of-range `continuous > 1` to `0`.
    ///
    /// Prefer [`Self::try_from_le_bytes`] at untrusted wire boundaries to strictly reject
    /// `continuous > 1` or wrong byte lengths.
    #[inline]
    #[must_use]
    pub const fn from_le_bytes(b: [u8; 20]) -> Self {
        let raw_c = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
        Self {
            top_left: f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            top_right: f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            bottom_right: f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            bottom_left: f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            continuous: if raw_c == 1 { 1 } else { 0 },
        }
        .sanitized()
    }

    /// Strictly parses an `NV_EVENT_WINDOW_DISPLAY_CORNERS` byte slice, returning `None` when
    /// `bytes.len() != 20` or `continuous > 1`. Sanitizes NaN/Inf/negative/`-0.0` radii to `+0.0`.
    #[inline]
    #[must_use]
    pub fn try_from_le_bytes(bytes: &[u8]) -> Option<Self> {
        let b: [u8; 20] = bytes.try_into().ok()?;
        let continuous = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
        if continuous > 1 {
            return None;
        }
        Some(
            Self {
                top_left: f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                top_right: f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                bottom_right: f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                bottom_left: f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
                continuous,
            }
            .sanitized(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_sanitization() {
        let iphone = DisplayCornerRadii::uniform(55.0, true);
        assert!(iphone.is_continuous());
        assert!(!iphone.is_zero());
        assert_eq!(iphone.as_array(), [55.0; 4]);
        let bytes = iphone.to_le_bytes();
        assert_eq!(bytes.len(), NV_WINDOW_DISPLAY_CORNERS_BYTES as usize);
        assert_eq!(DisplayCornerRadii::from_le_bytes(bytes), iphone);
        assert_eq!(DisplayCornerRadii::try_from_le_bytes(&bytes), Some(iphone));

        let dirty = DisplayCornerRadii {
            top_left: f32::NAN,
            top_right: -12.0,
            bottom_right: f32::INFINITY,
            bottom_left: -0.0,
            continuous: 7,
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.as_array(), [0.0; 4]);
        assert_eq!(clean.bottom_left.to_bits(), 0.0f32.to_bits());
        assert_eq!(clean.continuous, 1);
        assert!(clean.is_zero());
        assert!(clean.is_continuous());
    }

    #[test]
    fn try_from_le_bytes_rejects_wrong_length_and_invalid_continuous() {
        let mut raw = DisplayCornerRadii::new(10.0, 20.0, 30.0, 40.0, false).to_le_bytes();
        assert_eq!(DisplayCornerRadii::try_from_le_bytes(&raw[..19]), None);
        assert_eq!(DisplayCornerRadii::try_from_le_bytes(&[0u8; 21]), None);
        assert_eq!(DisplayCornerRadii::try_from_le_bytes(&[]), None);

        // `continuous = 2` and `u32::MAX` are rejected by `try_from_le_bytes` and folded to 0 by `from_le_bytes`.
        for bad in [2u32, 3, 0x8000_0000, u32::MAX] {
            raw[16..20].copy_from_slice(&bad.to_le_bytes());
            assert_eq!(DisplayCornerRadii::try_from_le_bytes(&raw), None, "bad continuous {bad}");
            let fallback = DisplayCornerRadii::from_le_bytes(raw);
            assert_eq!(fallback.continuous, 0);
            assert_eq!(fallback.as_array(), [10.0, 20.0, 30.0, 40.0]);
        }

        // Non-finite and negative radii inside a valid-length payload sanitize to +0.0.
        let mut dirty = [0u8; 20];
        dirty[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
        dirty[4..8].copy_from_slice(&(-5.0f32).to_le_bytes());
        dirty[8..12].copy_from_slice(&f32::NEG_INFINITY.to_le_bytes());
        dirty[12..16].copy_from_slice(&(-0.0f32).to_le_bytes());
        dirty[16..20].copy_from_slice(&1u32.to_le_bytes());
        let decoded = DisplayCornerRadii::try_from_le_bytes(&dirty).expect("sanitized");
        assert_eq!(decoded, DisplayCornerRadii::new(0.0, 0.0, 0.0, 0.0, true));
        assert_eq!(decoded.bottom_left.to_bits(), 0);
    }

    #[test]
    fn surface_masking_and_concentric_geometry() {
        let disp = DisplayCornerRadii::new(55.0, 55.0, 55.0, 55.0, true);
        assert_eq!(disp.max_radius(), 55.0);

        // Fullscreen surface preserves all four corners within 1.0 pt tolerance.
        assert_eq!(disp.for_surface_in_window(393.0, 852.0, 0.5, 0.5, 392.0, 851.0), disp);

        // Bottom sheet flush with left/right/bottom masks top corners to 0.
        assert_eq!(
            disp.for_surface_in_window(393.0, 852.0, 0.0, 400.0, 393.0, 452.0),
            DisplayCornerRadii::new(0.0, 0.0, 55.0, 55.0, true)
        );

        // Inset dialog touches no window edges -> all zeros and continuous = 0.
        assert_eq!(
            disp.for_surface_in_window(393.0, 852.0, 16.0, 100.0, 361.0, 300.0),
            DisplayCornerRadii::ZERO
        );

        // Invalid/non-positive dimensions and off-screen/overflowing surfaces return ZERO safely.
        assert_eq!(disp.for_surface_in_window(0.0, 852.0, 0.0, 0.0, 393.0, 852.0), DisplayCornerRadii::ZERO);
        assert_eq!(disp.for_surface_in_window(f32::NAN, 852.0, 0.0, 0.0, 393.0, 852.0), DisplayCornerRadii::ZERO);
        assert_eq!(disp.for_surface_in_window(393.0, 852.0, 0.0, 0.0, -10.0, 852.0), DisplayCornerRadii::ZERO);
        assert_eq!(disp.for_surface_in_window(393.0, 852.0, 0.0, 400.0, 393.0, 852.0), DisplayCornerRadii::ZERO);
        assert_eq!(disp.for_surface_in_window(393.0, 852.0, -200.0, 0.0, 393.0, 852.0), DisplayCornerRadii::ZERO);
        assert_eq!(disp.for_surface_in_window(393.0, 852.0, f32::MAX, 0.0, f32::MAX, 852.0), DisplayCornerRadii::ZERO);

        // Concentric insets: d = max(edge_a, edge_b), clamped to min_radii.
        let asym = DisplayCornerRadii::new(8.0, 56.0, 56.0, 8.0, true);
        let c = asym.concentric_for_insets(10.0, 8.0, 12.0, 8.0, [4.0, 6.0, 6.0, 4.0]);
        assert_eq!(c, [4.0, 46.0, 44.0, 4.0]);

        // Uniform concentric inset preserves continuous when > 0, clears when all 0.
        let inner = disp.concentric_uniform(8.0, 4.0);
        assert_eq!(inner, DisplayCornerRadii::uniform(47.0, true));
        let collapsed = disp.concentric_uniform(60.0, 0.0);
        assert_eq!(collapsed, DisplayCornerRadii::ZERO);
        let dirty_min = disp.concentric_for_insets(f32::NAN, -5.0, 60.0, 0.0, [f32::NAN, -1.0, 6.0, 0.0]);
        assert_eq!(dirty_min, [55.0, 55.0, 6.0, 0.0]);
    }
}
