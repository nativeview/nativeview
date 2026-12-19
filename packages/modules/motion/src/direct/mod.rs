//! Stateful Direct-First [`MotionHybrid`](crate::spec::MotionHybrid) pure physics, clock,
//! choreography, timeline, and drag solver engine (zero `NodeStore` or `view!` signal coupling).

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
mod drag_solver;
pub mod runtime_service;

use std::collections::HashMap;

use nativeview_physics::{evaluate_keyframes, EasingCurve, KeyframeStop, SpringSpec, SpringState};

use crate::choreography::StaggerSpec;
use crate::clock::TimedTransition;
use crate::interpolate::lerp_f32;
use crate::spec::{
    DecaySpec as WireDecaySpec, DragConfig as WireDragConfig, DragState as WireDragState,
    EasingCurve as WireEasingCurve, KeyframeStop as WireKeyframeStop, MotionEvalSample,
    MotionHybrid, MotionPreference as WireMotionPreference, MotionTrackSample,
    RubberBandSpec as WireRubberBandSpec, SpringSpec as WireSpringSpec,
    StaggerFrom as WireStaggerFrom, TickResult, TimelineStepInput,
};
use crate::spring::MotionPreference;

use self::drag_solver::{
    from_wire_decay, from_wire_easing, from_wire_pref, from_wire_rubber_band, from_wire_spring,
    from_wire_stagger_from, to_wire_pref, to_wire_spring, PureDragSolver,
};

#[derive(Debug, Clone, Copy)]
enum TrackState {
    Spring {
        spec: SpringSpec,
        state: SpringState,
    },
    Timed(TimedTransition),
}

impl TrackState {
    fn value(&self) -> f32 {
        match self {
            Self::Spring { state, .. } => state.value,
            Self::Timed(t) => t.value,
        }
    }

    fn velocity(&self) -> f32 {
        match self {
            Self::Spring { state, .. } => state.velocity,
            Self::Timed(_) => 0.0,
        }
    }

    fn step(&mut self, dt_s: f32, pref: MotionPreference) -> bool {
        match self {
            Self::Spring { spec, state } => state.step_or_snap(spec, dt_s, pref.is_reduced()),
            Self::Timed(t) => t.step(dt_s, pref),
        }
    }
}

#[derive(Debug, Clone)]
struct NamedTrack {
    key: String,
    track: TrackState,
    active: bool,
}

/// Stateful Direct-FFI engine backing [`MotionHybrid`] with named physics tracks and a pure drag solver.
#[derive(Debug, Clone)]
pub struct DirectMotionEngine {
    preference: MotionPreference,
    paused: bool,
    time_scale: f32,
    tracks: Vec<NamedTrack>,
    drag: PureDragSolver,
}

impl Default for DirectMotionEngine {
    fn default() -> Self {
        Self {
            preference: MotionPreference::Full,
            paused: false,
            time_scale: 1.0,
            tracks: Vec::new(),
            drag: PureDragSolver::default(),
        }
    }
}

impl DirectMotionEngine {
    /// Creates an empty [`DirectMotionEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn upsert_track(&mut self, key: &str, track: TrackState, active: bool) {
        if let Some(entry) = self.tracks.iter_mut().find(|t| t.key == key) {
            entry.track = track;
            entry.active = active;
        } else {
            self.tracks.push(NamedTrack {
                key: key.to_owned(),
                track,
                active,
            });
        }
    }
}

impl MotionHybrid for DirectMotionEngine {
    #[inline]
    fn set_preference(&mut self, preference: WireMotionPreference) {
        self.preference = from_wire_pref(preference);
    }

    #[inline]
    fn preference(&mut self) -> WireMotionPreference {
        to_wire_pref(self.preference)
    }

