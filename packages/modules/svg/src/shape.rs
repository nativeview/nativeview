//! Typed vector shape geometry and paint enums (`StrokeCap`, `StrokeJoin`, `FillRule`,
//! `VectorPathCmd`, `Paint`, `VectorShape`).

use core::mem::size_of;
use std::sync::Arc;

use nativeview_abi::ColorRgba;

use crate::gradient::{Gradient, GradientStop, LayerEffect, StrokeDash};

/// Stroke line-cap style matching SVG `stroke-linecap` (`round` / `butt` / `square`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum StrokeCap {
    /// Semicircular cap extending half the stroke width beyond path endpoints (`"round"`).
    #[default]
    Round = 0,
    /// Flat cap ending flush with path endpoints (`"butt"`).
    Butt = 1,
    /// Square cap extending half the stroke width beyond path endpoints (`"square"`).
    Square = 2,
}

impl StrokeCap {
    /// Canonical SVG `stroke-linecap` attribute value.
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Butt => "butt",
            Self::Square => "square",
        }
    }
}

/// Stroke line-join style matching SVG `stroke-linejoin` (`round` / `miter` / `bevel`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum StrokeJoin {
    /// Circular arc join between connected segments (`"round"`).
    #[default]
    Round = 0,
    /// Sharp corner extending outer edges until they meet (`"miter"`).
    Miter = 1,
    /// Flat beveled corner between outer edges (`"bevel"`).
    Bevel = 2,
}

impl StrokeJoin {
    /// Canonical SVG `stroke-linejoin` attribute value.
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Miter => "miter",
            Self::Bevel => "bevel",
        }
    }
}

/// Polygon fill rule matching SVG `fill-rule` (`nonzero` / `evenodd`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Standard non-zero winding rule (`"nonzero"`).
    #[default]
    NonZero = 0,
    /// Alternating even-odd parity rule (`"evenodd"`).
    EvenOdd = 1,
}

impl FillRule {
    /// Canonical SVG `fill-rule` attribute value.
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::NonZero => "nonzero",
            Self::EvenOdd => "evenodd",
        }
    }
}

/// Typed vector path segment command in `SvgPicture` viewBox coordinate space, unified onto
/// [`nativeview_abi::svg_path::SvgPathCmd`].
pub use nativeview_abi::svg_path::SvgPathCmd as VectorPathCmd;

/// What one fill or stroke paints with. A node `tint` is CSS `color` for the picture: it reaches
/// only `currentColor` paints, never fixed colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// A fixed color (its authored opacity folded into `a`).
    Color(ColorRgba),
    /// SVG `currentColor`: the node tint, or the inherited text color when untinted (opaque black
    /// when unset), at `alpha / 255` opacity (the authored `fill-opacity` / `stroke-opacity`).
    CurrentColor {
        /// Authored paint opacity in `0..=255` multiplied with the resolved tint alpha.
        alpha: u8,
    },
}

impl Paint {
    /// Opaque `currentColor`.
    pub const CURRENT_COLOR: Self = Self::CurrentColor { alpha: 255 };

    /// The color painted under an optional node `tint`; every native host driver mirrors it
    /// bit-exactly: `currentColor` takes `tint.rgb` and `(tint.a * alpha + 127) / 255`.
    #[inline]
    pub const fn resolve(self, tint: Option<ColorRgba>) -> ColorRgba {
        match (self, tint) {
            (Self::Color(c), _) => c,
            (Self::CurrentColor { alpha }, None) => ColorRgba::rgba(0, 0, 0, alpha),
            (Self::CurrentColor { alpha }, Some(t)) => {
                ColorRgba { a: ((t.a as u32 * alpha as u32 + 127) / 255) as u8, ..t }
            }
        }
    }

    /// Returns `true` when this paint resolves dynamically from the node tint (`currentColor`).
    #[inline]
    pub const fn is_current_color(self) -> bool {
        matches!(self, Self::CurrentColor { .. })
    }
}

impl From<ColorRgba> for Paint {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Color(color)
    }
}

