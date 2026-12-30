//! Pure wire-type converters and stateful 2D [`PureDragSolver`] for [`super::DirectMotionEngine`].

use nativeview_physics::{
    DecaySpec, DecayState, EasingCurve, RubberBandSpec, SpringSpec, SpringState, StepPosition,
};

use crate::choreography::StaggerFrom;
use crate::drag::DragRange;
use crate::spec::{
    DecaySpec as WireDecaySpec, DragAxis as WireDragAxis, DragBounds as WireDragBounds,
    DragConfig as WireDragConfig, DragState as WireDragState, EasingCurve as WireEasingCurve,
    MotionPreference, RubberBandSpec as WireRubberBandSpec, SpringSpec as WireSpringSpec,
    StaggerFrom as WireStaggerFrom, StepPosition as WireStepPosition,
};

#[inline]
const fn from_wire_step_pos(pos: WireStepPosition) -> StepPosition {
    match pos {
        WireStepPosition::JumpStart => StepPosition::JumpStart,
        WireStepPosition::JumpEnd => StepPosition::JumpEnd,
        WireStepPosition::JumpNone => StepPosition::JumpNone,
        WireStepPosition::JumpBoth => StepPosition::JumpBoth,
    }
}

#[inline]
pub(super) fn from_wire_spring(s: WireSpringSpec) -> SpringSpec {
    SpringSpec::new(s.stiffness, s.damping, s.mass)
        .with_rest_thresholds(s.rest_displacement, s.rest_velocity)
}

#[inline]
pub(super) const fn to_wire_spring(s: SpringSpec) -> WireSpringSpec {
    WireSpringSpec {
        stiffness: s.stiffness,
        damping: s.damping,
        mass: s.mass,
        rest_displacement: s.rest_displacement,
        rest_velocity: s.rest_velocity,
    }
}

#[inline]
pub(super) fn from_wire_decay(d: WireDecaySpec) -> DecaySpec {
    DecaySpec::new(d.deceleration_per_ms, d.stop_velocity_eps, d.max_velocity)
}

#[inline]
pub(super) fn from_wire_rubber_band(rb: WireRubberBandSpec) -> RubberBandSpec {
    RubberBandSpec::new(rb.c, rb.min_viewport)
}

#[inline]
pub(super) fn from_wire_easing(e: WireEasingCurve) -> EasingCurve {
    match e {
        WireEasingCurve::Linear => EasingCurve::Linear,
        WireEasingCurve::Ease => EasingCurve::Ease,
        WireEasingCurve::EaseIn => EasingCurve::EaseIn,
        WireEasingCurve::EaseOut => EasingCurve::EaseOut,
        WireEasingCurve::EaseInOut => EasingCurve::EaseInOut,
        WireEasingCurve::CubicBezier { x1, y1, x2, y2 } => EasingCurve::CubicBezier(x1, y1, x2, y2),
        WireEasingCurve::Step { count, position } => {
            EasingCurve::steps(count, from_wire_step_pos(position))
        }
        WireEasingCurve::Spring(s) => EasingCurve::Spring(from_wire_spring(s)),
    }
}

#[inline]
pub(super) const fn from_wire_stagger_from(from: WireStaggerFrom) -> StaggerFrom {
    match from {
        WireStaggerFrom::First => StaggerFrom::First,
        WireStaggerFrom::Last => StaggerFrom::Last,
        WireStaggerFrom::Center => StaggerFrom::Center,
        WireStaggerFrom::Index(i) => StaggerFrom::Index(i as usize),
    }
}

#[derive(Debug, Clone, Copy)]
enum DragAxisSettle {
    Idle,
    Spring {
        spec: SpringSpec,
        state: SpringState,
    },
    Decay {
        spec: DecaySpec,
        state: DecayState,
        lo: f32,
        hi: f32,
    },
}

/// Pure, view-independent 2D drag solver with elastic rubber-band bounds, momentum projection,
/// snap detents, and spring/decay settle stepping.
#[derive(Debug, Clone)]
pub(super) struct PureDragSolver {
    axis: WireDragAxis,
    bounds: WireDragBounds,
    elastic: Option<RubberBandSpec>,
    elastic_viewport: f32,
    momentum: Option<DecaySpec>,
    spring: SpringSpec,
    snaps: [Vec<f32>; 2],
    pos: [f32; 2],
    vel: [f32; 2],
    target: [f32; 2],
    origin: [f32; 2],
    dragging: bool,
    /// The contact moved since it went down.
    moved: bool,
    /// Where each axis was heading when the contact caught it (a spring; a fling just stops).
    caught: [Option<f32>; 2],
    settle: [DragAxisSettle; 2],
}

