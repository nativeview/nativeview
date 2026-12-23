//! Logical viewport edge ([`SheetEdge`]) and sizing/detent ([`SheetDetent`]) types for
//! edge-anchored sheets.

use nativeview_tables::tables::Side;
use nativeview_tables::LayoutDirection;

/// Physical viewport edge alias retained for backwards compatibility with low-level table code.
pub use nativeview_tables::tables::Side as SheetSide;

/// Minimum logical extent in pixels for any resolved [`SheetDetent`].
pub const MIN_SHEET_EXTENT_PX: f32 = 48.0;
/// Maximum default viewport fraction when resolving [`SheetDetent::FitContent`].
pub const MAX_FIT_CONTENT_FRACTION: f32 = 0.92;
/// Fallback fraction used when [`SheetDetent::FitContent`] has not been measured yet.
pub const DEFAULT_FIT_CONTENT_FRACTION: f32 = 0.45;

/// Logical viewport edge from which an edge-anchored sheet slides in.
///
/// [`SheetEdge::Leading`] and [`SheetEdge::Trailing`] resolve dynamically against
/// [`LayoutDirection`] (`Left`/`Right` in LTR, `Right`/`Left` in RTL).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SheetEdge {
    /// Anchored to the bottom viewport edge (slides up to open, drags down to dismiss).
    #[default]
    Bottom = 0,
    /// Anchored to the top viewport edge (slides down to open, drags up to dismiss).
    Top = 1,
    /// Anchored to the inline-start edge (`Left` in LTR, `Right` in RTL).
    Leading = 2,
    /// Anchored to the inline-end edge (`Right` in LTR, `Left` in RTL).
    Trailing = 3,
}

impl SheetEdge {
    /// All four logical edges in canonical order.
    pub const ALL: [Self; 4] = [Self::Bottom, Self::Top, Self::Leading, Self::Trailing];

    /// Resolves this logical edge to a physical viewport [`Side`] under `direction`.
    #[inline]
    pub const fn resolve(self, direction: LayoutDirection) -> Side {
        match (self, direction) {
            (Self::Bottom, _) => Side::Bottom,
            (Self::Top, _) => Side::Top,
            (Self::Leading, LayoutDirection::Ltr) | (Self::Trailing, LayoutDirection::Rtl) => {
                Side::Left
            }
            (Self::Trailing, LayoutDirection::Ltr) | (Self::Leading, LayoutDirection::Rtl) => {
                Side::Right
            }
        }
    }

    /// Converts a physical [`Side`] into a logical [`SheetEdge`] under `direction`.
    #[inline]
    pub const fn from_side(side: Side, direction: LayoutDirection) -> Self {
        match (side, direction) {
            (Side::Bottom, _) => Self::Bottom,
            (Side::Top, _) => Self::Top,
            (Side::Left, LayoutDirection::Ltr) | (Side::Right, LayoutDirection::Rtl) => {
                Self::Leading
            }
            (Side::Right, LayoutDirection::Ltr) | (Side::Left, LayoutDirection::Rtl) => {
                Self::Trailing
            }
        }
    }

    /// Returns `true` for [`Self::Bottom`] and [`Self::Top`] (vertical slide axis).
    #[inline]
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Bottom | Self::Top)
    }

    /// Returns `true` for [`Self::Leading`] and [`Self::Trailing`] (horizontal slide axis).
    #[inline]
    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::Leading | Self::Trailing)
    }

    /// Canonical lowercase edge token (`"bottom"`, `"top"`, `"leading"`, `"trailing"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Leading => "leading",
            Self::Trailing => "trailing",
        }
    }

    /// Unit vector `(dx, dy)` pointing in the **dismiss** direction (toward the anchored viewport
    /// edge) in physical surface coordinates.
    #[inline]
    pub const fn dismiss_unit_vector(self, direction: LayoutDirection) -> (f32, f32) {
        match self.resolve(direction) {
            Side::Bottom => (0.0, 1.0),
            Side::Top => (0.0, -1.0),
            Side::Left => (-1.0, 0.0),
            Side::Right => (1.0, 0.0),
        }
    }

    /// Projects a physical 2D displacement or velocity `(vx, vy)` onto this edge's dismiss axis
    /// (positive = moving toward dismissal / anchored edge, negative = expanding inward).
    #[inline]
    pub fn project_dismiss(self, direction: LayoutDirection, vx: f32, vy: f32) -> f32 {
        let (ux, uy) = self.dismiss_unit_vector(direction);
        let x = if vx.is_finite() { vx } else { 0.0 };
        let y = if vy.is_finite() { vy } else { 0.0 };
        ux * x + uy * y
    }

    /// Converts a signed scalar displacement along the dismiss axis into physical `(tx, ty)`.
    #[inline]
    pub fn dismiss_offset_to_xy(self, direction: LayoutDirection, dismiss_px: f32) -> (f32, f32) {
        let d = if dismiss_px.is_finite() { dismiss_px } else { 0.0 };
        let (ux, uy) = self.dismiss_unit_vector(direction);
        (ux * d, uy * d)
    }
}

