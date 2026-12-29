//! SVG `stroke-dashoffset` motion channel & path-draw helpers over [`MotionValue`] and
//! `NV_PARAM_OVERRIDE_F32`.
//!
//! Animating path draw/reveal through a [`MotionValue`] bound to [`STROKE_DASHOFFSET_PARAM`]
//! works across keyframes, springs, timelines, and `ReducedMotion` with zero steady-state
//! allocations and zero `NodeStore` commits per frame.

use nativeview_abi::{xxh64, NodeId, NV_PARAM_OVERRIDE_F32};
use nativeview_physics::{EasingCurve, SpringSpec};

use super::arena::{MotionValueArena, MotionValueId};
use super::modifiers::{with_sequence, with_spring, with_timing, MotionAnimation};
use super::MotionValue;

/// Canonical parameter-override name for SVG `stroke-dashoffset`.
pub const STROKE_DASHOFFSET_PARAM: &str = "stroke-dashoffset";
/// Precomputed `xxh64` key of [`STROKE_DASHOFFSET_PARAM`].
pub const STROKE_DASHOFFSET_PARAM_KEY: u64 = xxh64(STROKE_DASHOFFSET_PARAM.as_bytes(), 0);
/// Canonical parameter-override name for SVG `stroke-dasharray`.
pub const STROKE_DASHARRAY_PARAM: &str = "stroke-dasharray";
/// Precomputed `xxh64` key of [`STROKE_DASHARRAY_PARAM`].
pub const STROKE_DASHARRAY_PARAM_KEY: u64 = xxh64(STROKE_DASHARRAY_PARAM.as_bytes(), 0);

/// Maps normalized path-draw `progress` (`0.0` = hidden, `1.0` = fully drawn) to a non-negative
/// `stroke-dashoffset` for a path of `path_length` logical units.
#[inline]
pub fn stroke_dashoffset_for_progress(progress: f32, path_length: f32) -> f32 {
    let len = if path_length.is_finite() && path_length > 0.0 {
        path_length
    } else {
        0.0
    };
    let p = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    len * (1.0 - p)
}

/// Eased `stroke-dashoffset` animation revealing a path from its current offset to `0.0`
/// (snapping immediately to `0.0` under [`crate::MotionPreference::Reduce`]).
#[inline]
pub fn with_path_draw(duration_ms: u32, easing: EasingCurve) -> MotionAnimation {
    with_timing(0.0, duration_ms, easing).reduced_motion_instant(true)
}

/// Spring `stroke-dashoffset` animation revealing a path from its current offset to `0.0`
/// (snapping immediately to `0.0` under [`crate::MotionPreference::Reduce`]).
#[inline]
pub fn with_path_draw_spring(spec: SpringSpec) -> MotionAnimation {
    with_spring(0.0, spec).reduced_motion_instant(true)
}

/// Maximum number of stops encoded into one inline `MotionAnimation` sequence
/// (`2 * MAX_PATH_DRAW_STOPS - 1 <= MAX_ANIMATION_NODES`).
const MAX_PATH_DRAW_STOPS: usize = super::modifiers::MAX_ANIMATION_NODES.div_ceil(2);

/// Multi-stop keyframe animation of `stroke-dashoffset` over `total_ms`.
///
/// Each stop is `(offset_0_1, progress_0_1)` in ascending time order (`progress = 0.0` maps to
/// `path_length`, `progress = 1.0` maps to `0.0`). Sequences exceeding [`MAX_PATH_DRAW_STOPS`]
/// (`8`) are uniformly resampled while preserving the exact final stop so inline node capacity
/// is never exceeded. Snaps immediately to the final stop under [`crate::MotionPreference::Reduce`].
pub fn with_path_draw_keyframes(
    stops: &[(f32, f32)],
    path_length: f32,
    total_ms: u32,
    easing: EasingCurve,
) -> MotionAnimation {
    if stops.is_empty() {
        return with_timing(0.0, 0, easing).reduced_motion_instant(true);
    }
    let count = stops.len().min(MAX_PATH_DRAW_STOPS);
    let last = stops.len() - 1;
    let mut prev_t = 0.0f32;
    let mut steps = Vec::with_capacity(count);
    for i in 0..count {
        let src_idx = if count == stops.len() {
            i
        } else if i + 1 == count {
            last
        } else {
            (i * last) / (count - 1)
        };
        let (raw_t, progress) = stops[src_idx];
        let t = if raw_t.is_finite() {
            raw_t.clamp(prev_t, 1.0)
        } else {
            prev_t
        };
        let seg_ms = ((f64::from(t - prev_t)) * f64::from(total_ms)).round() as u32;
        let target = stroke_dashoffset_for_progress(progress, path_length);
        steps.push(with_timing(target, seg_ms, easing).reduced_motion_instant(true));
        prev_t = t;
    }
    with_sequence(steps)
}

