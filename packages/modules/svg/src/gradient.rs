//! Gradients, 2D affine transforms, stroke dash patterns, and isolated layer effects for
//! [`crate::SvgPicture`] illustrations.

use std::sync::Arc;

use nativeview_abi::num::oklch::mix_srgb_rgba;
use nativeview_abi::ColorRgba;

/// How a gradient behaves outside its `[0, 1]` coordinate range (SVG `spreadMethod`).
///
/// The discriminant is the wire `u32` word (`as_u32` / `try_from_u32`, re-exported as
/// [`crate::SPREAD_PAD`] / [`crate::SPREAD_REFLECT`] / [`crate::SPREAD_REPEAT`]).
#[repr(u32)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Pad)]
pub enum SpreadMethod {
    /// Clamp to the nearest terminal stop color (`"pad"`).
    #[default]
    Pad = 0,
    /// Mirror the gradient alternately beyond `[0, 1]` (`"reflect"`).
    Reflect = 1,
    /// Repeat the gradient periodically beyond `[0, 1]` (`"repeat"`).
    Repeat = 2,
}

impl SpreadMethod {
    /// Canonical SVG `spreadMethod` attribute value.
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::Pad => "pad",
            Self::Reflect => "reflect",
            Self::Repeat => "repeat",
        }
    }
}

/// 2D affine transformation matrix in SVG `matrix(a b c d e f)` convention:
/// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2D {
    /// Horizontal scale / cosine term (`m00`).
    pub a: f32,
    /// Vertical skew / sine term (`m10`).
    pub b: f32,
    /// Horizontal skew / negative sine term (`m01`).
    pub c: f32,
    /// Vertical scale / cosine term (`m11`).
    pub d: f32,
    /// Horizontal translation (`tx`).
    pub e: f32,
    /// Vertical translation (`ty`).
    pub f: f32,
}

impl Default for Affine2D {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2D {
    /// Identity 2D affine matrix (`a=1, b=0, c=0, d=1, e=0, f=0`).
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Creates a matrix from `[a, b, c, d, e, f]`.
    #[inline]
    pub const fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Self {
        Self { a, b, c, d, e, f }
    }

    /// Returns `true` when this matrix is exactly the identity transform.
    #[inline]
    pub fn is_identity(self) -> bool {
        self.a == 1.0
            && self.b == 0.0
            && self.c == 0.0
            && self.d == 1.0
            && self.e == 0.0
            && self.f == 0.0
    }

    /// Transforms a 2D point `(x, y)` through this matrix.
    #[inline]
    pub fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// Uniform scale factor of a similarity transform (rotation, uniform scale, reflection,
    /// translation), or `None` for anisotropic transforms (non-uniform scale / skew).
    #[inline]
    pub fn similarity_scale(self) -> Option<f32> {
        let sx = self.a * self.a + self.b * self.b;
        let sy = self.c * self.c + self.d * self.d;
        let tolerance = 1e-4 * sx.max(sy);
        ((sx - sy).abs() <= tolerance && (self.a * self.c + self.b * self.d).abs() <= tolerance)
            .then(|| sx.sqrt())
    }

    /// Returns `true` when all six matrix components are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.c.is_finite()
            && self.d.is_finite()
            && self.e.is_finite()
            && self.f.is_finite()
    }
}

impl core::ops::Mul for Affine2D {
    type Output = Self;

    /// Matrix composition `self * rhs`: `rhs` transforms points first, then `self`.
    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }
}

/// One color stop along a gradient ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// Stop position in `[0.0, 1.0]`, monotonically non-decreasing across a gradient.
    pub offset: f32,
    /// Straight RGBA color at this stop.
    pub color: ColorRgba,
}

impl GradientStop {
    /// Creates a gradient stop at `offset` (`0.0..=1.0`) with straight `color`.
    #[inline]
    pub const fn new(offset: f32, color: ColorRgba) -> Self {
        Self { offset, color }
    }

