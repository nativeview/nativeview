//! Composable Flutter-style [`ScrollBehavior`] decorators backed by `nativeview-physics`:
//!
//! - **Boundary ([`BoundaryPhysics`])**: [`ClampBoundary`], [`RubberBandBoundary`],
//!   [`ExplicitRubberBandBoundary`]
//! - **Fling ([`FlingPhysics`])**: [`ExponentialDecayFling`], [`NoFling`]
//! - **Snap & Return ([`SnapPhysics`] + [`SpringReturn`])**: [`FreeScroll`], [`PageSnap`],
//!   [`FixedExtentSnap`], [`DetentSnap`]
//! - **Wheel ([`WheelPhysics`])**: [`SmoothWheel`], [`InstantWheel`]
//! - **Combinator**: [`ComposedScrollBehavior`]

use nativeview_layout::default_px_per_line;
use nativeview_physics::{DecaySpec, RubberBandSpec, SmoothWheelSpec, SpringSpec};

use crate::axis::{MIN_FLING_VELOCITY_PX_S, SPRING_POS_EPS_PX, SPRING_VEL_EPS_PX_S};
use crate::pool::PooledScrollPhysics;
use crate::profile::ScrollPhysicsProfile;

/// Maximum inline snap detents supported by [`DetentSnap`] with zero heap allocation.
pub const MAX_DETENT_STOPS: usize = 8;

/// Boundary overscroll resistance policy.
pub trait BoundaryPhysics: Send {
    /// Whether rubber-band stretch is active by default even when `Scroll::bounce` is `false`.
    fn bounce_by_default(&self) -> bool;

    /// Returns the asymptotic rubber-band resistance spec, or `None` for hard clamping.
    fn rubber_band_spec(&self) -> Option<RubberBandSpec>;
}

/// Hard-clamped scroll boundary: stops at `[0..=max]` with zero rubber-band overscroll.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClampBoundary;

impl BoundaryPhysics for ClampBoundary {
    #[inline]
    fn bounce_by_default(&self) -> bool {
        false
    }

    #[inline]
    fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
        None
    }
}

/// Elastic Apple/Android-style rubber-band overscroll boundary enabled by default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubberBandBoundary(
    /// Asymptotic resistance curve parameters.
    pub RubberBandSpec,
);

impl Default for RubberBandBoundary {
    #[inline]
    fn default() -> Self {
        Self(RubberBandSpec::APPLE)
    }
}

impl BoundaryPhysics for RubberBandBoundary {
    #[inline]
    fn bounce_by_default(&self) -> bool {
        true
    }

    #[inline]
    fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
        Some(self.0)
    }
}

/// Explicit-request (opt-in) rubber-band boundary (Windows/Linux desktop default): hard-clamps plain containers
/// while honoring `Scroll::bounce(true)` and `ScrollBoundaryMode::Bounce`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExplicitRubberBandBoundary(
    /// Asymptotic resistance curve used when a container opts in to bounce.
    pub RubberBandSpec,
);

impl Default for ExplicitRubberBandBoundary {
    #[inline]
    fn default() -> Self {
        Self(RubberBandSpec::APPLE)
    }
}

impl BoundaryPhysics for ExplicitRubberBandBoundary {
    #[inline]
    fn bounce_by_default(&self) -> bool {
        false
    }

    #[inline]
    fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
        Some(self.0)
    }
}

/// Inertial fling momentum policy after trackpad/touch release.
pub trait FlingPhysics: Send {
    /// Exponential deceleration spec for inertial flings, or `None` to disable fling momentum.
    fn decay_spec(&self) -> Option<DecaySpec>;

    /// Minimum release speed (px/s) required to launch momentum.
    #[inline]
    fn min_fling_velocity(&self) -> f32 {
        MIN_FLING_VELOCITY_PX_S
    }
}

/// Exponentially decelerating inertial fling backed by [`DecaySpec`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExponentialDecayFling(
    /// Closed-form exponential deceleration curve.
    pub DecaySpec,
);

impl Default for ExponentialDecayFling {
    #[inline]
    fn default() -> Self {
        Self(DecaySpec::apple())
    }
}

impl FlingPhysics for ExponentialDecayFling {
    #[inline]
    fn decay_spec(&self) -> Option<DecaySpec> {
        Some(self.0)
    }
}

/// Disables post-release inertial fling momentum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoFling;

impl FlingPhysics for NoFling {
    #[inline]
    fn decay_spec(&self) -> Option<DecaySpec> {
        None
    }
}

/// Return & snap spring specification wrapping [`SpringSpec`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringReturn(
    /// Underlying critically-damped spring parameters.
    pub SpringSpec,
);

