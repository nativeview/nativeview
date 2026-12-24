//! Corner-shape channel: a node's corner geometry ([`CornerValue`]) and its transition
//! ([`CornerAnim`]), interpolated with [`RectShape::lerp`] (per-corner radius and the CSS
//! superellipse corner-kind interpolation).
//!
//! Corner kinds do not decompose into independent spring axes, so the channel animates a scalar
//! progress `0 -> 1` between two rect shapes. A retarget mid-flight starts from the presented
//! shape, like a CSS transition of a non-additive property; a spring progress may overshoot, which
//! extrapolates radii (never below zero) and holds the end corner kind.

use nativeview_engine::shape::ShapeLerp;
use nativeview_store::NodeStore;
use nativeview_tables::shape::{BoxShapeRes, BoxShapeView, CornerKind, RectShape};
use nativeview_tables::tables::{CornerCurve, CornerShapeKind};

use crate::spring::MotionPreference;
use crate::table::TransitionSpec;

use super::channel::ScalarAnim;

/// The corner geometry a node paints with: its rect-like `Visual::border_shape`, else the uniform
/// rect of its scalar `border_radius` and corner curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerValue {
    /// The geometry; `None` when the authored border shape is not rect-like (polygon, path,
    /// circle, ellipse), so its corners switch instead of animating.
    pub shape: Option<RectShape>,
    /// The geometry comes from an authored `border_shape`, not the scalar radius and curve.
    pub authored: bool,
}

impl Default for CornerValue {
    fn default() -> Self {
        Self::scalar(0.0, CornerCurve::Circular)
    }
}

impl CornerValue {
    /// The uniform corners of a scalar `radius`, `corner_shape`, and `curve`.
    #[inline]
    pub fn scalar(radius: f32, curve: CornerCurve) -> Self {
        Self::scalar_shaped(radius, CornerShapeKind::Round, curve)
    }

    /// The uniform corners of a scalar `radius`, `corner_shape`, and `curve`.
    #[inline]
    pub fn scalar_shaped(radius: f32, corner_shape: CornerShapeKind, curve: CornerCurve) -> Self {
        let (r, kind) = match corner_shape {
            CornerShapeKind::Round => (
                radius,
                match curve {
                    CornerCurve::Circular => CornerKind::Round,
                    CornerCurve::Continuous => CornerKind::Squircle,
                },
            ),
            CornerShapeKind::Square => (0.0, CornerKind::Round),
            other => (radius, other.to_corner_kind()),
        };
        Self { shape: Some(RectShape::uniform(r, kind)), authored: false }
    }

    /// The corners of a node whose `border_shape` is `shape` (`None` or `BoxShape::None` for none)
    /// with scalar `radius` and `curve`.
    #[inline]
    pub fn of(shape: Option<BoxShapeView<'_>>, radius: f32, curve: CornerCurve) -> Self {
        Self::of_shaped(shape, radius, CornerShapeKind::Round, curve)
    }

    /// The corners of a node whose `border_shape` is `shape` composed with scalar `radius`,
    /// `corner_shape`, and `curve`.
    #[inline]
    pub fn of_shaped(
        shape: Option<BoxShapeView<'_>>,
        radius: f32,
        corner_shape: CornerShapeKind,
        curve: CornerCurve,
    ) -> Self {
        if let Some(composed) =
            RectShape::resolve_composed(radius, corner_shape, curve, false, false, shape)
        {
            return Self { shape: Some(composed), authored: shape.is_some_and(|s| !s.is_none()) };
        }
        match shape.filter(|s| !s.is_none()) {
            Some(s) => Self { shape: RectShape::of_view(s), authored: true },
            None => Self::scalar_shaped(radius, corner_shape, curve),
        }
    }

    /// The corners `store` holds for a node's `Visual` row `v`.
    #[inline]
    pub fn of_visual(store: &NodeStore, v: nativeview_tables::tables::VisualRef<'_>) -> Self {
        let shape = (!v.border_shape().is_none()).then(|| store.resource::<BoxShapeRes>(v.border_shape())).flatten();
        Self::of_shaped(shape, v.border_radius(), v.corner_shape(), v.corner_curve())
    }

    /// `self` with a scalar radius of `radius` (authored shapes are unchanged): the presented
    /// corners while the `border_radius` channel animates.
    #[inline]
    #[must_use]
    pub fn with_scalar_radius(self, radius: f32) -> Self {
        match self.shape {
            Some(s) if !self.authored => Self { shape: Some(RectShape::uniform(radius, s.corners[0].kind)), authored: false },
            _ => self,
        }
    }

    /// Whether a change from `self` to `to` only moves a scalar radius with an unchanged curve,
    /// which the `border_radius` channel animates on its own.
    #[inline]
    pub(crate) fn radius_only(self, to: Self) -> bool {
        !self.authored && !to.authored && self.kind0() == to.kind0()
    }

    /// Whether the corners channel animates a change from `self` to `to`: both ends are rect-like,
    /// they differ, and the change is more than a scalar radius.
    #[inline]
    pub(crate) fn animates_to(self, to: Self) -> bool {
        matches!((self.shape, to.shape), (Some(a), Some(b)) if a != b) && !self.radius_only(to)
    }

    #[inline]
    fn kind0(self) -> Option<CornerKind> {
        self.shape.map(|s| s.corners[0].kind)
    }
}

/// One in-flight corner-shape transition.
#[derive(Debug, Clone, Copy)]
pub struct CornerAnim {
    from: RectShape,
    to: RectShape,
    progress: ScalarAnim,
}

impl CornerAnim {
    /// Starts a transition from `current` toward `target` under `spec`; `None` when nothing
    /// animates (equal shapes, reduced-motion snap, zero-length transition).
    pub fn start(current: RectShape, target: RectShape, spec: &TransitionSpec, pref: MotionPreference) -> Option<Self> {
        if current == target {
            return None;
        }
        let progress = ScalarAnim::start_or_retarget(None, 0.0, 1.0, spec, pref)?;
        Some(Self { from: current, to: target, progress })
    }

    /// The shape to present this frame.
    #[inline]
    pub fn current(&self) -> RectShape {
        self.from.lerp(self.to, self.progress.current())
    }

    /// The shape this transition ends at.
    #[inline]
    pub fn target(&self) -> RectShape {
        self.to
    }

    /// The animated progress (`0` at the start shape, `1` at the target).
    #[inline]
    pub fn progress(&self) -> &ScalarAnim {
        &self.progress
    }

    /// Advances by `dt_s`; returns `(settled, presented_value_changed)`.
    #[inline]
    pub fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        self.progress.step(dt_s, pref)
    }

    /// See [`ScalarAnim::clear_just_started`].
    #[inline]
    pub fn clear_just_started(&mut self) {
        self.progress.clear_just_started();
    }
}