    /// Color at `t` of `stops`, sorted by [`Self::offset`]. Before the first and after the last
    /// stop that stop's color holds; no stops are transparent.
    pub fn sample(stops: &[Self], t: f32) -> ColorRgba {
        let Some(next) = stops.iter().position(|s| t < s.offset) else {
            return stops.last().map_or(ColorRgba::TRANSPARENT, |s| s.color);
        };
        let b = stops[next];
        match next.checked_sub(1).map(|i| stops[i]) {
            Some(a) => mix_srgb_rgba(b.color, a.color, (t - a.offset) / (b.offset - a.offset)),
            None => b.color,
        }
    }
}

/// Linear color gradient in `userSpaceOnUse` coordinates (with optional [`Affine2D`] transform).
#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    /// Start point X coordinate.
    pub x1: f32,
    /// Start point Y coordinate.
    pub y1: f32,
    /// End point X coordinate.
    pub x2: f32,
    /// End point Y coordinate.
    pub y2: f32,
    /// Ordered color stops (`2..=MAX_SVG_GRADIENT_STOPS`).
    pub stops: Arc<[GradientStop]>,
    /// Out-of-range spread behavior (`Pad`, `Reflect`, or `Repeat`).
    pub spread: SpreadMethod,
    /// Affine transform from gradient space to `viewBox` user space.
    pub transform: Affine2D,
}

/// Radial color gradient in `userSpaceOnUse` coordinates (with focal circle and optional [`Affine2D`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    /// Outer (end) circle center X coordinate.
    pub cx: f32,
    /// Outer (end) circle center Y coordinate.
    pub cy: f32,
    /// Outer (end) circle radius (`>= 0.0`).
    pub r: f32,
    /// Focal (start) circle center X coordinate.
    pub fx: f32,
    /// Focal (start) circle center Y coordinate.
    pub fy: f32,
    /// Focal (start) circle radius (`>= 0.0`).
    pub fr: f32,
    /// Ordered color stops (`2..=MAX_SVG_GRADIENT_STOPS`).
    pub stops: Arc<[GradientStop]>,
    /// Out-of-range spread behavior (`Pad`, `Reflect`, or `Repeat`).
    pub spread: SpreadMethod,
    /// Affine transform from gradient space to `viewBox` user space.
    pub transform: Affine2D,
}

/// Linear or radial gradient paint server attached to a shape's fill or stroke.
#[derive(Debug, Clone, PartialEq)]
pub enum Gradient {
    /// Linear gradient between `(x1, y1)` and `(x2, y2)`.
    Linear(LinearGradient),
    /// Radial gradient between focal circle `(fx, fy, fr)` and end circle `(cx, cy, r)`.
    Radial(RadialGradient),
}

impl Gradient {
    /// Returns the gradient's color stops.
    #[inline]
    pub fn stops(&self) -> &[GradientStop] {
        match self {
            Self::Linear(g) => &g.stops,
            Self::Radial(g) => &g.stops,
        }
    }

    /// Returns the gradient's spread method.
    #[inline]
    pub const fn spread(&self) -> SpreadMethod {
        match self {
            Self::Linear(g) => g.spread,
            Self::Radial(g) => g.spread,
        }
    }

    /// Returns the gradient's affine transform.
    #[inline]
    pub const fn transform(&self) -> Affine2D {
        match self {
            Self::Linear(g) => g.transform,
            Self::Radial(g) => g.transform,
        }
    }
}

impl From<LinearGradient> for Gradient {
    #[inline]
    fn from(g: LinearGradient) -> Self {
        Self::Linear(g)
    }
}

impl From<RadialGradient> for Gradient {
    #[inline]
    fn from(g: RadialGradient) -> Self {
        Self::Radial(g)
    }
}

