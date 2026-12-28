//! Core geometry types for [`BoxShape`]: responsive affine coordinates ([`DimCoord`]),
//! per-corner shapes ([`CornerKind`], [`CornerSpec`]), rounded polygon vertices ([`PolyVertex`]),
//! and box-relative path commands ([`ShapeCmd`]).

use core::ops::{Add, Mul, Neg, Sub};
use std::sync::Arc;

/// Responsive affine coordinate evaluated against a reference box extent as `pct * extent + px`.
///
/// Represents `0`, `24px`, `100%`, `calc(100% - 24px)`, and `calc(50% + 8px)` in 2 floats with
/// zero runtime expression parsing or heap allocation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DimCoord {
    /// Fractional factor of the reference box extent (`1.0` = `100%`).
    pub pct: f32,
    /// Fixed offset in logical pixels (`px`).
    pub px: f32,
}

impl DimCoord {
    /// Zero coordinate (`0% + 0px`).
    pub const ZERO: Self = Self { pct: 0.0, px: 0.0 };
    /// Half of the box extent (`50% + 0px`).
    pub const HALF: Self = Self { pct: 0.5, px: 0.0 };
    /// Full box extent (`100% + 0px`).
    pub const FULL: Self = Self { pct: 1.0, px: 0.0 };

    /// Constructs a sanitized affine coordinate (`pct` in `0.0..=1.0` for `0%..=100%`, `px` in logical px).
    #[inline]
    pub const fn new(pct: f32, px: f32) -> Self {
        Self {
            pct: if pct.is_finite() { pct } else { 0.0 },
            px: if px.is_finite() { px } else { 0.0 },
        }
    }

    /// Constructs a pure logical-pixel coordinate (`0% + px`).
    #[inline]
    pub const fn px(px: f32) -> Self {
        Self::new(0.0, px)
    }

    /// Constructs a pure percentage coordinate from `0.0..=100.0` (e.g. `pct(50.0)` = `50%`).
    #[inline]
    pub const fn pct(percent: f32) -> Self {
        Self::new(percent * 0.01, 0.0)
    }

    /// Constructs a pure fractional coordinate (`0.5` = `50%`, `1.0` = `100%`).
    #[inline]
    pub const fn frac(frac: f32) -> Self {
        Self::new(frac, 0.0)
    }

    /// Evaluates this coordinate against `extent` in logical pixels.
    #[inline(always)]
    pub fn resolve(self, extent: f32) -> f32 {
        self.pct * extent + self.px
    }

    /// Mirrors this coordinate across `100%` (`1.0 - self`), preserving pixel inset symmetry.
    #[inline(always)]
    pub const fn mirror(self) -> Self {
        Self { pct: 1.0 - self.pct, px: -self.px }
    }

    /// Returns `true` when both `pct` and `px` are finite.
    #[inline(always)]
    pub const fn is_finite(self) -> bool {
        self.pct.is_finite() && self.px.is_finite()
    }

    /// Returns `true` when both `pct` and `px` are zero.
    #[inline(always)]
    pub const fn is_zero(self) -> bool {
        self.pct == 0.0 && self.px == 0.0
    }
}

/// Shorthand for [`DimCoord::px`]: logical pixel offset (`px(24.0)`).
#[inline]
pub const fn px(v: f32) -> DimCoord {
    DimCoord::px(v)
}

/// Shorthand for [`DimCoord::pct`]: percentage coordinate in `0..=100` (`pct(100.0)`).
#[inline]
pub const fn pct(percent: f32) -> DimCoord {
    DimCoord::pct(percent)
}

impl From<f32> for DimCoord {
    #[inline]
    fn from(v: f32) -> Self {
        Self::px(v)
    }
}

impl Add for DimCoord {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.pct + rhs.pct, self.px + rhs.px)
    }
}

impl Sub for DimCoord {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.pct - rhs.pct, self.px - rhs.px)
    }
}

impl Neg for DimCoord {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.pct, -self.px)
    }
}

impl Mul<f32> for DimCoord {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.pct * rhs, self.px * rhs)
    }
}