impl SpringReturn {
    /// Critically damped return spring from natural angular frequency `omega` (rad/s) with
    /// scroll-tuned rest thresholds (`0.25 px`, `5.0 px/s`).
    #[inline]
    pub fn from_omega(omega: f32) -> Self {
        Self(
            SpringSpec::from_omega(omega)
                .with_rest_thresholds(SPRING_POS_EPS_PX, SPRING_VEL_EPS_PX_S),
        )
    }

    /// Apple UIScrollView-tuned return spring (`omega = 18.0 rad/s`).
    #[inline]
    pub fn apple() -> Self {
        Self::from_omega(ScrollPhysicsProfile::Apple.spring_omega())
    }

    /// Android/Windows/Linux-tuned return spring (`omega = 20.0 rad/s`).
    #[inline]
    pub fn standard() -> Self {
        Self::from_omega(ScrollPhysicsProfile::Android.spring_omega())
    }
}

impl Default for SpringReturn {
    #[inline]
    fn default() -> Self {
        Self::apple()
    }
}

/// Read-only release kinematics passed to [`SnapPhysics::snap_target`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapQuery {
    /// Current clamped scroll offset at release (logical px).
    pub position: f32,
    /// Release velocity along this axis (logical px/s).
    pub velocity: f32,
    /// Projected natural resting position under inertial decay (logical px).
    pub projected_position: f32,
    /// Visible viewport extent along this axis (logical px).
    pub viewport: f32,
    /// Maximum scrollable offset along this axis (logical px).
    pub max_offset: f32,
}

#[inline]
fn sanitize_projected_position(query: SnapQuery) -> Option<f32> {
    if query.projected_position.is_finite() {
        Some(query.projected_position.clamp(0.0, query.max_offset))
    } else if query.position.is_finite() {
        Some(query.position.clamp(0.0, query.max_offset))
    } else {
        None
    }
}

/// Post-release snap-point targeting policy.
pub trait SnapPhysics: Send {
    /// Returns the snap landing offset in `[0.0, query.max_offset]`, or `None` for free scrolling.
    fn snap_target(&self, query: SnapQuery) -> Option<f32>;
}

/// Free scrolling with no snap points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FreeScroll;

impl SnapPhysics for FreeScroll {
    #[inline]
    fn snap_target(&self, _query: SnapQuery) -> Option<f32> {
        None
    }
}

/// Snaps to integer multiples of the container's viewport extent (carousel / pager semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageSnap;

impl SnapPhysics for PageSnap {
    #[inline]
    fn snap_target(&self, query: SnapQuery) -> Option<f32> {
        if !query.viewport.is_finite()
            || query.viewport <= 1e-4
            || !query.max_offset.is_finite()
            || query.max_offset <= 0.0
        {
            return None;
        }
        let projected = sanitize_projected_position(query)?;
        let page = (projected / query.viewport).round().max(0.0);
        Some((page * query.viewport).clamp(0.0, query.max_offset))
    }
}

/// Snaps to regular fixed-extent item offsets (`leading_offset + k * item_extent`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedExtentSnap {
    /// Uniform spacing between adjacent snap stops (logical px).
    pub item_extent: f32,
    /// Leading inset before the first snap stop (logical px).
    pub leading_offset: f32,
}

impl FixedExtentSnap {
    /// Creates a fixed-extent snap policy with `item_extent` spacing and `leading_offset`.
    #[inline]
    pub const fn new(item_extent: f32, leading_offset: f32) -> Self {
        Self {
            item_extent,
            leading_offset,
        }
    }
}

impl SnapPhysics for FixedExtentSnap {
    #[inline]
    fn snap_target(&self, query: SnapQuery) -> Option<f32> {
        if !self.item_extent.is_finite()
            || self.item_extent <= 1e-4
            || !query.max_offset.is_finite()
            || query.max_offset <= 0.0
        {
            return None;
        }
        let lead = if self.leading_offset.is_finite() {
            self.leading_offset
        } else {
            0.0
        };
        let projected = sanitize_projected_position(query)?;
        let idx = ((projected - lead) / self.item_extent).round().max(0.0);
        Some((lead + idx * self.item_extent).clamp(0.0, query.max_offset))
    }
}

/// Zero-allocation inline snap detents (`[f32; 8]` + `len: u8`) for bottom sheets, drawers, and
/// irregular card carousels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetentSnap {
    stops: [f32; MAX_DETENT_STOPS],
    len: u8,
}

impl Default for DetentSnap {
    #[inline]
    fn default() -> Self {
        Self {
            stops: [0.0; MAX_DETENT_STOPS],
            len: 0,
        }
    }
}

