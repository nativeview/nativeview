//! Zero-allocation single-pointer angular drag recognizer and physics state machine
//! ([`AngularDrag`], [`AngularDragConfig`]).

mod config;
mod physics;

use nativeview_physics::{DecayState, SpringState, VelocityTracker};

pub use config::{
    AngularBounds, AngularDetentIndex, AngularDetents, AngularDragConfig, AngularPivot,
    DEFAULT_ANGULAR_MIN_RADIUS, DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD,
    DEFAULT_ANGULAR_STOP_VELOCITY_RAD_S, DEFAULT_MAX_ANGULAR_VELOCITY_RAD_S,
    nearest_equivalent_angle, signed_turns, wrap_angle_0_tau, wrap_angle_delta,
};

/// Lifecycle phase of an [`AngularDrag`] controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AngularDragPhase {
    /// Resting at a stable angle; no frames needed.
    #[default]
    Idle,
    /// Actively tracking a pointer around the pivot.
    Dragging,
    /// Decelerating under inertial [`DecayState`] momentum after release.
    Coasting,
    /// Springing back from rubber-band overscroll or settling onto a detent via [`SpringState`].
    Settling,
}

/// Plain `Copy` snapshot emitted on every [`AngularDrag`] pointer event or animation step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngularDragSample {
    /// Current lifecycle phase.
    pub phase: AngularDragPhase,
    /// Unwrapped cumulative visual angle (radians), including rubber-band overscroll.
    pub angle_rad: f32,
    /// Unwrapped cumulative raw angle (radians) before rubber-band damping.
    pub raw_angle_rad: f32,
    /// Incremental visual angle change (radians) produced by this update or frame step.
    pub delta_rad: f32,
    /// Visual angle wrapped into `[0, 2π)`.
    pub wrapped_angle_rad: f32,
    /// Signed full rotations completed (`trunc(angle_rad / 2π)`).
    pub turns: i32,
    /// Pointer distance from the pivot (dp) at the most recent sample.
    pub radius: f32,
    /// Current angular velocity (rad/s).
    pub velocity_rad_s: f32,
    /// `true` when the latest pointer sample lay inside `min_radius` and was ignored for angle
    /// changes.
    pub in_dead_zone: bool,
    /// Signed visual overscroll outside bounds (radians; `0.0` when in-bounds or unbounded).
    pub overscroll_rad: f32,
    /// Current nearest detent index when detents are configured.
    pub detent_index: Option<AngularDetentIndex>,
    /// `Some(new_index)` on the exact update/step that crossed into a different detent (ideal for
    /// triggering detent ticks or haptics).
    pub detent_crossed: Option<i32>,
    /// `true` when [`AngularDrag::step`] should continue to be called on subsequent frames.
    pub animating: bool,
}

impl AngularDragSample {
    /// Unwrapped cumulative visual angle in degrees.
    #[inline]
    pub fn angle_deg(self) -> f32 {
        self.angle_rad.to_degrees()
    }

    /// Wrapped visual angle in degrees (`[0, 360)`).
    #[inline]
    pub fn wrapped_angle_deg(self) -> f32 {
        self.wrapped_angle_rad.to_degrees()
    }

    /// Current angular velocity in degrees per second.
    #[inline]
    pub fn velocity_deg_s(self) -> f32 {
        self.velocity_rad_s.to_degrees()
    }
}

/// Zero-allocation, `Copy` single-pointer angular drag recognizer and inertial physics controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngularDrag {
    config: AngularDragConfig,
    phase: AngularDragPhase,
    angle_rad: f32,
    raw_angle_rad: f32,
    overscroll_rad: f32,
    prev_polar: Option<f32>,
    radius: f32,
    in_dead_zone: bool,
    velocity_tracker: VelocityTracker,
    velocity_rad_s: f32,
    decay: DecayState,
    spring: SpringState,
    detent_index: Option<AngularDetentIndex>,
}

impl AngularDrag {
    /// Creates a new idle [`AngularDrag`] at `0.0` radians.
    #[inline]
    pub fn new(config: AngularDragConfig) -> Self {
        Self::with_angle(config, 0.0)
    }

