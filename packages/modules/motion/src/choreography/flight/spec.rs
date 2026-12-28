//! Value types and builders for [`TargetFlightPool`](super::TargetFlightPool):
//! [`FlightPoint`], [`TargetFlightSpec`], and [`FlightLaunch`].

use nativeview_abi::DurationMs;

/// 2D point in logical pixels used for [`TargetFlightPool`](super::TargetFlightPool) launch
/// origins and targets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FlightPoint {
    /// Horizontal coordinate (logical px).
    pub x: f32,
    /// Vertical coordinate (logical px).
    pub y: f32,
}

impl FlightPoint {
    /// Creates a [`FlightPoint`] at `(x, y)`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns `true` when both coordinates are finite (`!is_nan() && !is_infinite()`).
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Replaces any non-finite coordinate with `0.0`.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            x: sanitize_coord(self.x),
            y: sanitize_coord(self.y),
        }
    }

    /// Returns the center point of the rectangle `(x, y, width, height)`, sanitizing
    /// non-finite coordinates to `0.0` and clamping negative extents to `0.0`.
    #[inline]
    pub fn center_of(x: f32, y: f32, width: f32, height: f32) -> Self {
        let sx = sanitize_coord(x);
        let sy = sanitize_coord(y);
        let sw = sanitize_non_neg(width, 0.0);
        let sh = sanitize_non_neg(height, 0.0);
        Self::new(sx + sw * 0.5, sy + sh * 0.5).sanitized()
    }
}

/// Timing, scale, lift, tilt, and curved-arc parameters for a
/// [`TargetFlightPool`](super::TargetFlightPool).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetFlightSpec {
    /// Starting scale at launch (`0.0..`).
    pub initial_scale: f32,
    /// Settled apex scale after the pop overshoot settles (`0.0..`).
    pub peak_scale: f32,
    /// Bouncy pop overshoot scale reached at ~65% of [`Self::pop_ms`] (`0.0..`).
    pub overshoot_scale: f32,
    /// Scale at landing on the target (`0.0..`).
    pub end_scale: f32,
    /// Upward lift above the origin during pop (logical px) so touch fingers do not occlude
    /// the popped payload.
    pub lift_px: f32,
    /// Pop & lift duration (ms); overshoot peaks at ~65% and settles to [`Self::peak_scale`] at 100%.
    pub pop_ms: DurationMs,
    /// Brief apex hang duration (ms) before curved flight begins.
    pub hover_ms: DurationMs,
    /// Curved arc flight duration (ms) from apex to target center.
    pub flight_ms: DurationMs,
    /// Crisp initial appearance fade-in duration (ms).
    pub fade_in_ms: DurationMs,
    /// Smooth handoff fade-out duration (ms) beginning right at landing.
    pub arrival_fade_ms: DurationMs,
    /// Organic curved-arc deflection factor clamped to `0.0..=0.6` (`0.0` produces a straight line).
    pub arc_bend: f32,
    /// Minimum alternating pop tilt magnitude (degrees, `>= 0.0`).
    pub tilt_min_deg: f32,
    /// Maximum alternating pop tilt magnitude (degrees, `>= tilt_min_deg`).
    pub tilt_max_deg: f32,
    /// In-place gentle fade-in/out bloom duration (ms) when reduced motion is active.
    pub reduced_motion_ms: DurationMs,
}

impl Default for TargetFlightSpec {
    #[inline]
    fn default() -> Self {
        Self::pop_and_fly()
    }
}

impl TargetFlightSpec {
    /// Default expressive pop → apex hover → curved arc flight → arrival handoff timing spec.
    #[inline]
    pub const fn pop_and_fly() -> Self {
        Self {
            initial_scale: 0.12,
            peak_scale: 1.0,
            overshoot_scale: 1.16,
            end_scale: 0.27,
            lift_px: 36.0,
            pop_ms: DurationMs(250),
            hover_ms: DurationMs(95),
            flight_ms: DurationMs(370),
            fade_in_ms: DurationMs(45),
            arrival_fade_ms: DurationMs(55),
            arc_bend: 0.24,
            tilt_min_deg: 11.0,
            tilt_max_deg: 20.0,
            reduced_motion_ms: DurationMs(360),
        }
    }

