//! Size- and distance-aware motion duration and visit-count motion decay helpers.
//!
//! Pure, zero-allocation functions designed for `overlay_motion`, [`crate::ProjectionEngine`],
//! and `Presence`:
//! - Larger travel distances and surface areas scale smoothly up to a human-responsive cap
//!   (`300–400 ms`), while small surfaces stay snappy (`120–160 ms`).
//! - Repeated visits to the same view/sheet/tooltip progressively tighten durations and springs
//!   so frequent interactions never slow power users down.
//! - Under [`MotionPreference::Reduce`], every duration helper snaps to `0 ms` and decay scales
//!   collapse to `0.0`.

use crate::TransitionSpec;
use nativeview_engine::LayoutRect;
use nativeview_physics::{EasingCurve, SpringSpec};

#[cfg(feature = "view")]
mod context;
#[cfg(feature = "view")]
pub use context::{VisitDecayContext, provide_visit_decay, use_visit_decay};
mod store;
mod visit;
pub use store::{MemoryVisitStore, VisitCounterStore, visit_key};
pub use visit::{VisitDecay, VisitDecayPolicy};

use crate::spring::MotionPreference;

/// Maximum cap (ms) recommended for responsive interactive UI transitions.
pub const MAX_ADAPTIVE_DURATION_MS: u32 = 400;

/// Configuration for size- and distance-aware transition durations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdaptiveDurationSpec {
    /// Minimum duration (ms) for tiny or zero-distance transitions.
    pub min_ms: u32,
    /// Maximum duration (ms) for full-screen / long-distance transitions.
    pub max_ms: u32,
    /// Travel distance (logical dp) at which the distance factor saturates at `1.0`.
    pub reference_distance_dp: f32,
    /// Surface area (logical dp²) at which the area factor saturates at `1.0`.
    pub reference_area_dp2: f32,
    /// Multiplier applied to enter duration for exit transitions (`0.0..=1.0`, typically `0.8`).
    pub exit_ratio: f32,
}

impl AdaptiveDurationSpec {
    /// Preset for menus, popovers, tooltips, and dialogs (`120–300 ms`).
    pub const OVERLAY: Self = Self {
        min_ms: 120,
        max_ms: 300,
        reference_distance_dp: 240.0,
        reference_area_dp2: 140_000.0,
        exit_ratio: 0.78,
    };

    /// Preset for shared-element / FLIP layout projection flights (`160–380 ms`).
    pub const PROJECTION: Self = Self {
        min_ms: 160,
        max_ms: 380,
        reference_distance_dp: 420.0,
        reference_area_dp2: 240_000.0,
        exit_ratio: 0.82,
    };

    /// Preset for `Presence` enter/exit list items and panels (`140–320 ms`).
    pub const PRESENCE: Self = Self {
        min_ms: 140,
        max_ms: 320,
        reference_distance_dp: 300.0,
        reference_area_dp2: 160_000.0,
        exit_ratio: 0.80,
    };
}

/// Resolved overlay timings. Apply a visit after geometry so the adaptive
/// minimum cannot revive an intro that should be skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayDurations {
    /// Time to open, in milliseconds.
    pub enter_ms: u32,
    /// Time to close, in milliseconds.
    pub exit_ms: u32,
}

impl OverlayDurations {
    /// Reuses one recorded visit for both directions.
    #[must_use]
    pub fn for_visit(self, visit: VisitDecay) -> Self {
        Self {
            enter_ms: visit.duration_ms(self.enter_ms),
            exit_ms: visit.duration_ms(self.exit_ms),
        }
    }
}

impl AdaptiveDurationSpec {
    /// Resolves enter and exit from the overlay dimensions and signed travel
    /// vector in logical pixels. Both directions respect the configured range.
    pub fn overlay_durations(
        self,
        width: f32,
        height: f32,
        travel: (f32, f32),
        preference: MotionPreference,
    ) -> OverlayDurations {
        let enter_ms = adaptive_duration_ms(travel.0.hypot(travel.1), area(width, height), self, preference);
        let exit_ms = if enter_ms == 0 {
            0
        } else {
            exit_duration_ms(enter_ms, self.exit_ratio, preference).clamp(self.min_ms.min(self.max_ms), enter_ms)
        };
        OverlayDurations { enter_ms, exit_ms }
    }
}

fn area(width: f32, height: f32) -> f32 {
    if width > 0.0 && height > 0.0 {
        width * height
    } else {
        0.0
    }
}

impl Default for AdaptiveDurationSpec {
    #[inline]
    fn default() -> Self {
        Self::PRESENCE
    }
}