impl MotionValue<f32> {
    /// Derives an SVG `stroke-dashoffset` [`MotionValue`] from this normalized path-draw progress
    /// (`0.0` → `path_length`, `1.0` → `0.0`, clamped). Steady-state updates allocate nothing.
    #[inline]
    pub fn stroke_dashoffset(self, path_length: f32) -> MotionValue<f32> {
        let len = if path_length.is_finite() && path_length > 0.0 {
            path_length
        } else {
            0.0
        };
        self.values().derived(
            self,
            super::ScalarMapping::interpolate(&[0.0, 1.0], &[len, 0.0], super::Extrapolation::Clamp),
        )
    }
}

impl MotionValueArena {
    /// Binds scalar motion value `id` to `node`'s SVG `stroke-dashoffset` parameter override
    /// (`STROKE_DASHOFFSET_PARAM_KEY` / `NV_PARAM_OVERRIDE_F32`).
    #[inline]
    pub fn bind_stroke_dashoffset(&mut self, node: NodeId, id: MotionValueId) -> bool {
        self.bind_param(
            node,
            STROKE_DASHOFFSET_PARAM_KEY,
            NV_PARAM_OVERRIDE_F32,
            [id, MotionValueId(0), MotionValueId(0), MotionValueId(0)],
        )
    }

    /// Unbinds `node`'s SVG `stroke-dashoffset` parameter override.
    #[inline]
    pub fn unbind_stroke_dashoffset(&mut self, node: NodeId) {
        self.unbind_param(node, STROKE_DASHOFFSET_PARAM_KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MotionPreference, MotionValues};

    #[test]
    fn stroke_dashoffset_progress_keyframes_springs_and_reduced_motion() {
        assert_eq!(stroke_dashoffset_for_progress(0.0, 240.0), 240.0);
        assert_eq!(stroke_dashoffset_for_progress(0.25, 240.0), 180.0);
        assert_eq!(stroke_dashoffset_for_progress(1.0, 240.0), 0.0);
        assert_eq!(stroke_dashoffset_for_progress(f32::NAN, 240.0), 240.0);
        assert_eq!(stroke_dashoffset_for_progress(0.5, -10.0), 0.0);

        let values = MotionValues::new();
        let progress = values.create(0.0);
        let dash = progress.stroke_dashoffset(200.0);
        assert_eq!(dash.get(), 200.0);

        let node = NodeId::new(1, 7);
        values.with_arena(|a| assert!(a.bind_stroke_dashoffset(node, dash.id())));

        progress.animate(with_timing(1.0, 200, EasingCurve::Linear));
        values.tick(0.1);
        assert!((dash.get() - 100.0).abs() < 1e-2);
        let mut emitted = Vec::new();
        values.with_arena_ref(|a| a.for_each_param_override(|ov| emitted.push(ov)));
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].key, STROKE_DASHOFFSET_PARAM_KEY);
        assert!((emitted[0].values[0] - 100.0).abs() < 1e-2);

        // Multi-stop keyframes and reduced-motion snap.
        let direct = values.create(200.0);
        direct.animate(with_path_draw_keyframes(
            &[(0.5, 0.25), (1.0, 1.0)],
            200.0,
            200,
            EasingCurve::Linear,
        ));
        values.tick(0.1);
        assert!((direct.get() - 150.0).abs() < 1e-2);
        values.set_preference(MotionPreference::Reduce);
        assert!((direct.get() - 0.0).abs() < 1e-3);
        assert!(!direct.is_animating());

        // Spring path draw under reduced motion snaps immediately.
        let s = values.create(120.0);
        s.animate(with_path_draw_spring(SpringSpec::snappy()));
        assert_eq!(s.get(), 0.0);
        assert!(!s.is_animating());

        // >= 9 stops resample cleanly inside MAX_ANIMATION_NODES without debug-panicking and
        // still land on the exact final stop.
        let many_stops: Vec<(f32, f32)> = (1..=12).map(|i| (i as f32 / 12.0, i as f32 / 12.0)).collect();
        let many = values.create(100.0);
        values.set_preference(MotionPreference::Full);
        many.animate(with_path_draw_keyframes(&many_stops, 100.0, 240, EasingCurve::Linear));
        values.tick(0.3);
        assert!((many.get() - 0.0).abs() < 1e-3);
        assert!(!many.is_animating());
    }
}