/// One vector path shape with optional fill, optional stroke, stroke width/cap/join, and fill rule.
///
/// # Examples
///
/// ```rust
/// use nativeview_svg::{ColorRgba, FillRule, Paint, StrokeCap, VectorPathCmd, VectorShape};
///
/// let shape = VectorShape::filled(
///     vec![VectorPathCmd::MoveTo(0.0, 0.0), VectorPathCmd::LineTo(12.0, 12.0), VectorPathCmd::Close],
///     Paint::CURRENT_COLOR,
/// )
/// .with_stroke(ColorRgba::rgb(0, 0, 0), 1.5)
/// .with_stroke_cap(StrokeCap::Square)
/// .with_fill_rule(FillRule::EvenOdd);
///
/// assert_eq!(shape.stroke_width, 1.5);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct VectorShape {
    /// Immutable sequence of absolute path drawing commands in `viewBox` space.
    pub path: Arc<[VectorPathCmd]>,
    /// Optional solid or `currentColor` fill paint (`None` when unfilled or using [`Self::fill_gradient`]).
    pub fill: Option<Paint>,
    /// Optional solid or `currentColor` stroke paint (`None` when unstroked or using [`Self::stroke_gradient`]).
    pub stroke: Option<Paint>,
    /// Stroke width in `viewBox` coordinate units (`>= 0.0`).
    pub stroke_width: f32,
    /// Line cap style applied to open stroke endpoints.
    pub stroke_cap: StrokeCap,
    /// Line join style applied at sharp corners between stroked segments.
    pub stroke_join: StrokeJoin,
    /// Polygon fill winding rule (`NonZero` or `EvenOdd`).
    pub fill_rule: FillRule,
    /// Optional gradient fill paint (mutually exclusive with [`Self::fill`]).
    pub fill_gradient: Option<Gradient>,
    /// Optional gradient stroke paint (mutually exclusive with [`Self::stroke`]).
    pub stroke_gradient: Option<Gradient>,
    /// Optional stroke dash pattern (`stroke-dasharray` / `stroke-dashoffset`).
    pub stroke_dash: Option<StrokeDash>,
}