    /// Milliseconds from launch until the payload lands at the target center
    /// (`pop_ms + hover_ms + flight_ms`).
    #[inline]
    pub const fn landing_ms(self) -> u32 {
        self.pop_ms
            .raw()
            .saturating_add(self.hover_ms.raw())
            .saturating_add(self.flight_ms.raw())
    }

    /// Total choreography duration in milliseconds (`landing_ms() + arrival_fade_ms`).
    #[inline]
    pub const fn total_ms(self) -> u32 {
        self.landing_ms().saturating_add(self.arrival_fade_ms.raw())
    }

    /// Sets [`Self::initial_scale`].
    #[inline]
    pub const fn with_initial_scale(mut self, scale: f32) -> Self {
        self.initial_scale = scale;
        self
    }

    /// Sets [`Self::peak_scale`].
    #[inline]
    pub const fn with_peak_scale(mut self, scale: f32) -> Self {
        self.peak_scale = scale;
        self
    }

    /// Sets [`Self::overshoot_scale`].
    #[inline]
    pub const fn with_overshoot_scale(mut self, scale: f32) -> Self {
        self.overshoot_scale = scale;
        self
    }

    /// Sets [`Self::end_scale`].
    #[inline]
    pub const fn with_end_scale(mut self, scale: f32) -> Self {
        self.end_scale = scale;
        self
    }

    /// Sets [`Self::lift_px`].
    #[inline]
    pub const fn with_lift_px(mut self, lift_px: f32) -> Self {
        self.lift_px = lift_px;
        self
    }

    /// Sets [`Self::pop_ms`].
    #[inline]
    pub const fn with_pop_ms(mut self, pop_ms: u32) -> Self {
        self.pop_ms = DurationMs(pop_ms);
        self
    }

    /// Sets [`Self::hover_ms`].
    #[inline]
    pub const fn with_hover_ms(mut self, hover_ms: u32) -> Self {
        self.hover_ms = DurationMs(hover_ms);
        self
    }

    /// Sets [`Self::flight_ms`].
    #[inline]
    pub const fn with_flight_ms(mut self, flight_ms: u32) -> Self {
        self.flight_ms = DurationMs(flight_ms);
        self
    }

    /// Sets [`Self::fade_in_ms`].
    #[inline]
    pub const fn with_fade_in_ms(mut self, fade_in_ms: u32) -> Self {
        self.fade_in_ms = DurationMs(fade_in_ms);
        self
    }

    /// Sets [`Self::arrival_fade_ms`].
    #[inline]
    pub const fn with_arrival_fade_ms(mut self, arrival_fade_ms: u32) -> Self {
        self.arrival_fade_ms = DurationMs(arrival_fade_ms);
        self
    }

    /// Sets [`Self::arc_bend`] (`0.0..=0.6`).
    #[inline]
    pub const fn with_arc_bend(mut self, arc_bend: f32) -> Self {
        self.arc_bend = arc_bend;
        self
    }

    /// Sets [`Self::tilt_min_deg`].
    #[inline]
    pub const fn with_tilt_min_deg(mut self, deg: f32) -> Self {
        self.tilt_min_deg = deg;
        self
    }

    /// Sets [`Self::tilt_max_deg`].
    #[inline]
    pub const fn with_tilt_max_deg(mut self, deg: f32) -> Self {
        self.tilt_max_deg = deg;
        self
    }

    /// Sets both [`Self::tilt_min_deg`] and [`Self::tilt_max_deg`].
    #[inline]
    pub const fn with_tilt_range_deg(mut self, min_deg: f32, max_deg: f32) -> Self {
        self.tilt_min_deg = min_deg;
        self.tilt_max_deg = max_deg;
        self
    }

    /// Sets [`Self::reduced_motion_ms`].
    #[inline]
    pub const fn with_reduced_motion_ms(mut self, reduced_motion_ms: u32) -> Self {
        self.reduced_motion_ms = DurationMs(reduced_motion_ms);
        self
    }

