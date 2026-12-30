//! [`DragConfig`]: which axes move, where they may rest, and how a release settles.

use nativeview_physics::{DecaySpec, RubberBandSpec, SpringSpec};

use crate::value::sanitize_bounds;

/// Default dimension (dp) the rubber band resists against ([`DragConfig::elastic_viewport`]).
pub const DEFAULT_ELASTIC_VIEWPORT: f32 = 400.0;

pub use crate::spec::DragAxis;

impl DragAxis {
    /// Whether the drag moves `[x, y]`.
    #[inline]
    pub const fn enabled(self) -> [bool; 2] {
        match self {
            Self::X => [true, false],
            Self::Y => [false, true],
            Self::Both => [true, true],
        }
    }

    /// The pan recognizer that moves only these axes.
    #[cfg(feature = "gestures")]
    pub(crate) fn pan_config(self) -> nativeview_gestures::PanConfig {
        use nativeview_gestures::PanConfig;
        match self {
            Self::X => PanConfig::horizontal(),
            Self::Y => PanConfig::vertical(),
            Self::Both => PanConfig::new(),
        }
    }
}

/// Where a dragged value may rest (dp, in the bound value's own units). Infinite sides are
/// unbounded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragBounds {
    /// Lowest resting x.
    pub min_x: f32,
    /// Highest resting x.
    pub max_x: f32,
    /// Lowest resting y.
    pub min_y: f32,
    /// Highest resting y.
    pub max_y: f32,
}

impl Default for DragBounds {
    #[inline]
    fn default() -> Self {
        Self::UNBOUNDED
    }
}

impl DragBounds {
    /// No bounds on either axis.
    pub const UNBOUNDED: Self = Self {
        min_x: f32::NEG_INFINITY,
        max_x: f32::INFINITY,
        min_y: f32::NEG_INFINITY,
        max_y: f32::INFINITY,
    };

    /// `[min, max]` horizontally, unbounded vertically.
    #[inline]
    pub fn x(min: f32, max: f32) -> Self {
        Self::UNBOUNDED.with_x(min, max)
    }

    /// `[min, max]` vertically, unbounded horizontally.
    #[inline]
    pub fn y(min: f32, max: f32) -> Self {
        Self::UNBOUNDED.with_y(min, max)
    }

    /// `[min_x, max_x] × [min_y, max_y]`.
    #[inline]
    pub fn rect(min_x: f32, max_x: f32, min_y: f32, max_y: f32) -> Self {
        Self::UNBOUNDED.with_x(min_x, max_x).with_y(min_y, max_y)
    }

    /// Replaces the horizontal range (swapped bounds are reordered; a NaN bound, or an infinite
    /// bound on the wrong side, leaves that side unbounded).
    #[inline]
    #[must_use]
    pub fn with_x(mut self, min: f32, max: f32) -> Self {
        (self.min_x, self.max_x) = sanitize_bounds(min, max);
        self
    }

    /// Replaces the vertical range (sanitized like [`Self::with_x`]).
    #[inline]
    #[must_use]
    pub fn with_y(mut self, min: f32, max: f32) -> Self {
        (self.min_y, self.max_y) = sanitize_bounds(min, max);
        self
    }

    /// `[[min_x, max_x], [min_y, max_y]]`, sanitized even when the fields were written directly.
    #[inline]
    pub fn ranges(&self) -> [(f32, f32); 2] {
        [sanitize_bounds(self.min_x, self.max_x), sanitize_bounds(self.min_y, self.max_y)]
    }
}

/// One axis maps between finger and displayed coordinates. A hard bound
/// clamps only on display: a grab during spring-back retains its raw origin.
#[derive(Clone, Copy)]
pub(crate) struct DragRange {
    pub bounds: (f32, f32),
    pub band: Option<RubberBandSpec>,
    pub viewport: f32,
}

impl DragRange {
    #[inline]
    pub fn shown(self, raw: f32) -> f32 {
        self.map(raw, RubberBandSpec::forward, |bound| bound)
    }

    #[inline]
    pub fn raw(self, shown: f32) -> f32 {
        self.map(shown, RubberBandSpec::inverse, |_| shown)
    }

    #[inline]
    fn map(
        self,
        value: f32,
        map_delta: impl FnOnce(RubberBandSpec, f32, f32) -> f32,
        rigid: impl FnOnce(f32) -> f32,
    ) -> f32 {
        let bound = value.clamp(self.bounds.0, self.bounds.1);
        match self.band {
            Some(rb) if value != bound => bound + map_delta(rb, value - bound, self.viewport),
            _ => rigid(bound),
        }
    }
}

/// How a `.drag(..)` / [`DragController`](super::DragController) moves its values and settles
/// them on release.
///
/// - While dragging, each enabled axis follows the finger; past [`DragBounds`] it resists with
///   [`RubberBandSpec`] (or stops at the bound without `elastic`).
/// - On release, an overscrolled axis springs back to its bound; with snap points, the axis
///   springs to the snap point nearest to where its momentum would stop
///   ([`DecaySpec::projected_distance`]); otherwise it coasts with `momentum`, springing into its
///   bound when it would fly past one (or stopping at it without `elastic`). Every spring starts
///   with the release velocity.
///
/// ```rust
/// use nativeview_motion::{DragAxis, DragConfig, SpringSpec};
///
/// // A bottom sheet with three detents (closed, half, open) in translate-y dp.
/// let sheet = DragConfig::new()
///     .axis(DragAxis::Y)
///     .bounds_y(0.0, 600.0)
///     .snap_points_y([0.0, 300.0, 600.0])
///     .spring(SpringSpec::snappy());
/// assert_eq!(sheet.snap_points()[1], [0.0, 300.0, 600.0]);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DragConfig {
    axis: DragAxis,
    bounds: DragBounds,
    elastic: Option<RubberBandSpec>,
    elastic_viewport: f32,
    momentum: Option<DecaySpec>,
    snap_points: [Vec<f32>; 2],
    spring: SpringSpec,
    reduced_motion_instant: bool,
    drag_listener: bool,
}