impl VectorShape {
    /// Creates a filled vector shape with `FillRule::NonZero`.
    pub fn filled(path: impl Into<Vec<VectorPathCmd>>, paint: impl Into<Paint>) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: Some(paint.into()),
            stroke: None,
            stroke_width: 0.0,
            stroke_cap: StrokeCap::Round,
            stroke_join: StrokeJoin::Round,
            fill_rule: FillRule::NonZero,
            fill_gradient: None,
            stroke_gradient: None,
            stroke_dash: None,
        }
    }

    /// Creates a gradient-filled vector shape with `FillRule::NonZero`.
    pub fn filled_gradient(path: impl Into<Vec<VectorPathCmd>>, gradient: impl Into<Gradient>) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: None,
            stroke: None,
            stroke_width: 0.0,
            stroke_cap: StrokeCap::Round,
            stroke_join: StrokeJoin::Round,
            fill_rule: FillRule::NonZero,
            fill_gradient: Some(gradient.into()),
            stroke_gradient: None,
            stroke_dash: None,
        }
    }

    /// Creates a stroked vector shape with no fill (round caps and joins by default).
    pub fn stroked(
        path: impl Into<Vec<VectorPathCmd>>,
        paint: impl Into<Paint>,
        stroke_width: f32,
    ) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: None,
            stroke: Some(paint.into()),
            stroke_width: if stroke_width.is_finite() {
                stroke_width.max(0.0)
            } else {
                0.0
            },
            stroke_cap: StrokeCap::Round,
            stroke_join: StrokeJoin::Round,
            fill_rule: FillRule::NonZero,
            fill_gradient: None,
            stroke_gradient: None,
            stroke_dash: None,
        }
    }

    /// Creates a gradient-stroked vector shape with no fill (round caps and joins by default).
    pub fn stroked_gradient(
        path: impl Into<Vec<VectorPathCmd>>,
        gradient: impl Into<Gradient>,
        stroke_width: f32,
    ) -> Self {
        Self {
            path: Arc::from(path.into()),
            fill: None,
            stroke: None,
            stroke_width: if stroke_width.is_finite() {
                stroke_width.max(0.0)
            } else {
                0.0
            },
            stroke_cap: StrokeCap::Round,
            stroke_join: StrokeJoin::Round,
            fill_rule: FillRule::NonZero,
            fill_gradient: None,
            stroke_gradient: Some(gradient.into()),
            stroke_dash: None,
        }
    }

    /// Sets the [`FillRule`] (`NonZero` or `EvenOdd`).
    #[inline]
    pub fn with_fill_rule(mut self, fill_rule: FillRule) -> Self {
        self.fill_rule = fill_rule;
        self
    }

    /// Sets a gradient fill paint (clears any solid/currentColor `fill`).
    #[inline]
    pub fn with_fill_gradient(mut self, gradient: impl Into<Gradient>) -> Self {
        self.fill = None;
        self.fill_gradient = Some(gradient.into());
        self
    }

    /// Sets the stroke paint and width (clears any `stroke_gradient`).
    #[inline]
    pub fn with_stroke(mut self, paint: impl Into<Paint>, width: f32) -> Self {
        self.stroke = Some(paint.into());
        self.stroke_gradient = None;
        self.stroke_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sets a gradient stroke paint and width (clears any solid/currentColor `stroke`).
    #[inline]
    pub fn with_stroke_gradient(mut self, gradient: impl Into<Gradient>, width: f32) -> Self {
        self.stroke = None;
        self.stroke_gradient = Some(gradient.into());
        self.stroke_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sets the stroke dash pattern (`stroke-dasharray` / `stroke-dashoffset`).
    #[inline]
    pub fn with_stroke_dash(mut self, dash: StrokeDash) -> Self {
        self.stroke_dash = Some(dash);
        self
    }

    /// Sets the stroke line cap style.
    #[inline]
    pub fn with_stroke_cap(mut self, cap: StrokeCap) -> Self {
        self.stroke_cap = cap;
        self
    }

    /// Sets the stroke line join style.
    #[inline]
    pub fn with_stroke_join(mut self, join: StrokeJoin) -> Self {
        self.stroke_join = join;
        self
    }

    /// Resolves effective `(fill, stroke)` colors under an optional node `tint` (see
    /// [`Paint::resolve`]); a tint never adds a missing fill or stroke.
    #[inline]
    pub fn effective_colors(&self, tint: Option<ColorRgba>) -> (Option<ColorRgba>, Option<ColorRgba>) {
        effective_colors(self.fill, self.stroke, tint)
    }

    /// Estimated heap bytes owned by this shape's variable-length buffers (path commands,
    /// gradient stops, and stroke dash pairs), excluding `size_of::<VectorShape>()`.
    pub(crate) fn extra_heap_bytes(&self) -> usize {
        let path_bytes = self.path.len().saturating_mul(size_of::<VectorPathCmd>());
        let fill_grad_bytes = self
            .fill_gradient
            .as_ref()
            .map_or(0, |g| g.stops().len().saturating_mul(size_of::<GradientStop>()));
        let stroke_grad_bytes = self
            .stroke_gradient
            .as_ref()
            .map_or(0, |g| g.stops().len().saturating_mul(size_of::<GradientStop>()));
        let dash_bytes = self
            .stroke_dash
            .as_ref()
            .map_or(0, |d| d.pairs.len().saturating_mul(size_of::<(f32, f32)>()));
        path_bytes
            .saturating_add(fill_grad_bytes)
            .saturating_add(stroke_grad_bytes)
            .saturating_add(dash_bytes)
    }
}

/// One node in an [`crate::SvgPicture`] scene tree: a painted shape, a clipped group, or an
/// isolated compositing/filter layer.
#[derive(Debug, Clone, PartialEq)]
pub enum SvgItem {
    /// A single painted vector shape.
    Shape(VectorShape),
    /// A clip scope restricting `children` to the interior of `path` under `fill_rule`.
    Clip {
        /// Clipping path commands in `viewBox` space.
        path: Arc<[VectorPathCmd]>,
        /// Winding rule for the clipping path.
        fill_rule: FillRule,
        /// Clipped child items.
        children: Arc<[SvgItem]>,
    },
    /// An isolated compositing layer (opacity, Gaussian blur, and/or drop shadow) around `children`.
    Layer {
        /// Layer opacity and filter effects.
        effect: LayerEffect,
        /// Child items composited inside this layer.
        children: Arc<[SvgItem]>,
    },
}

/// Estimated heap bytes owned by a slice of [`SvgItem`]s and all nested children/buffers.
pub(crate) fn items_estimated_heap_bytes(items: &[SvgItem]) -> usize {
    let mut total = items.len().saturating_mul(size_of::<SvgItem>());
    for item in items {
        match item {
            SvgItem::Shape(s) => {
                total = total.saturating_add(s.extra_heap_bytes());
            }
            SvgItem::Clip { path, children, .. } => {
                total = total
                    .saturating_add(path.len().saturating_mul(size_of::<VectorPathCmd>()))
                    .saturating_add(items_estimated_heap_bytes(children));
            }
            SvgItem::Layer { children, .. } => {
                total = total.saturating_add(items_estimated_heap_bytes(children));
            }
        }
    }
    total
}

#[inline]
pub(crate) fn effective_colors(
    fill: Option<Paint>,
    stroke: Option<Paint>,
    tint: Option<ColorRgba>,
) -> (Option<ColorRgba>, Option<ColorRgba>) {
    (fill.map(|p| p.resolve(tint)), stroke.map(|p| p.resolve(tint)))
}