    #[inline]
    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    #[inline]
    fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = if scale.is_finite() { scale.max(0.0) } else { 1.0 };
    }

    fn animate_spring(
        &mut self,
        key: &str,
        spec: WireSpringSpec,
        from: f32,
        to: f32,
        initial_velocity: f32,
    ) {
        let native_spec = from_wire_spring(spec);
        let state = SpringState::with_velocity(from, initial_velocity, to);
        let active = !state.is_settled(&native_spec);
        self.upsert_track(
            key,
            TrackState::Spring {
                spec: native_spec,
                state,
            },
            active,
        );
    }

    fn animate_timed(
        &mut self,
        key: &str,
        duration_s: f32,
        delay_s: f32,
        easing: WireEasingCurve,
        from: f32,
        to: f32,
    ) {
        let f = if from.is_finite() { from } else { 0.0 };
        let dst = if to.is_finite() { to } else { 0.0 };
        let dur = if duration_s.is_finite() { duration_s.max(0.0) } else { 0.0 };
        let del = if delay_s.is_finite() { delay_s.max(0.0) } else { 0.0 };
        let instant = dur <= 0.0 && del <= 0.0;
        let t = TimedTransition {
            from: f,
            to: dst,
            value: if instant { dst } else { f },
            duration_s: dur,
            delay_s: del,
            elapsed_s: 0.0,
            easing: from_wire_easing(easing),
            reduced_motion_instant: true,
        };
        let active = !t.is_settled();
        self.upsert_track(key, TrackState::Timed(t), active);
    }

    fn set_immediate(&mut self, key: &str, value: f32) {
        let v = if value.is_finite() { value } else { 0.0 };
        let t = TimedTransition {
            from: v,
            to: v,
            value: v,
            duration_s: 0.0,
            delay_s: 0.0,
            elapsed_s: 0.0,
            easing: EasingCurve::Linear,
            reduced_motion_instant: true,
        };
        self.upsert_track(key, TrackState::Timed(t), false);
    }

    fn remove_track(&mut self, key: &str) -> bool {
        let Some(idx) = self.tracks.iter().position(|t| t.key == key) else {
            return false;
        };
        self.tracks.swap_remove(idx);
        true
    }

    fn clear(&mut self) {
        self.tracks.clear();
        self.drag = PureDragSolver::default();
    }

    fn tick(&mut self, dt_s: f32) -> TickResult {
        let effective_dt = if self.paused || !dt_s.is_finite() || dt_s <= 0.0 {
            0.0
        } else {
            dt_s * self.time_scale
        };
        let pref = self.preference;
        let mut samples = Vec::with_capacity(self.tracks.len());
        let mut completed = Vec::new();
        let mut any_active = false;

        for entry in &mut self.tracks {
            if entry.active && effective_dt > 0.0 {
                let settled = entry.track.step(effective_dt, pref);
                if settled {
                    entry.active = false;
                    completed.push(entry.key.clone());
                }
            }
            if entry.active {
                any_active = true;
            }
            samples.push(MotionTrackSample {
                key: entry.key.clone(),
                value: entry.track.value(),
                velocity: entry.track.velocity(),
                settled: !entry.active,
            });
        }

        TickResult {
            active: any_active,
            samples,
            completed,
        }
    }

    #[inline]
    fn value(&mut self, key: &str) -> Option<f32> {
        self.tracks
            .iter()
            .find(|t| t.key == key)
            .map(|t| t.track.value())
    }

    #[inline]
    fn velocity(&mut self, key: &str) -> Option<f32> {
        self.tracks
            .iter()
            .find(|t| t.key == key)
            .map(|t| t.track.velocity())
    }

    #[inline]
    fn has_active(&mut self) -> bool {
        self.tracks.iter().any(|t| t.active)
    }

    #[inline]
    fn spring_from_duration_bounce(&mut self, duration_s: f32, bounce: f32) -> WireSpringSpec {
        to_wire_spring(SpringSpec::from_duration_bounce(duration_s, bounce))
    }

    #[inline]
    fn spring_settle_duration_s(&mut self, spec: WireSpringSpec) -> f32 {
        from_wire_spring(spec).settle_duration_s()
    }

    #[inline]
    fn eval_spring(
        &mut self,
        spec: WireSpringSpec,
        from: f32,
        to: f32,
        initial_velocity: f32,
        t_s: f32,
    ) -> MotionEvalSample {
        let native = from_wire_spring(spec);
        let state = SpringState::with_velocity(from, initial_velocity, to);
        let (value, velocity) = state.eval_at(&native, t_s);
        MotionEvalSample { value, velocity }
    }

    #[inline]
    fn eval_easing(&mut self, easing: WireEasingCurve, t: f32) -> f32 {
        from_wire_easing(easing).evaluate(t)
    }

    #[inline]
    fn eval_decay(
        &mut self,
        spec: WireDecaySpec,
        start_pos: f32,
        initial_velocity: f32,
        t_s: f32,
    ) -> MotionEvalSample {
        let native = from_wire_decay(spec);
        let (value, velocity) = native.evaluate(start_pos, initial_velocity, t_s);
        MotionEvalSample { value, velocity }
    }

    #[inline]
    fn decay_projected_distance(&mut self, spec: WireDecaySpec, velocity: f32) -> f32 {
        from_wire_decay(spec).projected_distance(velocity)
    }

    #[inline]
    fn eval_rubber_band(&mut self, spec: WireRubberBandSpec, raw: f32, viewport: f32) -> f32 {
        from_wire_rubber_band(spec).forward(raw, viewport)
    }

    #[inline]
    fn eval_rubber_band_inverse(
        &mut self,
        spec: WireRubberBandSpec,
        visual: f32,
        viewport: f32,
    ) -> f32 {
        from_wire_rubber_band(spec).inverse(visual, viewport)
    }

    fn eval_keyframes(&mut self, stops: Vec<WireKeyframeStop>, progress: f32) -> f32 {
        let native: Vec<KeyframeStop> = stops
            .into_iter()
            .map(|s| KeyframeStop {
                offset: s.offset,
                value: s.value,
                easing: from_wire_easing(s.easing),
            })
            .collect();
        evaluate_keyframes(&native, progress)
    }

    fn compute_stagger(
        &mut self,
        count: u32,
        delay_ms: u32,
        start_delay_ms: u32,
        from: WireStaggerFrom,
    ) -> Vec<u32> {
        let spec = StaggerSpec::new(delay_ms)
            .start_delay_ms(start_delay_ms)
            .from(from_wire_stagger_from(from));
        let n = count as usize;
        (0..n).map(|i| spec.delay_for(i, n)).collect()
    }

    fn evaluate_timeline(
        &mut self,
        steps: Vec<TimelineStepInput>,
        time_ms: f32,
    ) -> Vec<MotionTrackSample> {
        let t = if time_ms.is_finite() { time_ms.max(0.0) } else { 0.0 };
        let mut by_track: HashMap<String, Vec<TimelineStepInput>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for step in steps {
            if !by_track.contains_key(&step.track) {
                order.push(step.track.clone());
            }
            by_track.entry(step.track.clone()).or_default().push(step);
        }

        let mut out = Vec::with_capacity(order.len());
        for track in order {
            let mut segs = by_track.remove(&track).unwrap_or_default();
            segs.sort_by_key(|s| s.start_ms);
            let mut val = segs.first().map_or(0.0, |s| s.from);
            let mut settled = true;
            for seg in &segs {
                let start = seg.start_ms as f32;
                let dur = seg.duration_ms as f32;
                let end = start + dur;
                if t < start {
                    settled = false;
                    break;
                }
                if dur <= 0.0 || t >= end {
                    val = seg.to;
                } else {
                    let frac = ((t - start) / dur).clamp(0.0, 1.0);
                    let eased = from_wire_easing(seg.easing.clone()).sample(frac);
                    val = lerp_f32(seg.from, seg.to, eased);
                    settled = false;
                }
            }
            out.push(MotionTrackSample {
                key: track,
                value: val,
                velocity: 0.0,
                settled,
            });
        }
        out
    }

    fn drag_configure(&mut self, config: WireDragConfig, initial_x: f32, initial_y: f32) {
        self.drag.configure(config, initial_x, initial_y);
    }

    #[inline]
    fn drag_begin(&mut self) -> WireDragState {
        self.drag.begin()
    }

    #[inline]
    fn drag_update(&mut self, translation_x: f32, translation_y: f32) -> WireDragState {
        self.drag.update(translation_x, translation_y)
    }

    #[inline]
    fn drag_release(&mut self, velocity_x: f32, velocity_y: f32) -> WireDragState {
        self.drag.release(velocity_x, velocity_y)
    }

    #[inline]
    fn drag_step(&mut self, dt_s: f32) -> WireDragState {
        self.drag.step(dt_s, self.preference)
    }
}
