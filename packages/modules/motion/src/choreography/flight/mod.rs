//! Domain-neutral pop → apex hover → curved arc flight → arrival handoff choreography
//! ([`TargetFlightPool`], [`TargetFlightSpec`], [`FlightLaunch`], [`FlightSlot`], [`FlightPoint`]).
//!
//! Pre-allocates a fixed ring buffer of [`FlightSlot`]s on a [`MotionValues`] arena so rapid
//! concurrent launches (e.g. double-tap bursts flying a hero token into an action-rail target,
//! add-to-cart flights, or bookmark collects) execute with zero heap allocations in steady state,
//! zero reactive re-renders, and millisecond-locked arrival callbacks.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_physics::EasingCurve;

use crate::spring::MotionPreference;
use crate::value::{with_delay, with_sequence, with_timing, MotionAnimation, MotionValue, MotionValues};

mod spec;
#[cfg(feature = "view")]
mod view;

pub use spec::{FlightLaunch, FlightPoint, TargetFlightSpec};
#[cfg(feature = "view")]
pub use view::{target_flight_overlay, use_target_flight};

use spec::sanitize_coord;

/// Maximum number of concurrent [`FlightSlot`]s a [`TargetFlightPool`] pre-allocates.
const MAX_FLIGHT_POOL_CAPACITY: usize = 32;

/// Pop-in / lift-off easing curve (fast expressive rise, crisp settle into apex).
const POP_CURVE: EasingCurve = EasingCurve::CubicBezier(0.16, 1.0, 0.30, 1.0);

/// Scale shrink curve during curved arc flight to target.
const SCALE_FLIGHT_CURVE: EasingCurve = EasingCurve::CubicBezier(0.42, 0.0, 0.22, 1.0);

/// Rotation unwind curve during flight so payloads arrive dead-upright (`0.0°`).
const ROTATE_UNWIND_CURVE: EasingCurve = EasingCurve::CubicBezier(0.32, 0.0, 0.20, 1.0);

/// Five animated [`MotionValue`] channels backing one reusable slot in a [`TargetFlightPool`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightSlot {
    /// Horizontal translation in overlay-local logical px.
    pub x: MotionValue<f32>,
    /// Vertical translation in overlay-local logical px.
    pub y: MotionValue<f32>,
    /// Uniform scale factor.
    pub scale: MotionValue<f32>,
    /// Rotation angle in degrees.
    pub rotate: MotionValue<f32>,
    /// Opacity in `0.0..=1.0`.
    pub opacity: MotionValue<f32>,
}

impl FlightSlot {
    /// Cancels any running animations on this slot and resets it to its hidden resting state
    /// (`opacity = 0.0`, `scale = 0.0`, `rotate = 0.0`, 0 Hz idle).
    pub fn reset_hidden(self) {
        self.x.cancel();
        self.y.cancel();
        let zero = with_timing(0.0, 0, EasingCurve::Linear).reduced_motion_instant(false);
        self.scale.animate(zero);
        self.rotate.animate(zero);
        self.opacity.animate(zero);
    }

    /// Disposes all five [`MotionValue`]s owned by this slot.
    pub fn dispose(self) {
        self.x.dispose();
        self.y.dispose();
        self.scale.dispose();
        self.rotate.dispose();
        self.opacity.dispose();
    }
}

/// Pre-allocated ring buffer of [`FlightSlot`]s driving concurrent target-flight choreographies
/// with zero steady-state allocations and millisecond-locked arrival callbacks.
#[derive(Clone)]
pub struct TargetFlightPool {
    values: MotionValues,
    slots: Arc<[FlightSlot]>,
    spec: TargetFlightSpec,
    next_seq: Arc<AtomicU32>,
}

