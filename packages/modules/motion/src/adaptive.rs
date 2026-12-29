//! Size- and distance-aware motion duration and visit-count motion decay helpers.
//!
//! Pure, zero-allocation functions designed for `overlay_motion`, [`crate::ProjectionEngine`],
//! and [`crate::Presence`]:
//! - Larger travel distances and surface areas scale smoothly up to a human-responsive cap
//!   (`300–400 ms`), while small surfaces stay snappy (`120–160 ms`).
//! - Repeated visits to the same view/sheet/tooltip progressively tighten durations and springs
//!   so frequent interactions never slow power users down.
//! - Under [`MotionPreference::Reduce`], every duration helper snaps to `0 ms` and decay scales
//!   collapse to `0.0`.

use nativeview_engine::LayoutRect;
use nativeview_physics::SpringSpec;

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
    let dx = (to.x + to.width * 0.5) - (from.x + from.width * 0.5);
    let dy = (to.y + to.height * 0.5) - (from.y + from.height * 0.5);
    let dist = (dx * dx + dy * dy).sqrt();
    let area = (from.width.max(0.0) * from.height.max(0.0))
        .max(to.width.max(0.0) * to.height.max(0.0));
    adaptive_duration_ms(dist, area, spec, preference)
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
pub fn visit_decay_scale(
    visit_count: u32,
    spec: VisitDecaySpec,
    preference: MotionPreference,
) -> f32 {
    if preference.is_reduced() {
        return 0.0;
    }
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
    if preference.is_reduced() || base_ms == 0 {
        return 0;
    }
    let scale = visit_decay_scale(visit_count, spec, preference);
    if scale <= 0.0 {
        return 0;
    }
    let scaled = ((base_ms as f32) * scale).round() as u32;
    let floor_ms = if spec.min_scale.is_finite() && spec.min_scale <= 0.0 {
        0
    } else {
        spec.min_duration_ms.min(base_ms)
    };
    scaled.max(floor_ms).min(base_ms)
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
    if preference.is_reduced() || visit_count <= spec.full_visits {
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
mod tests {
    use super::*;

    #[test]
    fn adaptive_duration_scales_monotonically_and_caps() {
        let spec = AdaptiveDurationSpec::OVERLAY;
        let small = adaptive_duration_ms(12.0, 40.0 * 40.0, spec, MotionPreference::Full);
        let medium = adaptive_duration_ms(120.0, 200.0 * 120.0, spec, MotionPreference::Full);
        let large = adaptive_duration_ms(900.0, 1000.0 * 800.0, spec, MotionPreference::Full);
        assert!(small >= spec.min_ms && small < medium);
        assert!(medium < large && large == spec.max_ms);
        assert!(spec.max_ms <= MAX_ADAPTIVE_DURATION_MS);

        // Non-finite / negative values clamp safely to min_ms.
        assert_eq!(
            adaptive_duration_ms(f32::NAN, -50.0, spec, MotionPreference::Full),
            spec.min_ms
        );
        assert_eq!(
            adaptive_duration_ms(f32::INFINITY, f32::INFINITY, spec, MotionPreference::Full),
            spec.max_ms
        );
        // Reduced motion snaps to 0.
        assert_eq!(
            adaptive_duration_ms(300.0, 100_000.0, spec, MotionPreference::Reduce),
            0
        );
        assert_eq!(exit_duration_ms(260, 0.8, MotionPreference::Reduce), 0);
        assert_eq!(exit_duration_ms(260, 0.8, MotionPreference::Full), 208);
    }

    #[test]
    fn rect_transition_duration_reflects_travel_and_area() {
        let a = LayoutRect { x: 0.0, y: 0.0, width: 40.0, height: 40.0 };
        let b_near = LayoutRect { x: 20.0, y: 0.0, width: 40.0, height: 40.0 };
        let b_far = LayoutRect { x: 400.0, y: 300.0, width: 320.0, height: 480.0 };
        let d_near = rect_transition_duration_ms(a, b_near, AdaptiveDurationSpec::PROJECTION, MotionPreference::Full);
        let d_far = rect_transition_duration_ms(a, b_far, AdaptiveDurationSpec::PROJECTION, MotionPreference::Full);
        assert!(d_near < d_far);
        assert!(d_far <= MAX_ADAPTIVE_DURATION_MS);
        assert_eq!(
            rect_transition_duration_ms(a, b_far, AdaptiveDurationSpec::PROJECTION, MotionPreference::Reduce),
            0
        );
    }

    #[test]
    fn visit_decay_tightens_smoothly_and_respects_reduced_motion() {
        let spec = VisitDecaySpec::STANDARD;
        let v1 = visit_decay_duration_ms(300, 1, spec, MotionPreference::Full);
        let v3 = visit_decay_duration_ms(300, 3, spec, MotionPreference::Full);
        let v10 = visit_decay_duration_ms(300, 10, spec, MotionPreference::Full);
        let v100 = visit_decay_duration_ms(300, 100, spec, MotionPreference::Full);
        assert_eq!(v1, 300);
        assert!(v3 < v1 && v10 < v3 && v100 <= v10);
        assert!(v100 >= spec.min_duration_ms);
        assert_eq!(visit_decay_duration_ms(300, 1, spec, MotionPreference::Reduce), 0);
        assert_eq!(visit_decay_scale(1, spec, MotionPreference::Reduce), 0.0);

        // Snappy skip decays to 0 after enough visits and ignores min_duration_ms when min_scale == 0.
        let skip_with_floor = VisitDecaySpec { min_duration_ms: 90, ..VisitDecaySpec::SNAPPY_SKIP };
        assert!(visit_decay_duration_ms(240, 8, skip_with_floor, MotionPreference::Full) < 90);
        assert_eq!(visit_decay_duration_ms(240, 20, skip_with_floor, MotionPreference::Full), 0);

        // Underdamped spring tightens stiffness AND increases damping ratio toward critical damping.
        let base = SpringSpec::bouncy();
        let base_zeta = base.damping / (2.0 * (base.stiffness * base.mass).sqrt());
        let faster = visit_decay_spring(base, 12, spec, MotionPreference::Full);
        let faster_zeta = faster.damping / (2.0 * (faster.stiffness * faster.mass).sqrt());
        assert!(faster.stiffness > base.stiffness);
        assert!(faster_zeta > base_zeta + 0.05 && faster_zeta <= 1.0 + 1e-4);

        // Non-finite / non-positive base spring fields sanitize cleanly.
        let bad = SpringSpec { stiffness: f32::NAN, damping: -5.0, mass: 0.0, ..base };
        let sanitized = visit_decay_spring(bad, 5, spec, MotionPreference::Full);
        assert!(sanitized.stiffness.is_finite() && sanitized.stiffness > 0.0);
        assert!(sanitized.damping.is_finite() && sanitized.damping > 0.0);
        assert!(sanitized.mass.is_finite() && sanitized.mass > 0.0);
    }
}