impl Default for PureDragSolver {
    fn default() -> Self {
        Self {
            axis: WireDragAxis::Both,
            bounds: WireDragBounds {
                min_x: f32::NEG_INFINITY,
                max_x: f32::INFINITY,
                min_y: f32::NEG_INFINITY,
                max_y: f32::INFINITY,
            },
            elastic: None,
            elastic_viewport: crate::DEFAULT_ELASTIC_VIEWPORT,
            momentum: None,
            spring: SpringSpec::default(),
            snaps: [Vec::new(), Vec::new()],
            pos: [0.0; 2],
            vel: [0.0; 2],
            target: [0.0; 2],
            origin: [0.0; 2],
            dragging: false,
            moved: false,
            caught: [None; 2],
            settle: [DragAxisSettle::Idle; 2],
        }
    }
}

impl PureDragSolver {
    fn axis_enabled(&self, i: usize) -> bool {
        match self.axis {
            WireDragAxis::X => i == 0,
            WireDragAxis::Y => i == 1,
            WireDragAxis::Both => true,
        }
    }

    fn range(&self, i: usize) -> (f32, f32) {
        if i == 0 {
            let lo = if self.bounds.min_x.is_nan() { f32::NEG_INFINITY } else { self.bounds.min_x };
            let hi = if self.bounds.max_x.is_nan() { f32::INFINITY } else { self.bounds.max_x };
            if lo <= hi { (lo, hi) } else { (hi, lo) }
        } else {
            let lo = if self.bounds.min_y.is_nan() { f32::NEG_INFINITY } else { self.bounds.min_y };
            let hi = if self.bounds.max_y.is_nan() { f32::INFINITY } else { self.bounds.max_y };
            if lo <= hi { (lo, hi) } else { (hi, lo) }
        }
    }

    fn axis_range(&self, i: usize) -> DragRange {
        DragRange { bounds: self.range(i), band: self.elastic, viewport: self.elastic_viewport }
    }

    fn nearest_snap(snaps: &[f32], projected: f32) -> f32 {
        snaps
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .min_by(|a, b| (*a - projected).abs().total_cmp(&(*b - projected).abs()))
            .unwrap_or(projected)
    }

    fn snapshot(&self) -> WireDragState {
        let settling = !matches!(self.settle[0], DragAxisSettle::Idle)
            || !matches!(self.settle[1], DragAxisSettle::Idle);
        WireDragState {
            x: self.pos[0],
            y: self.pos[1],
            velocity_x: self.vel[0],
            velocity_y: self.vel[1],
            target_x: self.target[0],
            target_y: self.target[1],
            dragging: self.dragging,
            settling,
        }
    }

    pub(super) fn configure(&mut self, cfg: WireDragConfig, initial_x: f32, initial_y: f32) {
        self.axis = cfg.axis;
        self.bounds = cfg.bounds;
        self.elastic = cfg.elastic.map(from_wire_rubber_band);
        self.elastic_viewport = if cfg.elastic_viewport.is_finite() && cfg.elastic_viewport > 0.0 {
            cfg.elastic_viewport
        } else {
            crate::DEFAULT_ELASTIC_VIEWPORT
        };
        self.momentum = cfg.momentum.map(from_wire_decay);
        self.spring = from_wire_spring(cfg.spring);
        self.snaps = [cfg.snap_points_x, cfg.snap_points_y];
        let x = if initial_x.is_finite() { initial_x } else { 0.0 };
        let y = if initial_y.is_finite() { initial_y } else { 0.0 };
        self.pos = [x, y];
        self.vel = [0.0; 2];
        self.target = [x, y];
        self.origin = [x, y];
        self.dragging = false;
        self.settle = [DragAxisSettle::Idle; 2];
    }

    pub(super) fn begin(&mut self) -> WireDragState {
        // A contact on top of one whose release was lost takes over what that one owes.
        if !self.dragging {
            self.moved = false;
            self.caught = self.settle.map(|settle| match settle {
                DragAxisSettle::Spring { state, .. } => Some(state.target),
                DragAxisSettle::Idle | DragAxisSettle::Decay { .. } => None,
            });
        }
        for i in 0..2 {
            if self.axis_enabled(i) {
                self.settle[i] = DragAxisSettle::Idle;
                self.vel[i] = 0.0;
                self.origin[i] = self.axis_range(i).raw(self.pos[i]);
                self.target[i] = self.pos[i];
            }
        }
        self.dragging = true;
        self.snapshot()
    }