/// Snap detent / sizing specification along the sheet's edge axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetDetent {
    /// Fits the intrinsic content size along the edge axis (clamped to viewport bounds).
    FitContent,
    /// Fixed logical pixel extent along the edge axis.
    Px(f32),
    /// Fraction of the viewport extent along the edge axis (`0.05..=1.0`).
    Fraction(f32),
    /// Compact peek detent (`25%` of viewport extent).
    Peek,
    /// Half-viewport detent (`50%` of viewport extent).
    Half,
    /// Expanded near-full detent (`92%` of viewport extent).
    Full,
    /// Alias for [`Self::Fraction`] retained for ergonomic custom viewport fractions.
    Custom(f32),
}

impl SheetDetent {
    /// Returns the normalized viewport fraction when this detent is fractional, or resolves
    /// against `viewport_extent` / `content_extent` for [`Self::Px`] and [`Self::FitContent`].
    #[inline]
    pub fn fraction(self) -> f32 {
        match self {
            Self::Peek => 0.25,
            Self::Half => 0.50,
            Self::Full => 0.92,
            Self::Fraction(f) | Self::Custom(f) => {
                if f.is_finite() {
                    f.clamp(0.05, 1.0)
                } else {
                    0.50
                }
            }
            Self::FitContent => DEFAULT_FIT_CONTENT_FRACTION,
            Self::Px(px) => {
                if px.is_finite() && px > 0.0 {
                    (px / 800.0).clamp(0.05, 1.0)
                } else {
                    0.40
                }
            }
        }
    }

    /// Resolves this detent to a logical pixel extent along the sheet's edge axis.
    #[inline]
    pub fn resolve_px(self, viewport_extent: f32, content_extent: Option<f32>) -> f32 {
        let vp = if viewport_extent.is_finite() && viewport_extent > 1.0 {
            viewport_extent
        } else {
            800.0
        };
        let min_px = MIN_SHEET_EXTENT_PX.min(vp);
        match self {
            Self::Peek => (vp * 0.25).clamp(min_px, vp),
            Self::Half => (vp * 0.50).clamp(min_px, vp),
            Self::Full => (vp * 0.92).clamp(min_px, vp),
            Self::Fraction(f) | Self::Custom(f) => {
                let frac = if f.is_finite() { f.clamp(0.05, 1.0) } else { 0.50 };
                (vp * frac).clamp(min_px, vp)
            }
            Self::Px(px) => {
                let target = if px.is_finite() && px > 0.0 { px } else { 320.0 };
                target.clamp(min_px, vp)
            }
            Self::FitContent => {
                let max_px = (vp * MAX_FIT_CONTENT_FRACTION).max(min_px);
                match content_extent {
                    Some(c) if c.is_finite() && c > 0.0 => c.clamp(min_px, max_px),
                    _ => (vp * DEFAULT_FIT_CONTENT_FRACTION).clamp(min_px, max_px),
                }
            }
        }
    }

    /// Returns the resolved viewport fraction in `0.05..=1.0` for `viewport_extent` and optional
    /// measured `content_extent`.
    #[inline]
    pub fn resolved_fraction(self, viewport_extent: f32, content_extent: Option<f32>) -> f32 {
        let vp = if viewport_extent.is_finite() && viewport_extent > 1.0 {
            viewport_extent
        } else {
            800.0
        };
        (self.resolve_px(vp, content_extent) / vp).clamp(0.05, 1.0)
    }

    /// Returns `true` when this detent relies on intrinsic content sizing (`Dimension::Auto`).
    #[inline]
    pub const fn is_fit_content(self) -> bool {
        matches!(self, Self::FitContent)
    }
}

/// Sorts and deduplicates up to `N` detents ascending by resolved logical pixel extent in place.
pub(super) fn sort_dedup_detents<const N: usize>(
    detents: &[SheetDetent],
    viewport_extent: f32,
    content_extent: Option<f32>,
) -> ([SheetDetent; N], usize) {
    let mut buf = [SheetDetent::Half; N];
    let mut len = 0usize;
    if detents.is_empty() {
        buf[0] = SheetDetent::Half;
        len = 1;
    } else {
        for &d in detents.iter().take(N) {
            buf[len] = d;
            len += 1;
        }
    }
    for i in 1..len {
        let key = buf[i];
        let key_px = key.resolve_px(viewport_extent, content_extent);
        let mut j = i;
        while j > 0 && buf[j - 1].resolve_px(viewport_extent, content_extent) > key_px {
            buf[j] = buf[j - 1];
            j -= 1;
        }
        buf[j] = key;
    }
    let mut write = 1usize;
    for read in 1..len {
        let prev_px = buf[write - 1].resolve_px(viewport_extent, content_extent);
        let cur_px = buf[read].resolve_px(viewport_extent, content_extent);
        if (cur_px - prev_px).abs() > 0.5
            || buf[write - 1].is_fit_content() != buf[read].is_fit_content()
        {
            buf[write] = buf[read];
            write += 1;
        }
    }
    (buf, write)
}