impl DetentSnap {
    /// Builds a sorted, finite inline detent list (truncating beyond [`MAX_DETENT_STOPS`] entries).
    pub fn new(raw_stops: &[f32]) -> Self {
        let mut stops = [0.0f32; MAX_DETENT_STOPS];
        let mut len = 0usize;
        for &s in raw_stops {
            if len >= MAX_DETENT_STOPS {
                break;
            }
            if s.is_finite() && s >= 0.0 {
                stops[len] = s;
                len += 1;
            }
        }
        // Insertion sort over <= 8 floats (zero heap, const-friendly simplicity).
        for i in 1..len {
            let key = stops[i];
            let mut j = i;
            while j > 0 && stops[j - 1] > key {
                stops[j] = stops[j - 1];
                j -= 1;
            }
            stops[j] = key;
        }
        Self {
            stops,
            len: len as u8,
        }
    }

    /// Returns the sorted slice of finite detent offsets.
    #[inline]
    pub fn stops(&self) -> &[f32] {
        &self.stops[..usize::from(self.len)]
    }

    /// Returns the number of configured detent stops.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns `true` when no detent stops are configured.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl SnapPhysics for DetentSnap {
    #[inline]
    fn snap_target(&self, query: SnapQuery) -> Option<f32> {
        if self.len == 0 || !query.max_offset.is_finite() || query.max_offset <= 0.0 {
            return None;
        }
        let projected = sanitize_projected_position(query)?;
        let mut best = self.stops[0].clamp(0.0, query.max_offset);
        let mut best_dist = (best - projected).abs();
        for &stop in &self.stops[1..usize::from(self.len)] {
            let clamped = stop.clamp(0.0, query.max_offset);
            let dist = (clamped - projected).abs();
            if dist < best_dist {
                best = clamped;
                best_dist = dist;
            }
        }
        Some(best)
    }
}

/// Discrete mouse-wheel easing policy.
pub trait WheelPhysics: Send {
    /// Returns exponential smooth-wheel parameters, or `None` for immediate wheel jumps.
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec>;
}

/// Exponentially smoothed discrete wheel detents backed by [`SmoothWheelSpec`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothWheel(
    /// Exponential smoothing parameters for discrete wheel steps.
    pub SmoothWheelSpec,
);

impl Default for SmoothWheel {
    #[inline]
    fn default() -> Self {
        Self(SmoothWheelSpec::apple())
    }
}

impl WheelPhysics for SmoothWheel {
    #[inline]
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec> {
        if self.0.tau_s.is_finite() && self.0.tau_s > 0.0 {
            Some(self.0)
        } else {
            None
        }
    }
}

/// Immediate deterministic discrete wheel detents with zero smoothing animation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstantWheel;

impl WheelPhysics for InstantWheel {
    #[inline]
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec> {
        None
    }
}

/// Unified scroll behavior contract consumed by [`PooledScrollPhysics`].
pub trait ScrollBehavior: Send {
    /// Whether rubber-band overscroll is enabled by default for scroll containers.
    fn bounce_by_default(&self) -> bool;
    /// Returns the rubber-band resistance spec, or `None` for hard clamping.
    fn rubber_band_spec(&self) -> Option<RubberBandSpec>;
    /// Returns the inertial fling deceleration spec, or `None` to disable momentum.
    fn decay_spec(&self) -> Option<DecaySpec>;
    /// Minimum release speed (logical px/s) required to launch momentum.
    #[inline]
    fn min_fling_velocity(&self) -> f32 {
        MIN_FLING_VELOCITY_PX_S
    }
    /// Resolves an optional post-release snap target in `[0.0, query.max_offset]`.
    fn snap_target(&self, query: SnapQuery) -> Option<f32>;
    /// Returns the spring spec used for overscroll bounce-back and snap settling.
    fn return_spring(&self) -> SpringSpec;
    /// Returns smooth-wheel easing parameters, or `None` for instant wheel steps.
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec>;
    /// Logical pixels scrolled per discrete mouse-wheel line tick.
    #[inline]
    fn px_per_line(&self) -> f32 {
        default_px_per_line()
    }
}

/// Zero-overhead static combinator stacking independent boundary, fling, snap, wheel, and spring
/// return decorators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComposedScrollBehavior<B, F, S, W> {
    /// Boundary overscroll resistance decorator.
    pub boundary: B,
    /// Post-release inertial fling decorator.
    pub fling: F,
    /// Post-release snap-point decorator.
    pub snap: S,
    /// Discrete mouse-wheel smoothing decorator.
    pub wheel: W,
    /// Return/snap spring specification.
    pub return_spring: SpringReturn,
    /// Logical pixels per discrete mouse-wheel line.
    pub px_per_line: f32,
}