/// Computes a perceptual, size- and distance-aware transition duration in milliseconds.
///
/// Uses sublinear (`sqrt`) scaling over both travel distance and surface area, combined smoothly
/// (`0.65 * max + 0.35 * min`) and clamped to `[spec.min_ms, spec.max_ms]`. Returns `0` under
/// [`MotionPreference::Reduce`].
#[inline]
pub fn adaptive_duration_ms(
    distance_dp: f32,
    area_dp2: f32,
    spec: AdaptiveDurationSpec,
    preference: MotionPreference,
) -> u32 {
    if preference.is_reduced() {
        return 0;
    }
    let lo = spec.min_ms.min(spec.max_ms);
    let hi = spec.max_ms.max(spec.min_ms);
    let d_norm = normalized_sqrt(distance_dp, spec.reference_distance_dp);
    let a_norm = normalized_sqrt(area_dp2, spec.reference_area_dp2);
    let factor = (0.65 * d_norm.max(a_norm) + 0.35 * d_norm.min(a_norm)).clamp(0.0, 1.0);
    let ms = lo as f32 + (hi - lo) as f32 * factor;
    (ms.round() as u32).clamp(lo, hi)
}

/// Computes an adaptive duration (ms) for a rectangle transition from `from` to `to`
/// (center-to-center Euclidean distance plus the larger of the two surface areas).
///
/// Returns `0` under [`MotionPreference::Reduce`].
#[inline]
pub fn rect_transition_duration_ms(
    from: LayoutRect,
    to: LayoutRect,
    spec: AdaptiveDurationSpec,
    preference: MotionPreference,
) -> u32 {
    if preference.is_reduced() {
        return 0;
    }
    // Widen before subtracting to preserve the displacement of two very
    // large equal-size rectangles and to avoid intermediate overflow.
    let delta = |a: f32, b: f32, w: f32, h: f32| {
        let offset = f64::from(b) - f64::from(a);
        let extent = f64::from(h.max(0.0)) - f64::from(w.max(0.0));
        offset + 0.5 * extent
    };
    let dx = delta(from.x, to.x, from.width, to.width);
    let dy = delta(from.y, to.y, from.height, to.height);
    let larger = area(from.width, from.height).max(area(to.width, to.height));
    adaptive_duration_ms(dx.hypot(dy) as f32, larger, spec, preference)
}

/// Computes a brisker exit duration from an enter duration using `exit_ratio` (`0.0..=1.0`).
/// Returns `0` under [`MotionPreference::Reduce`].
#[inline]
pub fn exit_duration_ms(enter_ms: u32, exit_ratio: f32, preference: MotionPreference) -> u32 {
    if preference.is_reduced() || enter_ms == 0 {
        return 0;
    }
    let ratio = if exit_ratio.is_finite() {
        exit_ratio.clamp(0.0, 1.0)
    } else {
        0.8
    };
    ((enter_ms as f32) * ratio).round() as u32
}

/// Configuration for decaying motion duration/expressiveness across repeated visits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisitDecaySpec {
    /// Number of initial visits played at full scale (`1.0`).
    pub full_visits: u32,
    /// Number of visits beyond `full_visits` over which the remaining decay halves.
    pub half_life_visits: f32,
    /// Asymptotic minimum scale factor (`0.0..=1.0`).
    pub min_scale: f32,
    /// Floor duration (ms) once decayed, ignored when `min_scale == 0.0` or `base_ms == 0`.
    pub min_duration_ms: u32,
}

impl VisitDecaySpec {
    /// Balanced decay: full on visit 1, smoothly tightening toward `0.45x` (`>= 80 ms`).
    pub const STANDARD: Self = Self {
        full_visits: 1,
        half_life_visits: 3.0,
        min_scale: 0.45,
        min_duration_ms: 80,
    };

    /// Brisk power-user decay: full on visit 1, tightening quickly toward `0.25x` (`>= 50 ms`).
    pub const AGGRESSIVE: Self = Self {
        full_visits: 1,
        half_life_visits: 2.0,
        min_scale: 0.25,
        min_duration_ms: 50,
    };

    /// Decays all the way to instant (`0 ms`) once the scale drops below `0.05`.
    pub const SNAPPY_SKIP: Self = Self {
        full_visits: 1,
        half_life_visits: 2.0,
        min_scale: 0.0,
        min_duration_ms: 0,
    };
}

impl Default for VisitDecaySpec {
    #[inline]
    fn default() -> Self {
        Self::STANDARD
    }
}