    /// Creates a new idle [`AngularDrag`] initialized at `initial_angle_rad` (clamped if bounded).
    #[inline]
    pub fn with_angle(config: AngularDragConfig, initial_angle_rad: f32) -> Self {
        let angle = config.bounds.clamp(initial_angle_rad);
        let detent_index = config.detents.map(|d| AngularDetentIndex(d.index_for(angle)));
        Self {
            config,
            phase: AngularDragPhase::Idle,
            angle_rad: angle,
            raw_angle_rad: angle,
            overscroll_rad: 0.0,
            prev_polar: None,
            radius: 0.0,
            in_dead_zone: false,
            velocity_tracker: VelocityTracker::new(config.velocity),
            velocity_rad_s: 0.0,
            decay: DecayState::settled(angle),
            spring: SpringState::settled(angle),
            detent_index,
        }
    }

    /// Returns the active configuration.
    #[inline]
    pub const fn config(&self) -> AngularDragConfig {
        self.config
    }

    /// Updates the configuration in place (clamping into new bounds when idle).
    pub fn set_config(&mut self, config: AngularDragConfig) {
        let vel_changed = self.config.velocity != config.velocity;
        self.config = config;
        if vel_changed {
            self.velocity_tracker = VelocityTracker::new(config.velocity);
        }
        if self.phase == AngularDragPhase::Idle {
            let clamped = config.bounds.clamp(self.angle_rad);
            self.angle_rad = clamped;
            self.raw_angle_rad = clamped;
            self.overscroll_rad = 0.0;
            self.detent_index = config.detents.map(|d| AngularDetentIndex(d.index_for(clamped)));
        } else if config.reduced_motion
            && matches!(self.phase, AngularDragPhase::Coasting | AngularDragPhase::Settling)
        {
            let _ = self.snap_immediately();
        }
    }