/// Stroke dash pattern (`stroke-dasharray` pairs and `stroke-dashoffset`).
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeDash {
    /// Alternating `(on, off)` dash lengths (`1..=MAX_SVG_DASH_PAIRS`, non-negative, at least one `> 0`).
    pub pairs: Arc<[(f32, f32)]>,
    /// Phase offset along the dash pattern (`stroke-dashoffset`).
    pub offset: f32,
}

impl StrokeDash {
    /// Creates a stroke dash pattern from `(on, off)` length pairs and phase `offset`.
    #[inline]
    pub fn new(pairs: impl Into<Vec<(f32, f32)>>, offset: f32) -> Self {
        Self {
            pairs: Arc::from(pairs.into()),
            offset,
        }
    }
}

/// Drop shadow filter effect (`<feDropShadow>`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropShadow {
    /// Horizontal shadow offset in `viewBox` units.
    pub dx: f32,
    /// Vertical shadow offset in `viewBox` units.
    pub dy: f32,
    /// Gaussian blur standard deviation (`>= 0.0`).
    pub sigma: f32,
    /// Shadow flood color (straight RGBA).
    pub color: ColorRgba,
}

/// Morphological filter operator (`<feMorphology operator="erode|dilate">`).
#[repr(u32)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Erode)]
pub enum MorphologyOperator {
    /// Shrinks bright/opaque regions (`operator="erode"`).
    #[default]
    Erode = 0,
    /// Expands bright/opaque regions (`operator="dilate"`).
    Dilate = 1,
}

impl MorphologyOperator {
    /// Canonical SVG `operator` attribute keyword.
    #[inline]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::Erode => "erode",
            Self::Dilate => "dilate",
        }
    }
}

/// Morphological dilation or erosion filter effect (`<feMorphology>`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphologyEffect {
    /// Whether to erode or dilate.
    pub operator: MorphologyOperator,
    /// Horizontal radius in `viewBox` units (`>= 0.0`).
    pub rx: f32,
    /// Vertical radius in `viewBox` units (`>= 0.0`).
    pub ry: f32,
}

impl MorphologyEffect {
    /// Creates an active morphology effect (`rx`, `ry` clamped non-negative).
    #[inline]
    pub const fn new(operator: MorphologyOperator, rx: f32, ry: f32) -> Self {
        Self { operator, rx, ry }
    }

    /// Returns `true` when at least one radius is positive and finite.
    #[inline]
    pub fn is_active(self) -> bool {
        (self.rx.is_finite() && self.rx > 0.0) || (self.ry.is_finite() && self.ry > 0.0)
    }
}

/// Compositing and filter parameters for an isolated [`crate::SvgItem::Layer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerEffect {
    /// Layer opacity in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Gaussian blur standard deviation (`>= 0.0`; `0.0` disables blur).
    pub blur_sigma: f32,
    /// Optional drop shadow applied to the layer.
    pub drop_shadow: Option<DropShadow>,
    /// Optional morphological filter (`<feMorphology>`) applied before blur/drop-shadow.
    pub morphology: Option<MorphologyEffect>,
    /// Signed spread radius on [`Self::drop_shadow`] (`> 0` dilates, `< 0` erodes `SourceAlpha`).
    pub shadow_spread: f32,
}

impl Default for LayerEffect {
    #[inline]
    fn default() -> Self {
        Self {
            opacity: 1.0,
            blur_sigma: 0.0,
            drop_shadow: None,
            morphology: None,
            shadow_spread: 0.0,
        }
    }
}

impl LayerEffect {
    /// Creates an opacity-only layer effect.
    #[inline]
    pub const fn opacity(opacity: f32) -> Self {
        Self {
            opacity,
            blur_sigma: 0.0,
            drop_shadow: None,
            morphology: None,
            shadow_spread: 0.0,
        }
    }

    /// Creates a Gaussian blur layer effect.
    #[inline]
    pub const fn blur(blur_sigma: f32) -> Self {
        Self {
            opacity: 1.0,
            blur_sigma,
            drop_shadow: None,
            morphology: None,
            shadow_spread: 0.0,
        }
    }