/// Returns the motion intensity/duration scale in `0.0..=1.0` for `visit_count` (`0` or `1` =
/// first visit). Returns `0.0` under [`MotionPreference::Reduce`].
#[inline]
pub fn visit_decay_scale(visit_count: u32, spec: VisitDecaySpec, preference: MotionPreference) -> f32 {
    if preference.is_reduced() {
        return 0.0;
    }
    let visit_count = visit_count.max(1);
    let floor = if spec.min_scale.is_finite() {
        spec.min_scale.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if visit_count <= spec.full_visits {
        return 1.0;
    }
    let extra = (visit_count - spec.full_visits) as f32;
    let half_life = if spec.half_life_visits.is_finite() && spec.half_life_visits > 0.0 {
        spec.half_life_visits
    } else {
        return floor;
    };
    let decayed = floor + (1.0 - floor) * 0.5_f32.powf(extra / half_life);
    if floor == 0.0 && decayed < 0.05 {
        0.0
    } else {
        decayed.clamp(floor, 1.0)
    }
}

/// Scales `base_ms` by [`visit_decay_scale`], respecting `spec.min_duration_ms` (ignored when
/// `spec.min_scale == 0.0`) and snapping to `0` under [`MotionPreference::Reduce`].
#[inline]
pub fn visit_decay_duration_ms(
    base_ms: u32,
    visit_count: u32,
    spec: VisitDecaySpec,
    preference: MotionPreference,
) -> u32 {
    VisitDecayPolicy {
        curve: spec,
        drop_after_visits: u32::MAX,
    }
    .resolve(visit_count, preference)
    .duration_ms(base_ms)
}

/// Speeding up the spring clock by r multiplies stiffness by r² and damping
/// and the velocity threshold by r. This preserves the damping ratio.
pub(crate) fn retime_spring(spring: SpringSpec, rate: f32) -> SpringSpec {
    let scale = |value: f32| (value * rate).min(f32::MAX);
    SpringSpec {
        stiffness: scale(scale(spring.stiffness)),
        damping: scale(spring.damping),
        rest_velocity: scale(spring.rest_velocity),
        ..spring
    }
}

/// Adjusts a [`SpringSpec`] for repeated visits: higher visit counts tighten stiffness and nudge
/// underdamped springs toward critical damping so repeat visits feel crisper with less bounce.
#[inline]
pub fn visit_decay_spring(
    base: SpringSpec,
    visit_count: u32,
    spec: VisitDecaySpec,
    preference: MotionPreference,
) -> SpringSpec {
    let fallback = SpringSpec::snappy();
    let clean = SpringSpec {
        stiffness: if base.stiffness.is_finite() && base.stiffness > 0.0 {
            base.stiffness
        } else {
            fallback.stiffness
        },
        damping: if base.damping.is_finite() && base.damping > 0.0 {
            base.damping
        } else {
            fallback.damping
        },
        mass: if base.mass.is_finite() && base.mass > 0.0 {
            base.mass
        } else {
            1.0
        },
        ..base
    };
    if preference.is_reduced() || visit_count.max(1) <= spec.full_visits {
        return clean;
    }
    let scale = visit_decay_scale(visit_count, spec, preference);
    let progress = (1.0 - scale).clamp(0.0, 1.0);
    let boost = (1.0 / scale.clamp(0.25, 1.0)).min(2.5);
    let stiffness = (clean.stiffness * boost).min(2_500.0);
    let critical = 2.0 * (stiffness * clean.mass).sqrt();
    // Preserve baseline damping ratio across stiffness boost, then nudge underdamped springs
    // toward critical damping (`zeta -> 1.0`) as visit decay progresses.
    let scaled_damping = clean.damping * boost.sqrt();
    let damping = if scaled_damping < critical {
        scaled_damping + (critical - scaled_damping) * (0.65 * progress)
    } else {
        scaled_damping
    };
    SpringSpec {
        stiffness,
        damping,
        ..clean
    }
}

/// Composes [`adaptive_duration_ms`] and [`visit_decay_duration_ms`] in one zero-allocation call.
#[inline]
pub fn adaptive_visit_duration_ms(
    distance_dp: f32,
    area_dp2: f32,
    visit_count: u32,
    dur: AdaptiveDurationSpec,
    decay: VisitDecaySpec,
    preference: MotionPreference,
) -> u32 {
    let base = adaptive_duration_ms(distance_dp, area_dp2, dur, preference);
    visit_decay_duration_ms(base, visit_count, decay, preference)
}

#[inline]
fn normalized_sqrt(value: f32, reference: f32) -> f32 {
    if value.is_nan() || value <= 0.0 || !reference.is_finite() || reference <= 0.0 {
        return 0.0;
    }
    if value.is_infinite() {
        return 1.0;
    }
    (value / reference).sqrt().clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