    /// Updates `prefers-reduced-motion` behavior. If currently coasting or settling and reduced
    /// motion becomes enabled, snaps cleanly to the final resting angle on the spot.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.config.reduced_motion = reduced;
        if reduced
            && matches!(self.phase, AngularDragPhase::Coasting | AngularDragPhase::Settling)
        {
            let _ = self.snap_immediately();
        }
    }

    /// Programmatically sets the angle (e.g. keyboard stepping or external controlled value),
    /// cancelling any active coast/spring without generating synthetic velocity.
    pub fn set_angle(&mut self, angle_rad: f32) -> AngularDragSample {
        let prev = self.angle_rad;
        let next = self.config.bounds.clamp(angle_rad);
        self.phase = AngularDragPhase::Idle;
        self.angle_rad = next;
        self.raw_angle_rad = next;
        self.overscroll_rad = 0.0;
        self.velocity_rad_s = 0.0;
        self.prev_polar = None;
        self.velocity_tracker.reset();
        self.decay = DecayState::settled(next);
        self.spring = SpringState::settled(next);
        let crossed = self.sync_detent();
        self.make_sample(next - prev, crossed)
    }

    /// Returns the current lifecycle phase.
    #[inline]
    pub const fn phase(&self) -> AngularDragPhase {
        self.phase
    }

    /// Returns `true` while inertial coasting or spring settling needs frame ticks.
    #[inline]
    pub const fn is_animating(&self) -> bool {
        matches!(self.phase, AngularDragPhase::Coasting | AngularDragPhase::Settling)
    }

    /// Returns the current unwrapped visual angle (radians).
    #[inline]
    pub const fn angle_rad(&self) -> f32 {
        self.angle_rad
    }

    /// Returns a snapshot of the current state (`delta_rad = 0.0`, `detent_crossed = None`).
    #[inline]
    pub fn sample(&self) -> AngularDragSample {
        self.make_sample(0.0, None)
    }

    /// Begins an angular drag at node-local pointer coordinates `(x, y)` inside `(width, height)`.
    ///
    /// Cancels any running inertial coast or spring settle and picks up smoothly from the current
    /// visual angle (inverting any active rubber-band overscroll so dragging feels continuous).
    pub fn pointer_down(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        now_ms: u64,
    ) -> AngularDragSample {
        let (cx, cy) = self.config.pivot.resolve(width, height);
        let dx = if x.is_finite() { x - cx } else { 0.0 };
        let dy = if y.is_finite() { y - cy } else { 0.0 };
        let r = dx.hypot(dy);
        let min_r = self.effective_min_radius();

        // Sync raw angle from current visual angle (inverting active overscroll if grabbed
        // mid-rebound) so there is zero visual jump when catching a spring/spinner mid-flight.
        self.raw_angle_rad = self.invert_visual_to_raw(self.angle_rad);
        self.phase = AngularDragPhase::Dragging;
        self.radius = r;
        self.velocity_rad_s = 0.0;
        self.velocity_tracker.start(now_ms);
        self.decay = DecayState::settled(self.angle_rad);
        self.spring = SpringState::settled(self.angle_rad);

        if r < min_r {
            self.in_dead_zone = true;
            self.prev_polar = None;
        } else {
            self.in_dead_zone = false;
            self.prev_polar = Some(dy.atan2(dx));
        }

        self.make_sample(0.0, None)
    }

    /// Begins an angular drag and optionally jumps the angle immediately to the pointer's polar
    /// position (choosing the equivalent angle nearest to `reference_rad` — e.g. arc midpoint for
    /// circular sliders that support track-click jumping).
    pub fn pointer_down_jump(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        reference_rad: f32,
        now_ms: u64,
    ) -> AngularDragSample {
        let prev = self.angle_rad;
        let _ = self.pointer_down(x, y, width, height, now_ms);
        if let Some(polar) = self.prev_polar {
            let jumped = self
                .config
                .bounds
                .clamp(nearest_equivalent_angle(polar, reference_rad));
            self.angle_rad = jumped;
            self.raw_angle_rad = jumped;
            self.overscroll_rad = 0.0;
            let crossed = self.sync_detent();
            return self.make_sample(jumped - prev, crossed);
        }
        self.make_sample(0.0, None)
    }

    /// Processes a pointer move at node-local `(x, y)` inside `(width, height)`.
    ///
    /// Unwraps angle deltas seamlessly across `±π`, suppresses angular noise inside `min_radius`,
    /// applies bounded clamping or asymptotic rubber-banding, updates angular velocity, and reports
    /// detent crossings. Zero allocations.
    pub fn pointer_move(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        now_ms: u64,
    ) -> AngularDragSample {
        if self.phase != AngularDragPhase::Dragging {
            return self.make_sample(0.0, None);
        }
        let (cx, cy) = self.config.pivot.resolve(width, height);
        let dx = if x.is_finite() { x - cx } else { 0.0 };
        let dy = if y.is_finite() { y - cy } else { 0.0 };
        let r = dx.hypot(dy);
        let min_r = self.effective_min_radius();
        self.radius = r;

        if !r.is_finite() || r < min_r {
            // Re-anchor cleanly once the pointer leaves the center dead-zone so crossing the pivot
            // never induces a 180-degree glitch.
            self.in_dead_zone = true;
            self.prev_polar = None;
            self.velocity_rad_s = self.velocity_tracker.velocity_at(now_ms);
            return self.make_sample(0.0, None);
        }

        let polar = dy.atan2(dx);
        self.in_dead_zone = false;

        let Some(prev_polar) = self.prev_polar else {
            self.prev_polar = Some(polar);
            self.velocity_rad_s = self.velocity_tracker.velocity_at(now_ms);
            return self.make_sample(0.0, None);
        };
        self.prev_polar = Some(polar);

        let raw_delta = wrap_angle_delta(polar - prev_polar);
        let prev_visual = self.angle_rad;
        self.apply_raw_delta(raw_delta);
        let visual_delta = self.angle_rad - prev_visual;

        if visual_delta.abs() > 1e-6 {
            self.velocity_tracker.record_at(visual_delta, now_ms);
        }
        self.velocity_rad_s = self.velocity_tracker.velocity_at(now_ms);
        let crossed = self.sync_detent();
        self.make_sample(visual_delta, crossed)
    }

    /// Ends the active pointer drag at `now_ms`, transitioning to inertial coasting, spring
    /// settling (for rubber-band rebound or detents), or immediate rest under reduced motion.
    pub fn pointer_up(&mut self, now_ms: u64) -> AngularDragSample {
        if self.phase != AngularDragPhase::Dragging {
            return self.make_sample(0.0, None);
        }
        self.prev_polar = None;
        self.in_dead_zone = false;

        let release_v = self.velocity_tracker.velocity_at(now_ms);
        self.velocity_rad_s = release_v;

        if self.config.reduced_motion {
            return self.snap_immediately();
        }

        // 1. Overscrolled past bounds: spring cleanly back to the bound (or nearest in-bounds
        //    detent).
        if self.overscroll_rad.abs() > 1e-5 {
            let target = self.resting_target_for(self.angle_rad);
            let launch_v = release_v * 0.4;
            self.spring = SpringState::with_velocity(self.angle_rad, launch_v, target);
            self.phase = AngularDragPhase::Settling;
            self.velocity_rad_s = launch_v;
            return self.make_sample(0.0, None);
        }

        // 2. Inertial coasting when velocity exceeds stop threshold.
        if self.config.inertia && release_v.abs() > self.config.decay.stop_velocity_eps {
            // If already against a hard bound and pushing outward, rebound/stop instead of
            // coasting out of bounds.
            if let Some((lo, hi)) = self.config.bounds.range()
                && ((self.angle_rad <= lo + 1e-5 && release_v < 0.0)
                    || (self.angle_rad >= hi - 1e-5 && release_v > 0.0))
            {
                return self.start_detent_settle_or_idle(0.0);
            }
            self.decay = DecayState::new(self.angle_rad, release_v);
            self.phase = AngularDragPhase::Coasting;
            return self.make_sample(0.0, None);
        }

        // 3. Low-speed release: settle onto nearest detent if configured, else rest.
        self.start_detent_settle_or_idle(release_v)
    }

    /// Cancels an active drag (e.g. `PointerCancel` / capture loss), rebounding cleanly from
    /// overscroll or settling onto the nearest detent without inertial flick momentum.
    pub fn pointer_cancel(&mut self) -> AngularDragSample {
        if self.phase != AngularDragPhase::Dragging {
            return self.make_sample(0.0, None);
        }
        self.prev_polar = None;
        self.in_dead_zone = false;
        self.velocity_tracker.reset();
        self.velocity_rad_s = 0.0;

        if self.config.reduced_motion {
            return self.snap_immediately();
        }
        if self.overscroll_rad.abs() > 1e-5 {
            let target = self.resting_target_for(self.angle_rad);
            self.spring = SpringState::new(self.angle_rad, target);
            self.phase = AngularDragPhase::Settling;
            return self.make_sample(0.0, None);
        }
        self.start_detent_settle_or_idle(0.0)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_physics::RubberBandSpec;

    use super::config::{angular_rubber_forward, angular_rubber_inverse};

    #[test]
    fn angular_rubber_forward_and_inverse_roundtrip_and_handle_edge_values() {
        let range = 0.45f32;
        for spec in [
            RubberBandSpec::APPLE,
            RubberBandSpec {
                min_viewport: 0.0,
                ..RubberBandSpec::APPLE
            },
            RubberBandSpec {
                min_viewport: f32::NAN,
                ..RubberBandSpec::APPLE
            },
        ] {
            for non_finite in [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(angular_rubber_forward(spec, non_finite, range), 0.0);
                assert_eq!(angular_rubber_inverse(spec, non_finite, range), 0.0);
            }

            let mut prev_pos = 0.0f32;
            for raw in [0.02f32, 0.1, 0.25, 0.6, 1.5, 4.0] {
                let vis_pos = angular_rubber_forward(spec, raw, range);
                let vis_neg = angular_rubber_forward(spec, -raw, range);
                assert!(vis_pos > prev_pos && vis_pos < range, "raw={raw} vis={vis_pos}");
                assert!((vis_pos + vis_neg).abs() < 1e-6, "odd symmetry failed: {vis_pos} vs {vis_neg}");
                let inv_pos = angular_rubber_inverse(spec, vis_pos, range);
                let inv_neg = angular_rubber_inverse(spec, vis_neg, range);
                assert!((inv_pos - raw).abs() < 1e-4, "raw={raw} inv={inv_pos}");
                assert!((inv_neg + raw).abs() < 1e-4, "raw=-{raw} inv={inv_neg}");
                prev_pos = vis_pos;
            }
        }
    }
}