impl Default for DragConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl DragConfig {
    /// A free drag on both axes: unbounded, Apple rubber band, Apple momentum, snappy spring,
    /// instant settling under reduced motion.
    #[inline]
    pub fn new() -> Self {
        Self {
            axis: DragAxis::Both,
            bounds: DragBounds::UNBOUNDED,
            elastic: Some(RubberBandSpec::APPLE),
            elastic_viewport: DEFAULT_ELASTIC_VIEWPORT,
            momentum: Some(DecaySpec::apple()),
            snap_points: [Vec::new(), Vec::new()],
            spring: SpringSpec::snappy(),
            reduced_motion_instant: true,
            drag_listener: true,
        }
    }

    /// The axes the drag moves.
    #[must_use]
    pub fn axis(mut self, axis: DragAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Where the values may rest.
    #[must_use]
    pub fn bounds(mut self, bounds: DragBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// Horizontal resting range (see [`DragBounds::with_x`]).
    #[must_use]
    pub fn bounds_x(mut self, min: f32, max: f32) -> Self {
        self.bounds = self.bounds.with_x(min, max);
        self
    }

    /// Vertical resting range (see [`DragBounds::with_y`]).
    #[must_use]
    pub fn bounds_y(mut self, min: f32, max: f32) -> Self {
        self.bounds = self.bounds.with_y(min, max);
        self
    }

    /// Overscroll resistance past the bounds (`None`: the values stop at their bounds).
    #[must_use]
    pub fn elastic(mut self, elastic: Option<RubberBandSpec>) -> Self {
        self.elastic = elastic;
        self
    }

    /// The dimension (dp) the rubber band resists against: overscroll approaches it
    /// asymptotically (non-positive or non-finite values keep the default, `400`).
    #[must_use]
    pub fn elastic_viewport(mut self, dp: f32) -> Self {
        self.elastic_viewport = if dp.is_finite() && dp > 0.0 { dp } else { DEFAULT_ELASTIC_VIEWPORT };
        self
    }

    /// Release momentum (`None`: a release without snap points or overscroll stays put).
    #[must_use]
    pub fn momentum(mut self, momentum: Option<DecaySpec>) -> Self {
        self.momentum = momentum;
        self
    }

    /// Horizontal resting positions (non-finite entries are dropped, the rest sorted and
    /// deduplicated).
    #[must_use]
    pub fn snap_points_x(mut self, points: impl Into<Vec<f32>>) -> Self {
        self.snap_points[0] = sanitize_snaps(points.into());
        self
    }

    /// Vertical resting positions (sanitized like [`Self::snap_points_x`]).
    #[must_use]
    pub fn snap_points_y(mut self, points: impl Into<Vec<f32>>) -> Self {
        self.snap_points[1] = sanitize_snaps(points.into());
        self
    }

    /// The spring that settles overscroll and snap points.
    #[must_use]
    pub fn spring(mut self, spring: SpringSpec) -> Self {
        self.spring = spring;
        self
    }

    /// Whether release animations complete instantly (`true`, the default) or play normally while
    /// the `MotionValues` arena prefers reduced motion.
    #[must_use]
    pub fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.reduced_motion_instant = instant;
        self
    }

    /// Whether the target node itself listens for pan gestures (`true`, the default). Set to
    /// `false` with [`crate::DragControls`] when only a separate `.drag_handle(controls)` node
    /// should initiate drags.
    #[must_use]
    pub fn drag_listener(mut self, enabled: bool) -> Self {
        self.drag_listener = enabled;
        self
    }

    /// The axes the drag moves.
    #[inline]
    pub fn drag_axis(&self) -> DragAxis {
        self.axis
    }

    /// The resting bounds.
    #[inline]
    pub fn drag_bounds(&self) -> DragBounds {
        self.bounds
    }

    /// The overscroll resistance.
    #[inline]
    pub fn elastic_spec(&self) -> Option<RubberBandSpec> {
        self.elastic
    }

    /// The rubber band's dimension (dp).
    #[inline]
    pub fn elastic_viewport_dp(&self) -> f32 {
        self.elastic_viewport
    }

    /// The release momentum.
    #[inline]
    pub fn momentum_spec(&self) -> Option<DecaySpec> {
        self.momentum
    }

    /// `[x, y]` snap points (sorted, finite).
    #[inline]
    pub fn snap_points(&self) -> [&[f32]; 2] {
        [&self.snap_points[0], &self.snap_points[1]]
    }

    /// The settling spring.
    #[inline]
    pub fn spring_spec(&self) -> SpringSpec {
        self.spring
    }

    /// Whether release animations complete instantly under reduced motion.
    #[inline]
    pub fn is_reduced_motion_instant(&self) -> bool {
        self.reduced_motion_instant
    }

    /// Whether the target node attaches its own pan listener (`true` by default).
    #[inline]
    pub fn has_drag_listener(&self) -> bool {
        self.drag_listener
    }

    /// The pan recognizer matching [`Self::axis`]: `horizontal()` for [`DragAxis::X`],
    /// `vertical()` for [`DragAxis::Y`], a free pan for [`DragAxis::Both`].
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn pan_config(&self) -> nativeview_gestures::PanConfig {
        self.axis.pan_config()
    }
}

fn sanitize_snaps(mut points: Vec<f32>) -> Vec<f32> {
    points.retain(|p| p.is_finite());
    points.sort_by(f32::total_cmp);
    points.dedup();
    points
}