/// Box corner identifier in CSS clockwise order (`TopLeft`, `TopRight`, `BottomRight`, `BottomLeft`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corner {
    /// Top-left box corner.
    TopLeft = 0,
    /// Top-right box corner.
    TopRight = 1,
    /// Bottom-right box corner.
    BottomRight = 2,
    /// Bottom-left box corner.
    BottomLeft = 3,
}

impl Corner {
    /// All four box corners in CSS clockwise order (`[TopLeft, TopRight, BottomRight, BottomLeft]`).
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    /// Mirrors horizontal corners when `rtl` is `true` for logical inline-end / inline-start
    /// placement.
    #[inline]
    pub const fn resolve_for_rtl(self, rtl: bool) -> Self {
        if !rtl {
            return self;
        }
        match self {
            Self::TopRight => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::BottomRight,
        }
    }
}

/// Corner geometry profile matching CSS Backgrounds & Borders Level 4 `corner-shape`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum CornerKind {
    /// Standard circular quarter-arc (`corner-shape: round`, superellipse `k = 1`).
    #[default]
    Round,
    /// Apple-style G2 curvature-continuous squircle (`corner-shape: squircle`).
    Squircle,
    /// Straight diagonal chamfer (`corner-shape: bevel`, superellipse `k = 0`).
    Bevel,
    /// Concave circular quarter-arc (`corner-shape: scoop`, superellipse `k = -1`).
    Scoop,
    /// Concave 90° rectangular step (`corner-shape: notch`, superellipse `k = -inf`).
    Notch,
    /// Generalized CSS `superellipse(k)` where `k = 1` is round, `k = 2` is squircle,
    /// `k = 0` is bevel, `k = -1` is scoop, `k = -inf` is notch and large `k` approach a square
    /// corner.
    Superellipse(f32),
    /// G2 continuous corner with smoothing `s` in `0.0..=1.0`: `0` is [`Self::Round`], `1` is
    /// [`Self::Squircle`], values between blend the clothoid transition in (Figma-style corner
    /// smoothing). Web lowers it to the superellipse between `round` and `squircle`.
    Smooth(f32),
}

impl CornerKind {
    /// The canonical spelling of `self`: superellipse parameters and smoothing values that name a
    /// keyword become that keyword (`superellipse(1)` is `Round`, `Smooth(1)` is `Squircle`),
    /// non-finite parameters are sanitized (`superellipse(-inf)` is `Notch`, `superellipse(inf)`
    /// the largest finite parameter, NaN `Round`), and smoothing is clamped to `0..=1`.
    pub fn canonical(self) -> Self {
        match self {
            Self::Superellipse(k) if k.is_nan() => Self::Round,
            Self::Superellipse(k) if k == f32::NEG_INFINITY => Self::Notch,
            Self::Superellipse(k) if k == f32::INFINITY => Self::Superellipse(f32::MAX),
            Self::Superellipse(1.0) => Self::Round,
            Self::Superellipse(0.0) => Self::Bevel,
            Self::Superellipse(-1.0) => Self::Scoop,
            Self::Smooth(s) if s.is_nan() || s <= 0.0 => Self::Round,
            Self::Smooth(s) if s >= 1.0 => Self::Squircle,
            other => other,
        }
    }
}

/// Per-corner radius and curve geometry (`CornerSpec`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CornerSpec {
    /// Corner radius (`pct` resolves against `min(width, height)`).
    pub radius: DimCoord,
    /// Curve profile for this corner.
    pub kind: CornerKind,
}

impl CornerSpec {
    /// Sharp right-angle corner (`radius = 0`).
    pub const SQUARE: Self = Self { radius: DimCoord::ZERO, kind: CornerKind::Round };

    /// Constructs a corner with `radius` and `kind`.
    #[inline]
    pub fn new(radius: impl Into<DimCoord>, kind: CornerKind) -> Self {
        let r = radius.into();
        Self { radius: DimCoord::new(r.pct.max(0.0), r.px.max(0.0)), kind: kind.canonical() }
    }

    /// Standard circular rounded corner.
    #[inline]
    pub fn round(radius: impl Into<DimCoord>) -> Self {
        Self::new(radius, CornerKind::Round)
    }