    /// Returns a finite, range-sanitized copy safe to schedule onto `MotionValue` channels.
    #[inline]
    pub(super) fn sanitized(self) -> Self {
        let t_min = sanitize_non_neg(self.tilt_min_deg, 0.0);
        let t_max = sanitize_non_neg(self.tilt_max_deg, t_min);
        let (tilt_min_deg, tilt_max_deg) = if t_min <= t_max {
            (t_min, t_max)
        } else {
            (t_max, t_min)
        };
        Self {
            initial_scale: sanitize_non_neg(self.initial_scale, 0.0),
            peak_scale: sanitize_non_neg(self.peak_scale, 1.0),
            overshoot_scale: sanitize_non_neg(self.overshoot_scale, 1.0),
            end_scale: sanitize_non_neg(self.end_scale, 0.0),
            lift_px: sanitize_non_neg(self.lift_px, 0.0),
            pop_ms: self.pop_ms,
            hover_ms: self.hover_ms,
            flight_ms: self.flight_ms,
            fade_in_ms: self.fade_in_ms,
            arrival_fade_ms: self.arrival_fade_ms,
            arc_bend: sanitize_non_neg(self.arc_bend, 0.0).min(0.6),
            tilt_min_deg,
            tilt_max_deg,
            reduced_motion_ms: self.reduced_motion_ms,
        }
    }
}

/// Parameters for launching one flight from a [`TargetFlightPool`](super::TargetFlightPool).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightLaunch {
    /// Launch origin in overlay-local coordinates (logical px).
    pub origin: FlightPoint,
    /// Target destination center in overlay-local coordinates (logical px).
    pub target: FlightPoint,
    /// Optional explicit pop tilt angle in degrees; when `None`, the pool deterministically
    /// alternates left/right signs and varies magnitude within `[tilt_min_deg, tilt_max_deg]`.
    pub tilt_deg: Option<f32>,
    /// Optional per-launch override for [`TargetFlightSpec::end_scale`] (used when finite and `>= 0.0`).
    pub end_scale: Option<f32>,
    /// Optional per-launch reduced-motion override; when `None`, checks the pool's
    /// `MotionValues` arena preference (`MotionPreference::Reduce`).
    pub reduced_motion: Option<bool>,
}

impl FlightLaunch {
    /// Creates a [`FlightLaunch`] between overlay-local `origin` and `target`.
    #[inline]
    pub const fn new(origin: FlightPoint, target: FlightPoint) -> Self {
        Self {
            origin,
            target,
            tilt_deg: None,
            end_scale: None,
            reduced_motion: None,
        }
    }

    /// Converts surface-space `origin_surface` and `target` rectangle `(x, y, width, height)`
    /// into overlay-local coordinates relative to `overlay` rectangle `(x, y, width, height)`.
    #[inline]
    pub fn from_surface_rects(
        origin_surface: FlightPoint,
        overlay: (f32, f32, f32, f32),
        target: (f32, f32, f32, f32),
    ) -> Self {
        let ox = sanitize_coord(overlay.0);
        let oy = sanitize_coord(overlay.1);
        let origin_s = origin_surface.sanitized();
        let target_center = FlightPoint::center_of(target.0, target.1, target.2, target.3);
        Self::new(
            FlightPoint::new(origin_s.x - ox, origin_s.y - oy).sanitized(),
            FlightPoint::new(target_center.x - ox, target_center.y - oy).sanitized(),
        )
    }

    /// Sets an explicit initial pop tilt angle (degrees).
    #[inline]
    pub const fn with_tilt_deg(mut self, deg: f32) -> Self {
        self.tilt_deg = Some(deg);
        self
    }

    /// Overrides [`TargetFlightSpec::end_scale`] for this launch.
    #[inline]
    pub const fn with_end_scale(mut self, scale: f32) -> Self {
        self.end_scale = Some(scale);
        self
    }

    /// Overrides reduced-motion detection for this launch.
    #[inline]
    pub const fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = Some(reduced);
        self
    }
}

pub(super) use nativeview_abi::sanitize_finite_f32 as sanitize_coord;

#[inline]
pub(super) fn sanitize_non_neg(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { fallback }
}