impl std::fmt::Debug for TargetFlightPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TargetFlightPool")
            .field("capacity", &self.slots.len())
            .field("spec", &self.spec)
            .field("launched", &self.next_seq.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl TargetFlightPool {
    /// Pre-allocates `capacity.clamp(1, 32)` hidden [`FlightSlot`]s on `values` (0 Hz idle).
    pub fn new(values: MotionValues, capacity: usize, spec: TargetFlightSpec) -> Self {
        let cap = capacity.clamp(1, MAX_FLIGHT_POOL_CAPACITY);
        let mut slots = Vec::with_capacity(cap);
        for _ in 0..cap {
            slots.push(FlightSlot {
                x: values.create(0.0),
                y: values.create(0.0),
                scale: values.create(0.0),
                rotate: values.create(0.0),
                opacity: values.create(0.0),
            });
        }
        Self {
            values,
            slots: Arc::from(slots),
            spec,
            next_seq: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Launches a flight on the next ring-buffer slot with zero heap allocations in steady state.
    ///
    /// Returns the monotonic flight identifier starting at `1`.
    pub fn launch(&self, launch: FlightLaunch) -> u32 {
        self.launch_inner::<fn(bool)>(launch, None)
    }

    /// Launches a flight on the next ring-buffer slot and invokes `on_arrive(true)` at the exact
    /// landing millisecond (`spec.landing_ms()` in normal motion, or after the short reduced-motion
    /// bloom fade-in). Invokes `on_arrive(false)` if the slot is preempted, reset, or disposed
    /// before arrival.
    ///
    /// Returns the monotonic flight identifier starting at `1`.
    pub fn launch_with_on_arrive(
        &self,
        launch: FlightLaunch,
        on_arrive: impl FnOnce(bool) + Send + 'static,
    ) -> u32 {
        self.launch_inner(launch, Some(on_arrive))
    }

    /// All pre-allocated [`FlightSlot`]s in ring order.
    #[inline]
    pub fn slots(&self) -> &[FlightSlot] {
        &self.slots
    }

    /// Number of concurrent slots in this pool (`1..=32`).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// The pool's choreography [`TargetFlightSpec`].
    #[inline]
    pub const fn spec(&self) -> TargetFlightSpec {
        self.spec
    }

    /// The [`MotionValues`] arena driving this pool's slots.
    #[inline]
    pub const fn values(&self) -> MotionValues {
        self.values
    }

    /// Cancels all in-flight animations and hides every slot cleanly, triggering `on_arrive(false)`
    /// for any interrupted flights.
    pub fn reset(&self) {
        for &slot in self.slots.iter() {
            slot.reset_hidden();
        }
    }

    /// Disposes every slot's [`MotionValue`]s (triggering `on_arrive(false)` for in-flight
    /// callbacks and releasing arena bindings).
    pub fn dispose(&self) {
        for &slot in self.slots.iter() {
            slot.dispose();
        }
    }

    fn launch_inner<F>(&self, launch: FlightLaunch, on_arrive: Option<F>) -> u32
    where
        F: FnOnce(bool) + Send + 'static,
    {
        let prev = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let flight_id = prev.wrapping_add(1);
        let slot = self.slots[(prev as usize) % self.slots.len()];

        let spec = self.spec.sanitized();
        let origin = launch.origin.sanitized();
        let target = launch.target.sanitized();
        let end_scale = launch
            .end_scale
            .filter(|s| s.is_finite() && *s >= 0.0)
            .unwrap_or(spec.end_scale);

        let reduced = launch.reduced_motion.unwrap_or_else(|| {
            self.values
                .with_arena_ref(|arena| arena.preference() == MotionPreference::Reduce)
        });

        if reduced {
            schedule_reduced_motion(slot, spec, origin, end_scale, on_arrive);
        } else {
            let tilt = match launch.tilt_deg {
                Some(deg) => sanitize_coord(deg),
                None => alternating_tilt(flight_id, spec.tilt_min_deg, spec.tilt_max_deg),
            };
            let force_full = launch.reduced_motion == Some(false);
            schedule_full_flight(slot, spec, origin, target, tilt, end_scale, force_full, on_arrive);
        }

        flight_id
    }
}

/// Schedules the calm, non-translating reduced-motion bloom at `origin`.
fn schedule_reduced_motion<F>(
    slot: FlightSlot,
    spec: TargetFlightSpec,
    origin: FlightPoint,
    end_scale: f32,
    on_arrive: Option<F>,
) where
    F: FnOnce(bool) + Send + 'static,
{
    let total = spec.reduced_motion_ms.raw();
    let fade_in = if total == 0 {
        0
    } else {
        (total / 4).max(40).min(total)
    };
    let remaining = total.saturating_sub(fade_in);
    let hold = (remaining / 3).min(remaining);
    let fade_out = remaining.saturating_sub(hold);
    let bloom_scale = (spec.peak_scale * 0.85).max(end_scale);

    // Position stays anchored at `origin`; `x` carries the short `fade_in` arrival timer so
    // `on_arrive(true)` fires promptly without waiting for a full spatial flight, even under
    // `MotionPreference::Reduce`.
    slot.x.set(origin.x);
    let x_anim = with_timing(
        origin.x,
        if on_arrive.is_some() { fade_in } else { 0 },
        EasingCurve::Linear,
    )
    .reduced_motion_instant(false);
    match on_arrive {
        Some(cb) => slot.x.animate_with_on_complete(x_anim, cb),
        None => slot.x.animate(x_anim),
    }

    let snap_y = with_timing(origin.y, 0, EasingCurve::Linear).reduced_motion_instant(false);
    let snap_rot = with_timing(0.0, 0, EasingCurve::Linear).reduced_motion_instant(false);
    let snap_scale = with_timing(bloom_scale, 0, EasingCurve::Linear).reduced_motion_instant(false);
    slot.y.animate(snap_y);
    slot.rotate.animate(snap_rot);
    slot.scale.animate(snap_scale);

    slot.opacity.set(0.0);
    let opacity_anim = if total == 0 {
        with_timing(0.0, 0, EasingCurve::Linear)
    } else {
        with_sequence([
            with_timing(0.92, fade_in, EasingCurve::EaseOut),
            with_delay(hold, with_timing(0.0, fade_out, EasingCurve::EaseOut)),
        ])
    }
    .reduced_motion_instant(false);
    slot.opacity.animate(opacity_anim);
}

/// Schedules the full pop → apex hover → curved arc flight → arrival handoff choreography.
#[allow(clippy::too_many_arguments)]
fn schedule_full_flight<F>(
    slot: FlightSlot,
    spec: TargetFlightSpec,
    origin: FlightPoint,
    target: FlightPoint,
    tilt: f32,
    end_scale: f32,
    force_full: bool,
    on_arrive: Option<F>,
) where
    F: FnOnce(bool) + Send + 'static,
{
    let apex = FlightPoint::new(origin.x, origin.y - spec.lift_px).sanitized();
    let pop_ms = spec.pop_ms.raw();
    let pop_rise_ms = (((pop_ms as f32) * 0.65).round() as u32).min(pop_ms);
    let pop_settle_ms = pop_ms.saturating_sub(pop_rise_ms);
    let hover_ms = spec.hover_ms.raw();
    let flight_ms = spec.flight_ms.raw();
    let launch_delay_ms = pop_ms.saturating_add(hover_ms);
    let land_ms = launch_delay_ms.saturating_add(flight_ms);

    let dx = target.x - apex.x;
    let dy = target.y - apex.y;
    let dist = dx.hypot(dy);
    let (x_curve, y_curve) = arc_curves(dy, spec.arc_bend);

    let flight_x = if dx.abs() < 28.0 && dist > 36.0 && spec.arc_bend > 0.0 && flight_ms > 0 {
        let bow_mag = (dist * spec.arc_bend * 0.45).min(26.0);
        let bow_sign = if tilt >= 0.0 { -1.0 } else { 1.0 };
        let half1 = flight_ms / 2;
        let half2 = flight_ms - half1;
        with_sequence([
            with_timing(apex.x + bow_sign * bow_mag, half1, EasingCurve::EaseOut),
            with_timing(target.x, half2, EasingCurve::EaseIn),
        ])
    } else {
        with_timing(target.x, flight_ms, x_curve)
    };

    let apply_override = |anim: MotionAnimation| {
        if force_full {
            anim.reduced_motion_instant(false)
        } else {
            anim
        }
    };

    // 1. X: holds at `origin.x` through pop + hover, then flies to `target.x` in `flight_ms`.
    // Total duration == `land_ms` exactly; carries `on_arrive`.
    let x_anim = apply_override(if launch_delay_ms > 0 {
        with_delay(launch_delay_ms, flight_x)
    } else {
        flight_x
    });
    slot.x.set(origin.x);
    match on_arrive {
        Some(cb) => slot.x.animate_with_on_complete(x_anim, cb),
        None => slot.x.animate(x_anim),
    }

    // 2. Y: lifts to `apex.y` during `pop_ms`, hovers for `hover_ms`, then arcs to `target.y`.
    // Total duration == `land_ms`.
    let y_anim = apply_override(with_sequence([
        with_timing(apex.y, pop_ms, POP_CURVE),
        with_delay(hover_ms, with_timing(target.y, flight_ms, y_curve)),
    ]));
    slot.y.set(origin.y);
    slot.y.animate(y_anim);

    // 3. Scale: bouncy overshoot pop -> apex peak -> hover -> shrink to `end_scale`.
    // Total duration == `land_ms`.
    let scale_anim = apply_override(with_sequence([
        with_timing(spec.overshoot_scale, pop_rise_ms, POP_CURVE),
        with_timing(spec.peak_scale, pop_settle_ms, EasingCurve::EaseInOut),
        with_delay(hover_ms, with_timing(end_scale, flight_ms, SCALE_FLIGHT_CURVE)),
    ]));
    slot.scale.set(spec.initial_scale);
    slot.scale.animate(scale_anim);

    // 4. Rotate: playful overshoot tilt -> apex tilt -> hover -> unwind to 0.0° at landing.
    // Total duration == `land_ms`.
    let rotate_anim = apply_override(with_sequence([
        with_timing(tilt * 1.12, pop_rise_ms, POP_CURVE),
        with_timing(tilt, pop_settle_ms, EasingCurve::EaseInOut),
        with_delay(hover_ms, with_timing(0.0, flight_ms, ROTATE_UNWIND_CURVE)),
    ]));
    slot.rotate.set(0.0);
    slot.rotate.animate(rotate_anim);

    // 5. Opacity: crisp fade-in -> hold visible until landing -> arrival dissolve over `arrival_fade_ms`.
    // Total duration == `spec.total_ms()`.
    let eff_fade_in = spec.fade_in_ms.raw().min(land_ms);
    let hold_visible_ms = land_ms.saturating_sub(eff_fade_in);
    let opacity_anim = apply_override(with_sequence([
        with_timing(1.0, eff_fade_in, EasingCurve::EaseOut),
        with_delay(
            hold_visible_ms,
            with_timing(0.0, spec.arrival_fade_ms.raw(), EasingCurve::EaseOut),
        ),
    ]));
    slot.opacity.set(0.0);
    slot.opacity.animate(opacity_anim);
}

/// Computes complementary `(x_curve, y_curve)` cubic-Bézier curves scaled by `arc_bend` (`0.0..=0.6`).
#[inline]
fn arc_curves(dy: f32, arc_bend: f32) -> (EasingCurve, EasingCurve) {
    let bend = arc_bend.clamp(0.0, 0.6);
    let (lead_curve, lag_curve) = if bend <= 0.24 {
        let t = bend / 0.24;
        (
            EasingCurve::CubicBezier(
                lerp(0.38, 0.24, t),
                lerp(0.04, 0.08, t),
                lerp(0.29, 0.24, t),
                1.0,
            ),
            EasingCurve::CubicBezier(
                lerp(0.38, 0.52, t),
                lerp(0.04, 0.00, t),
                lerp(0.29, 0.34, t),
                1.0,
            ),
        )
    } else {
        let t = (bend - 0.24) / 0.36;
        (
            EasingCurve::CubicBezier(
                lerp(0.24, 0.12, t),
                lerp(0.08, 0.14, t),
                lerp(0.24, 0.16, t),
                1.0,
            ),
            EasingCurve::CubicBezier(
                lerp(0.52, 0.68, t),
                0.0,
                lerp(0.34, 0.44, t),
                1.0,
            ),
        )
    };
    if dy >= 0.0 {
        (lead_curve, lag_curve)
    } else {
        (lag_curve, lead_curve)
    }
}

/// Deterministic alternating left/right pop tilt angle within `[min_deg, max_deg]`.
#[inline]
fn alternating_tilt(seq: u32, min_deg: f32, max_deg: f32) -> f32 {
    let sign = if seq % 2 == 1 { -1.0_f32 } else { 1.0_f32 };
    let frac = ((seq.wrapping_mul(5) % 7) as f32) / 6.0;
    sign * (min_deg + (max_deg - min_deg) * frac)
}

use nativeview_abi::lerp_f32 as lerp;