    /// Continuous G2 squircle corner.
    #[inline]
    pub fn squircle(radius: impl Into<DimCoord>) -> Self {
        Self::new(radius, CornerKind::Squircle)
    }

    /// Straight chamfered corner (`bevel`).
    #[inline]
    pub fn bevel(radius: impl Into<DimCoord>) -> Self {
        Self::new(radius, CornerKind::Bevel)
    }

    /// Concave circular corner (`scoop`).
    #[inline]
    pub fn scoop(radius: impl Into<DimCoord>) -> Self {
        Self::new(radius, CornerKind::Scoop)
    }

    /// Concave 90° step corner (`notch`).
    #[inline]
    pub fn notch(radius: impl Into<DimCoord>) -> Self {
        Self::new(radius, CornerKind::Notch)
    }

    /// Superellipse corner with exponent parameter `k` (`k = 1` round, `k = 2` squircle, `k = 0` bevel, `k = -1` scoop).
    #[inline]
    pub fn superellipse(radius: impl Into<DimCoord>, k: f32) -> Self {
        Self::new(radius, CornerKind::Superellipse(k))
    }

    /// G2 continuous corner with smoothing `s` (`0` round, `1` squircle).
    #[inline]
    pub fn smooth(radius: impl Into<DimCoord>, s: f32) -> Self {
        Self::new(radius, CornerKind::Smooth(s))
    }
}

/// One vertex of a [`BoxShape::RoundedPolygon`] with responsive coordinates and per-vertex fillet.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PolyVertex {
    /// Horizontal vertex coordinate (`pct * width + px`).
    pub x: DimCoord,
    /// Vertical vertex coordinate (`pct * height + px`).
    pub y: DimCoord,
    /// Corner rounding radius in logical pixels (`0.0` = sharp vertex).
    pub radius: f32,
    /// G2 continuous corner smoothing in `0.0..=1.0` (`0.0` = circular arc, `1.0` = full clothoid).
    pub smoothing: f32,
}

impl PolyVertex {
    /// Constructs a sharp polygon vertex at `(x, y)`.
    #[inline]
    pub const fn new(x: DimCoord, y: DimCoord) -> Self {
        Self { x, y, radius: 0.0, smoothing: 0.0 }
    }

    /// Sets the corner fillet radius in logical pixels (clamped to `>= 0.0`).
    #[inline]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = if radius.is_finite() && radius > 0.0 { radius } else { 0.0 };
        self
    }

    /// Sets the G2 corner smoothing factor (clamped to `0.0..=1.0`).
    #[inline]
    pub const fn with_smoothing(mut self, smoothing: f32) -> Self {
        self.smoothing = if smoothing.is_finite() {
            if smoothing < 0.0 {
                0.0
            } else if smoothing > 1.0 {
                1.0
            } else {
                smoothing
            }
        } else {
            0.0
        };
        self
    }
}

impl From<(DimCoord, DimCoord)> for PolyVertex {
    #[inline]
    fn from((x, y): (DimCoord, DimCoord)) -> Self {
        Self::new(x, y)
    }
}

/// One responsive path command in [`BoxShape::Path`] (box-relative `DimCoord` coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeCmd {
    /// Move current point to `(x, y)`.
    MoveTo(DimCoord, DimCoord),
    /// Straight line segment to `(x, y)`.
    LineTo(DimCoord, DimCoord),
    /// Quadratic Bézier curve with control point `(cx, cy)` and endpoint `(x, y)`.
    QuadTo {
        /// Control point X.
        cx: DimCoord,
        /// Control point Y.
        cy: DimCoord,
        /// Endpoint X.
        x: DimCoord,
        /// Endpoint Y.
        y: DimCoord,
    },
    /// Cubic Bézier curve with control points `(c1x, c1y)`, `(c2x, c2y)` and endpoint `(x, y)`.
    CubicTo {
        /// First control point X.
        c1x: DimCoord,
        /// First control point Y.
        c1y: DimCoord,
        /// Second control point X.
        c2x: DimCoord,
        /// Second control point Y.
        c2y: DimCoord,
        /// Endpoint X.
        x: DimCoord,
        /// Endpoint Y.
        y: DimCoord,
    },
    /// Close the current subpath.
    Close,
}