impl Default
    for ComposedScrollBehavior<RubberBandBoundary, ExponentialDecayFling, FreeScroll, SmoothWheel>
{
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ComposedScrollBehavior<RubberBandBoundary, ExponentialDecayFling, FreeScroll, SmoothWheel> {
    /// Starts a composable scroll behavior builder with Apple-tuned defaults
    /// (`RubberBandBoundary + ExponentialDecayFling + FreeScroll + SmoothWheel`).
    #[inline]
    pub fn new() -> Self {
        Self {
            boundary: RubberBandBoundary(RubberBandSpec::APPLE),
            fling: ExponentialDecayFling(DecaySpec::apple()),
            snap: FreeScroll,
            wheel: SmoothWheel(SmoothWheelSpec::apple()),
            return_spring: SpringReturn::apple(),
            px_per_line: default_px_per_line(),
        }
    }
}

impl<B, F, S, W> ComposedScrollBehavior<B, F, S, W> {
    /// Replaces the boundary overscroll policy.
    #[inline]
    pub fn with_boundary<B2: BoundaryPhysics>(
        self,
        boundary: B2,
    ) -> ComposedScrollBehavior<B2, F, S, W> {
        ComposedScrollBehavior {
            boundary,
            fling: self.fling,
            snap: self.snap,
            wheel: self.wheel,
            return_spring: self.return_spring,
            px_per_line: self.px_per_line,
        }
    }

    /// Replaces the post-release inertial fling policy.
    #[inline]
    pub fn with_fling<F2: FlingPhysics>(self, fling: F2) -> ComposedScrollBehavior<B, F2, S, W> {
        ComposedScrollBehavior {
            boundary: self.boundary,
            fling,
            snap: self.snap,
            wheel: self.wheel,
            return_spring: self.return_spring,
            px_per_line: self.px_per_line,
        }
    }

    /// Replaces the snap-point targeting policy.
    #[inline]
    pub fn with_snap<S2: SnapPhysics>(self, snap: S2) -> ComposedScrollBehavior<B, F, S2, W> {
        ComposedScrollBehavior {
            boundary: self.boundary,
            fling: self.fling,
            snap,
            wheel: self.wheel,
            return_spring: self.return_spring,
            px_per_line: self.px_per_line,
        }
    }

    /// Replaces the discrete mouse-wheel easing policy.
    #[inline]
    pub fn with_wheel<W2: WheelPhysics>(self, wheel: W2) -> ComposedScrollBehavior<B, F, S, W2> {
        ComposedScrollBehavior {
            boundary: self.boundary,
            fling: self.fling,
            snap: self.snap,
            wheel,
            return_spring: self.return_spring,
            px_per_line: self.px_per_line,
        }
    }

    /// Overrides the return and snap spring specification.
    #[inline]
    pub const fn with_spring(mut self, return_spring: SpringReturn) -> Self {
        self.return_spring = return_spring;
        self
    }

    /// Overrides the logical pixel distance scrolled per mouse-wheel line tick.
    #[inline]
    pub const fn with_px_per_line(mut self, px_per_line: f32) -> Self {
        self.px_per_line = px_per_line;
        self
    }
}

impl<B: BoundaryPhysics, F: FlingPhysics, S: SnapPhysics, W: WheelPhysics>
    ComposedScrollBehavior<B, F, S, W>
{
    /// Wraps this composed behavior in a zero-allocation [`PooledScrollPhysics`] engine.
    #[inline]
    pub fn into_engine(self) -> PooledScrollPhysics<Self> {
        PooledScrollPhysics::new(self)
    }
}

impl<B: BoundaryPhysics, F: FlingPhysics, S: SnapPhysics, W: WheelPhysics> ScrollBehavior
    for ComposedScrollBehavior<B, F, S, W>
{
    #[inline]
    fn bounce_by_default(&self) -> bool {
        self.boundary.bounce_by_default()
    }

    #[inline]
    fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
        self.boundary.rubber_band_spec()
    }

    #[inline]
    fn decay_spec(&self) -> Option<DecaySpec> {
        self.fling.decay_spec()
    }

    #[inline]
    fn min_fling_velocity(&self) -> f32 {
        self.fling.min_fling_velocity()
    }

    #[inline]
    fn snap_target(&self, query: SnapQuery) -> Option<f32> {
        self.snap.snap_target(query)
    }

    #[inline]
    fn return_spring(&self) -> SpringSpec {
        self.return_spring.0
    }

    #[inline]
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec> {
        self.wheel.smooth_wheel_spec()
    }

    #[inline]
    fn px_per_line(&self) -> f32 {
        if self.px_per_line.is_finite() && self.px_per_line > 0.0 {
            self.px_per_line
        } else {
            default_px_per_line()
        }
    }
}