    pub(super) fn update(&mut self, tx: f32, ty: f32) -> WireDragState {
        if !self.dragging {
            self.begin();
        }
        self.moved = true;
        let delta = [tx, ty];
        for i in 0..2 {
            if self.axis_enabled(i) && delta[i].is_finite() {
                let raw = self.origin[i] + delta[i];
                let shown = self.axis_range(i).shown(raw);
                self.pos[i] = shown;
                self.target[i] = shown;
            }
        }
        self.snapshot()
    }

    pub(super) fn release(&mut self, vx: f32, vy: f32) -> WireDragState {
        if !self.dragging {
            return self.snapshot();
        }
        self.dragging = false;
        let v = [
            if vx.is_finite() { vx } else { 0.0 },
            if vy.is_finite() { vy } else { 0.0 },
        ];
        for i in 0..2 {
            if !self.axis_enabled(i) {
                continue;
            }
            let pos = self.pos[i];
            if !self.moved {
                // Nothing was dragged: what the contact caught goes on.
                if let Some(target) = self.caught[i].take() {
                    self.target[i] = target;
                    let state = SpringState::with_velocity(pos, 0.0, target);
                    self.settle[i] = DragAxisSettle::Spring { spec: self.spring, state };
                }
                continue;
            }
            let (lo, hi) = self.range(i);
            let projected = pos + self.momentum.map_or(0.0, |d| d.projected_distance(v[i]));
            if pos < lo || pos > hi {
                let tgt = if self.snaps[i].is_empty() {
                    pos.clamp(lo, hi)
                } else {
                    Self::nearest_snap(&self.snaps[i], projected).clamp(lo, hi)
                };
                self.target[i] = tgt;
                self.vel[i] = v[i];
                self.settle[i] = DragAxisSettle::Spring {
                    spec: self.spring,
                    state: SpringState::with_velocity(pos, v[i], tgt),
                };
            } else if !self.snaps[i].is_empty() {
                let tgt = Self::nearest_snap(&self.snaps[i], projected).clamp(lo, hi);
                self.target[i] = tgt;
                self.vel[i] = v[i];
                self.settle[i] = DragAxisSettle::Spring {
                    spec: self.spring,
                    state: SpringState::with_velocity(pos, v[i], tgt),
                };
            } else if let Some(decay) = self.momentum.filter(|d| d.projected_distance(v[i]) != 0.0) {
                let st = DecayState::new(pos, v[i]);
                let (clamped_tgt, _) = st.clamped_settle(&decay, lo, hi);
                self.target[i] = clamped_tgt;
                self.vel[i] = v[i];
                self.settle[i] = DragAxisSettle::Decay {
                    spec: decay,
                    state: st,
                    lo,
                    hi,
                };
            } else {
                self.target[i] = pos;
                self.vel[i] = 0.0;
                self.settle[i] = DragAxisSettle::Idle;
            }
        }
        self.snapshot()
    }

    pub(super) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> WireDragState {
        let dt = if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 };
        for i in 0..2 {
            match &mut self.settle[i] {
                DragAxisSettle::Idle => {}
                DragAxisSettle::Spring { spec, state } => {
                    let settled = state.step_or_snap(spec, dt, pref.is_reduced());
                    self.pos[i] = state.value;
                    self.vel[i] = state.velocity;
                    if settled {
                        self.settle[i] = DragAxisSettle::Idle;
                    }
                }
                DragAxisSettle::Decay { spec, state, lo, hi } => {
                    if pref.is_reduced() {
                        let (tgt, _) = state.clamped_settle(spec, *lo, *hi);
                        self.pos[i] = tgt;
                        self.vel[i] = 0.0;
                        self.settle[i] = DragAxisSettle::Idle;
                    } else {
                        let settled = state.step(spec, dt);
                        if state.value < *lo || state.value > *hi {
                            self.pos[i] = state.value.clamp(*lo, *hi);
                            self.vel[i] = 0.0;
                            self.settle[i] = DragAxisSettle::Idle;
                        } else {
                            self.pos[i] = state.value;
                            self.vel[i] = state.velocity;
                            if settled {
                                self.settle[i] = DragAxisSettle::Idle;
                            }
                        }
                    }
                }
            }
        }
        self.snapshot()
    }
}