/// Fill rule used for arbitrary [`BoxShape::Path`] shapes (CSS `clip-path: path(...)` defaults
/// to `NonZero`, whereas `BoxShape::path` / explicit `evenodd` uses `EvenOdd`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ShapeFillRule {
    /// Even-odd parity fill rule (`evenodd`).
    #[default]
    EvenOdd = 0,
    /// Non-zero winding fill rule (`nonzero`, CSS `path()` default).
    NonZero = 1,
}

/// Arbitrary responsive path paired with its [`ShapeFillRule`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShapePath {
    /// Path command stream.
    pub cmds: Arc<[ShapeCmd]>,
    /// Fill rule (`EvenOdd` or `NonZero`).
    pub fill_rule: ShapeFillRule,
}

impl core::ops::Deref for ShapePath {
    type Target = [ShapeCmd];

    #[inline]
    fn deref(&self) -> &[ShapeCmd] {
        &self.cmds
    }
}

/// Unified responsive box shape defining fill, inner border, shadow, outline, overflow clip,
/// and hit-testing geometry across every backend.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BoxShape {
    /// No custom shape (falls back to standard `Visual::border_radius` + `Visual::corner_curve`).
    #[default]
    None,
    /// Rectangle with per-corner radius and curve profile (`[TL, TR, BR, BL]`).
    Rect {
        /// Per-corner specifications in CSS clockwise order `[TL, TR, BR, BL]`.
        corners: [CornerSpec; 4],
    },
    /// Closed polygon with responsive vertices and per-vertex circular/G2 rounding.
    RoundedPolygon(Arc<[PolyVertex]>),
    /// Pill / stadium (`radius = min(w, h) / 2`).
    Capsule,
    /// Circle with responsive center `(cx, cy)` and `radius` (`pct` relative to `hypot(w, h) / sqrt(2)`).
    Circle {
        /// Horizontal center.
        cx: DimCoord,
        /// Vertical center.
        cy: DimCoord,
        /// Circle radius.
        radius: DimCoord,
    },
    /// Ellipse with responsive center `(cx, cy)` and semi-axes `(rx, ry)`.
    Ellipse {
        /// Horizontal center.
        cx: DimCoord,
        /// Vertical center.
        cy: DimCoord,
        /// Horizontal semi-axis.
        rx: DimCoord,
        /// Vertical semi-axis.
        ry: DimCoord,
    },
    /// Inset rectangle with responsive edge insets and per-corner specs (`[TL, TR, BR, BL]`).
    Inset {
        /// Top edge inset.
        top: DimCoord,
        /// Right edge inset.
        right: DimCoord,
        /// Bottom edge inset.
        bottom: DimCoord,
        /// Left edge inset.
        left: DimCoord,
        /// Per-corner specifications `[TL, TR, BR, BL]`.
        corners: [CornerSpec; 4],
    },
    /// Arbitrary responsive path (equivalent to CSS `shape(...)` / `path(...)`).
    Path(ShapePath),
}

impl BoxShape {
    /// Returns the fill rule of this shape (`EvenOdd` for all geometric shapes, authored rule for
    /// [`BoxShape::Path`]).
    #[inline]
    pub const fn fill_rule(&self) -> ShapeFillRule {
        match self {
            Self::Path(p) => p.fill_rule,
            _ => ShapeFillRule::EvenOdd,
        }
    }
    /// Returns `true` when this shape is [`BoxShape::None`].
    #[inline]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Rounded rect `(x, y, width, height)` in a `box_w x box_h` border box as a pixel
    /// [`BoxShape::Inset`] (insets go negative where the rect extends past the box).
    #[inline]
    pub fn inset_rect(x: f32, y: f32, width: f32, height: f32, radius: f32, box_w: f32, box_h: f32) -> Self {
        Self::Inset {
            top: DimCoord::px(y),
            right: DimCoord::px(box_w - (x + width)),
            bottom: DimCoord::px(box_h - (y + height)),
            left: DimCoord::px(x),
            corners: [CornerSpec::round(radius); 4],
        }
    }
}