    /// Creates a drop-shadow layer effect.
    #[inline]
    pub const fn drop_shadow(shadow: DropShadow) -> Self {
        Self {
            opacity: 1.0,
            blur_sigma: 0.0,
            drop_shadow: Some(shadow),
            morphology: None,
            shadow_spread: 0.0,
        }
    }

    /// Creates a drop-shadow layer effect with signed `spread` (`> 0` dilate, `< 0` erode).
    #[inline]
    pub const fn drop_shadow_with_spread(shadow: DropShadow, spread: f32) -> Self {
        Self {
            opacity: 1.0,
            blur_sigma: 0.0,
            drop_shadow: Some(shadow),
            morphology: None,
            shadow_spread: spread,
        }
    }

    /// Creates a morphological (`<feMorphology>`) layer effect.
    #[inline]
    pub const fn morphology(operator: MorphologyOperator, rx: f32, ry: f32) -> Self {
        Self {
            opacity: 1.0,
            blur_sigma: 0.0,
            drop_shadow: None,
            morphology: Some(MorphologyEffect { operator, rx, ry }),
            shadow_spread: 0.0,
        }
    }

    /// Returns `true` when this layer carries an active foreground morphology or shadow spread.
    #[inline]
    pub fn has_morphology_or_spread(&self) -> bool {
        self.morphology.is_some_and(MorphologyEffect::is_active)
            || (self.drop_shadow.is_some_and(|s| s.color.a > 0)
                && self.shadow_spread.is_finite()
                && self.shadow_spread != 0.0)
    }

    /// Returns `true` when at least one visual effect (opacity `< 1`, blur, morphology, or visible
    /// drop shadow) is active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.opacity < 1.0
            || self.blur_sigma > 0.0
            || self.morphology.is_some_and(MorphologyEffect::is_active)
            || self.drop_shadow.is_some_and(|s| s.color.a > 0)
    }

    /// Returns `true` when this layer requires an SVG `<filter>` definition in `<defs>`.
    #[inline]
    pub fn needs_filter_def(&self) -> bool {
        self.blur_sigma > 0.0
            || self.morphology.is_some_and(MorphologyEffect::is_active)
            || self.drop_shadow.is_some_and(|s| s.color.a > 0)
    }
}

/// A gradient being collected from `GradientStop` ops by a renderer, finished into its shader.
pub trait OpenGradientBuilder {
    /// The renderer's finished gradient (shader).
    type Finished;
    /// The paint slot ([`crate::GRADIENT_SLOT_FILL`] / [`crate::GRADIENT_SLOT_STROKE`]) and the
    /// finished gradient, `None` when it cannot paint (fewer than two stops).
    fn finish(self) -> (u32, Option<Self::Finished>);
}

/// Gradients a renderer holds for the next painted path: the open one receiving stops and the
/// finished fill / stroke gradients.
#[derive(Debug)]
pub struct PathGradients<B: OpenGradientBuilder> {
    /// Gradient receiving `GradientStop`s.
    pub open: Option<B>,
    /// Finished fill gradient.
    pub fill: Option<B::Finished>,
    /// Finished stroke gradient.
    pub stroke: Option<B::Finished>,
}

impl<B: OpenGradientBuilder> Default for PathGradients<B> {
    fn default() -> Self {
        Self { open: None, fill: None, stroke: None }
    }
}

impl<B: OpenGradientBuilder> PathGradients<B> {
    /// Finishes the open gradient into its fill or stroke slot.
    pub fn flush_open(&mut self) {
        if let Some(open) = self.open.take() {
            let (slot, finished) = open.finish();
            if slot == crate::GRADIENT_SLOT_FILL {
                self.fill = finished;
            } else {
                self.stroke = finished;
            }
        }
    }
}
