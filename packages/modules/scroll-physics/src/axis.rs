//! Per-axis closed-form scroll physics state ([`ActiveScrollAxis`], [`AxisPhase`]) delegating
//! all analytical integration to `nativeview-physics` (`DecaySpec`, `RubberBandSpec`,
//! `SmoothWheelSpec`, `SpringSpec`/`SpringState`, and `VelocityTracker`).

use nativeview_layout::ScrollTimestampMs;
use nativeview_physics::{
    DEFAULT_SMOOTH_WHEEL_EPS, DecaySpec, DecayState, RubberBandSpec, SmoothWheelSpec, SpringSpec,
    SpringState, VelocityTracker, VelocityTrackerConfig,
};
use nativeview_tables::tables::OverscrollBehavior;

use crate::behavior::SnapQuery;

pub(crate) const MAX_VELOCITY_PX_S: f32 = VelocityTrackerConfig::SCROLL.max_velocity;
pub(crate) const MIN_FLING_VELOCITY_PX_S: f32 = 40.0;
pub(crate) const VELOCITY_PAUSE_RESET_MS: u64 = VelocityTrackerConfig::SCROLL.pause_reset_ms.0;
pub(crate) const SPRING_POS_EPS_PX: f32 = 0.25;
pub(crate) const SPRING_VEL_EPS_PX_S: f32 = 5.0;
const IMPACT_VEL_DAMPING: f32 = 0.35;

/// Lifecycle phase of one scroll container axis inside [`crate::PooledScrollPhysics`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisPhase {
    /// Axis is at rest with no active drag or animation.
    #[default]
    Idle = 0,
    /// User pointer/touch/trackpad gesture is actively moving the axis.
    Dragging = 1,
    /// Exponentially easing toward [`ActiveScrollAxis::target`] after a discrete wheel step.
    SmoothWheel = 2,
    /// Coasting under closed-form inertial deceleration after release.
    Momentum = 3,
    /// Springing back from rubber-band overscroll toward `0.0`.
    RubberBand = 4,
    /// Springing toward a resolved snap point ([`ActiveScrollAxis::target`]).
    Snap = 5,
}

impl AxisPhase {
    /// Returns `true` when this phase requires frame ticks to advance toward rest.
    #[inline]
    pub const fn is_animating(self) -> bool {
        matches!(
            self,
            Self::SmoothWheel | Self::Momentum | Self::RubberBand | Self::Snap
        )
    }
}

/// Per-axis closed-form scroll physics state (`Copy`, zero heap fields).
#[derive(Debug, Clone, Copy)]
pub struct ActiveScrollAxis {
    /// Current lifecycle phase of this axis.
    pub phase: AxisPhase,
    /// Current clamped scroll position in logical pixels (`0.0..=max`).
    pub pos: f32,
    /// Current instantaneous scroll velocity in logical px/s.
    pub vel: f32,
    /// Current visual rubber-band overscroll displacement in logical pixels.
    pub overscroll: f32,
    /// Target offset for [`AxisPhase::SmoothWheel`] or [`AxisPhase::Snap`].
    pub target: f32,
    /// Starting offset captured when entering a closed-form animation phase.
    pub start_pos: f32,
    /// Clamped scroll position at the beginning of the current drag gesture.
    pub drag_start_pos: f32,
    /// Starting velocity captured when entering a closed-form animation phase.
    pub start_vel: f32,
    /// Total elapsed seconds in the current closed-form animation phase.
    pub elapsed_s: f32,
    /// Minimum scrollable offset in logical pixels (`0.0` in LTR/vertical; `-max_scroll` in RTL X).
    pub min: f32,
    /// Maximum scrollable offset in logical pixels (`>= 0.0` in LTR/vertical; `0.0` in RTL X).
    pub max: f32,
    /// Container viewport extent along this axis in logical pixels.
    pub viewport: f32,
    /// Timestamp of the most recent input event affecting this axis.
    pub last_input_ms: ScrollTimestampMs,
    /// Whether rubber-band bounce is permitted on this axis.
    pub bounce_enabled: bool,
    /// Effective CSS/NV overscroll chaining policy for this axis.
    pub overscroll_behavior: OverscrollBehavior,
    /// Asymptotic rubber-band curve parameters active on this axis.
    pub rubber_band: RubberBandSpec,
}

impl Default for ActiveScrollAxis {
    #[inline]
    fn default() -> Self {
        Self {
            phase: AxisPhase::Idle,
            pos: 0.0,
            vel: 0.0,
            overscroll: 0.0,
            target: 0.0,
            start_pos: 0.0,
            drag_start_pos: 0.0,
            start_vel: 0.0,
            elapsed_s: 0.0,
            min: 0.0,
            max: 0.0,
            viewport: 1.0,
            last_input_ms: ScrollTimestampMs::new(0),
            bounce_enabled: false,
            overscroll_behavior: OverscrollBehavior::Auto,
            rubber_band: RubberBandSpec::APPLE,
        }
    }
}

impl ActiveScrollAxis {
    #[inline]
    pub(crate) fn is_idle(&self) -> bool {
        self.phase == AxisPhase::Idle && self.overscroll.abs() <= 1e-4
    }

    #[inline]
    pub(crate) fn span(&self) -> f32 {
        (self.max - self.min).max(0.0)
    }

    #[inline]
    pub(crate) fn sync_bounds(
        &mut self,
        pos: f32,
        max_extent: f32,
        viewport: f32,
        bounce: Option<RubberBandSpec>,
        behavior: OverscrollBehavior,
        is_rtl: bool,
    ) {
        let extent = max_extent.max(0.0);
        if is_rtl {
            self.min = -extent;
            self.max = 0.0;
        } else {
            self.min = 0.0;
            self.max = extent;
        }
        self.viewport = viewport.max(1.0);
        self.bounce_enabled = bounce.is_some();
        if let Some(rb) = bounce {
            self.rubber_band = rb;
        }
        self.overscroll_behavior = behavior;
        if self.phase == AxisPhase::Idle {
            self.pos = pos.clamp(self.min, self.max);
            self.target = self.pos;
            self.drag_start_pos = self.pos;
        }
    }

    /// Updates exponentially-weighted release velocity estimator during `Dragging`.
    #[inline]
    pub(crate) fn record_drag_velocity(&mut self, delta: f32, dt_ms: u64) {
        let mut tracker = VelocityTracker::with_velocity(VelocityTrackerConfig::SCROLL, self.vel);
        tracker.record_dt(delta, dt_ms);
        self.vel = tracker.velocity();
    }

    /// Adopts the core gesture arena's release velocity `v` on an axis that was still following
    /// the finger at release (dragging, not stretched, moving the same way, input within the
    /// pause window), so nested containers that stopped consuming never fling. A zero `v` (below
    /// the host's minimum fling velocity) stops every dragging axis.
    pub(crate) fn adopt_release_velocity(&mut self, v: f32, paused_ms: u64) {
        if self.phase == AxisPhase::Dragging
            && self.overscroll.abs() <= 1e-4
            && v.is_finite()
            && (v == 0.0 || (paused_ms <= VELOCITY_PAUSE_RESET_MS && self.vel * v > 0.0))
        {
            self.vel = v.clamp(-MAX_VELOCITY_PX_S, MAX_VELOCITY_PX_S);
        }
    }

    /// Unwinds active overscroll before consuming clamped motion; returns `(changed, leftover)`.
    /// Resets closed-form spring state so active `RubberBand` never teleports back on the next tick.
    pub(crate) fn unwind_overscroll(
        &mut self,
        rem: f32,
        is_phased_drag: bool,
        dt_ms: u64,
    ) -> (bool, f32) {
        if self.overscroll.abs() <= 1e-4 || rem.abs() <= 1e-5 {
            return (false, rem);
        }
        let prev = self.overscroll;
        let rb = self.rubber_band;
        let raw = rb.inverse(prev, self.viewport);
        let raw_next = raw + rem;
        if (prev < 0.0 && raw_next >= 0.0) || (prev > 0.0 && raw_next <= 0.0) {
            self.overscroll = 0.0;
            self.start_pos = 0.0;
            self.start_vel = 0.0;
            self.elapsed_s = 0.0;
            if is_phased_drag {
                if self.phase != AxisPhase::Dragging {
                    self.drag_start_pos = self.pos;
                }
                self.phase = AxisPhase::Dragging;
                self.record_drag_velocity(-prev, dt_ms);
            } else {
                self.phase = AxisPhase::Idle;
                self.vel = 0.0;
            }
            (true, raw_next)
        } else {
            let next_vis = rb.forward(raw_next, self.viewport);
            let vis_delta = next_vis - prev;
            let changed = vis_delta.abs() > 1e-4;
            self.overscroll = next_vis;
            self.start_pos = next_vis;
            self.start_vel = 0.0;
            self.elapsed_s = 0.0;
            if is_phased_drag {
                if self.phase != AxisPhase::Dragging {
                    self.drag_start_pos = self.pos;
                }
                self.phase = AxisPhase::Dragging;
                self.record_drag_velocity(vis_delta, dt_ms);
            } else if self.phase == AxisPhase::RubberBand {
                self.vel = 0.0;
            }
            (changed, 0.0)
        }
    }

    /// Feeds unconsumed residual `rem` into local rubber-band stretch when permitted, updating
    /// drag velocity from the damped visual displacement so pre-boundary velocity never launches
    /// the viewport outward on release.
    pub(crate) fn apply_rubber_band_drag(&mut self, rem: f32, dt_ms: u64) -> bool {
        if !self.bounce_enabled || rem.abs() <= 1e-5 {
            return false;
        }
        let prev = self.overscroll;
        let rb = self.rubber_band;
        let raw = rb.inverse(prev, self.viewport);
        let next_vis = rb.forward(raw + rem, self.viewport);
        let vis_delta = next_vis - prev;
        let changed = vis_delta.abs() > 1e-4;
        self.overscroll = next_vis;
        self.start_pos = next_vis;
        self.start_vel = 0.0;
        self.elapsed_s = 0.0;
        if self.phase != AxisPhase::Dragging {
            self.drag_start_pos = self.pos;
        }
        self.phase = AxisPhase::Dragging;
        self.record_drag_velocity(vis_delta, dt_ms);
        changed
    }

    /// Accumulates a discrete wheel step into smooth easing (`SmoothWheel`).
    pub(crate) fn accumulate_smooth_wheel(&mut self, cur_pos: f32, delta: f32) -> bool {
        let base_target = if self.phase == AxisPhase::SmoothWheel {
            self.target
        } else {
            self.pos = cur_pos.clamp(self.min, self.max);
            self.pos
        };
        let next_target = (base_target + delta).clamp(self.min, self.max);
        let changed = (next_target - self.pos).abs() > DEFAULT_SMOOTH_WHEEL_EPS
            || (next_target - base_target).abs() > 1e-4;
        self.target = next_target;
        self.overscroll = 0.0;
        self.vel = 0.0;
        if (self.target - self.pos).abs() > DEFAULT_SMOOTH_WHEEL_EPS {
            self.phase = AxisPhase::SmoothWheel;
        } else {
            self.pos = self.target;
            self.phase = AxisPhase::Idle;
        }
        changed
    }

    /// Transitions a `Dragging` axis on gesture end/cancel into `RubberBand`, `Snap`, `Momentum`,
    /// or `Idle`. Reports separately whether `self.pos` changed and whether a snap settled.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_drag(
        &mut self,
        cancelled: bool,
        allow_synthetic_momentum: bool,
        reduced_motion: bool,
        decay: Option<DecaySpec>,
        min_fling_vel: f32,
        spring: SpringSpec,
        snap_target_fn: impl FnOnce(SnapQuery) -> Option<f32>,
        paused_ms: u64,
    ) -> FinishDragOutcome {
        if self.phase != AxisPhase::Dragging && self.overscroll.abs() <= 1e-4 {
            return FinishDragOutcome::default();
        }
        if paused_ms > VELOCITY_PAUSE_RESET_MS {
            self.vel = 0.0;
        }
        let omega = spring.angular_frequency();
        if self.overscroll.abs() > 1e-4 {
            // Manual drag release must never launch further outward past the lifted stretch,
            // nor allow inward velocity to overshoot across zero.
            let mut v0 = if cancelled { 0.0 } else { self.vel };
            if self.overscroll * v0 > 0.0 {
                v0 = 0.0;
            } else if self.overscroll * v0 < 0.0 {
                let cap = omega * self.overscroll.abs();
                v0 = v0.clamp(-cap, cap);
            }
            self.start_pos = self.overscroll;
            self.start_vel = v0;
            self.elapsed_s = 0.0;
            self.phase = AxisPhase::RubberBand;
            return FinishDragOutcome::default();
        }

        let vel_for_proj = if !cancelled && allow_synthetic_momentum {
            self.vel
        } else {
            0.0
        };
        let projected_position = match decay {
            Some(d) if vel_for_proj.abs() >= min_fling_vel => {
                self.pos + d.projected_distance(vel_for_proj)
            }
            _ => self.pos,
        };

        if let Some(raw_target) = snap_target_fn(SnapQuery {
            position: self.pos,
            velocity: vel_for_proj,
            projected_position,
            viewport: self.viewport,
            max_offset: self.span(),
        })
        .filter(|t| t.is_finite())
        {
            let target = raw_target.clamp(self.min, self.max);
            let dist = target - self.pos;
            if dist.abs() <= SPRING_POS_EPS_PX {
                let prev_pos = self.pos;
                let snap_settled = (target - self.drag_start_pos).abs() > 1e-4;
                self.pos = target;
                self.target = target;
                self.drag_start_pos = target;
                self.vel = 0.0;
                self.phase = AxisPhase::Idle;
                return FinishDragOutcome {
                    pos_changed: (self.pos - prev_pos).abs() > 1e-4,
                    snap_settled,
                };
            }
            if reduced_motion {
                let prev_pos = self.pos;
                self.pos = target;
                self.target = target;
                self.drag_start_pos = target;
                self.vel = 0.0;
                self.phase = AxisPhase::Idle;
                return FinishDragOutcome {
                    pos_changed: (self.pos - prev_pos).abs() > 1e-4,
                    snap_settled: true,
                };
            }
            let mut v0 = if cancelled { 0.0 } else { self.vel };
            if v0 * dist <= 0.0 {
                v0 = 0.0;
            } else {
                let cap = omega * dist.abs();
                v0 = v0.clamp(-cap, cap);
            }
            self.start_pos = self.pos.clamp(self.min, self.max);
            self.target = target;
            self.start_vel = v0;
            self.vel = v0;
            self.elapsed_s = 0.0;
            self.phase = AxisPhase::Snap;
            return FinishDragOutcome::default();
        }

        if !cancelled
            && allow_synthetic_momentum
            && let Some(d) = decay
            && self.vel.abs() >= min_fling_vel
            && self.span() > 0.0
        {
            let max_v = if d.max_velocity.is_finite() && d.max_velocity > 0.0 {
                d.max_velocity
            } else {
                MAX_VELOCITY_PX_S
            };
            self.start_pos = self.pos.clamp(self.min, self.max);
            self.start_vel = self.vel.clamp(-max_v, max_v);
            self.elapsed_s = 0.0;
            self.phase = AxisPhase::Momentum;
        } else {
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
        }
        FinishDragOutcome::default()
    }

    /// Starts a snap settle from the current resting position to `raw_target` (used after discrete
    /// wheel smoothing settles on a snap-enabled container).
    pub(crate) fn start_snap_to(
        &mut self,
        raw_target: f32,
        reduced_motion: bool,
    ) -> FinishDragOutcome {
        if !raw_target.is_finite() {
            return FinishDragOutcome::default();
        }
        let target = raw_target.clamp(self.min, self.max);
        let dist = target - self.pos;
        if dist.abs() <= SPRING_POS_EPS_PX || reduced_motion {
            let prev_pos = self.pos;
            let snap_settled = (target - self.drag_start_pos).abs() > 1e-4
                || dist.abs() > SPRING_POS_EPS_PX;
            self.pos = target;
            self.target = target;
            self.drag_start_pos = target;
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
            return FinishDragOutcome {
                pos_changed: (self.pos - prev_pos).abs() > 1e-4,
                snap_settled,
            };
        }
        self.start_pos = self.pos.clamp(self.min, self.max);
        self.target = target;
        self.start_vel = 0.0;
        self.vel = 0.0;
        self.elapsed_s = 0.0;
        self.phase = AxisPhase::Snap;
        FinishDragOutcome::default()
    }

    /// Starts free-flight momentum explicitly (used for boundary chaining).
    pub(crate) fn start_momentum(&mut self, pos: f32, vel: f32, min_fling_vel: f32, max_vel: f32) {
        if !vel.is_finite() || vel.abs() < min_fling_vel || self.span() <= 0.0 {
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
            return;
        }
        let cap = if max_vel.is_finite() && max_vel > 0.0 {
            max_vel
        } else {
            MAX_VELOCITY_PX_S
        };
        self.pos = pos.clamp(self.min, self.max);
        self.start_pos = self.pos;
        self.start_vel = vel.clamp(-cap, cap);
        self.vel = self.start_vel;
        self.elapsed_s = 0.0;
        self.overscroll = 0.0;
        self.phase = AxisPhase::Momentum;
    }

    fn step_rubber_band(&mut self, dt_s: f32, spring: SpringSpec) -> bool {
        let prev = self.overscroll;
        self.elapsed_s += dt_s;
        let mut state = SpringState::with_velocity(self.start_pos, self.start_vel, 0.0);
        let settled = state.step(&spring, self.elapsed_s);
        let crossed_zero = (self.start_pos != 0.0 && state.value * self.start_pos < 0.0)
            || (self.start_pos == 0.0
                && self.start_vel != 0.0
                && state.value * self.start_vel < 0.0);
        if settled || crossed_zero {
            self.overscroll = 0.0;
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
        } else {
            self.overscroll = state.value;
            self.vel = state.velocity;
        }
        (self.overscroll - prev).abs() > 1e-4 || self.phase == AxisPhase::Idle
    }

    fn step_snap(&mut self, dt_s: f32, spring: SpringSpec) -> (bool, bool, bool) {
        let prev = self.pos;
        self.elapsed_s += dt_s;
        let mut state = SpringState::with_velocity(self.start_pos, self.start_vel, self.target);
        let settled = state.step(&spring, self.elapsed_s);
        if settled {
            self.pos = self.target.clamp(self.min, self.max);
            self.drag_start_pos = self.pos;
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
        } else {
            self.pos = state.value.clamp(self.min, self.max);
            self.vel = state.velocity;
        }
        let clamped_changed = (self.pos - prev).abs() > 1e-4;
        (clamped_changed || settled, clamped_changed, settled)
    }

    /// Advances this axis by `dt_s`. Returns [`AxisStepOutcome`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        dt_s: f32,
        decay_opt: Option<DecaySpec>,
        min_fling_vel: f32,
        spring: SpringSpec,
        wheel_opt: Option<SmoothWheelSpec>,
        can_chain_ancestor: bool,
    ) -> AxisStepOutcome {
        if dt_s <= 0.0 || !dt_s.is_finite() {
            return AxisStepOutcome::default();
        }
        match self.phase {
            AxisPhase::Idle | AxisPhase::Dragging => AxisStepOutcome::default(),
            AxisPhase::SmoothWheel => {
                let prev = self.pos;
                let (next, settled) = match wheel_opt {
                    Some(spec) => spec.step(self.pos, self.target, dt_s),
                    None => (self.target, true),
                };
                self.pos = next.clamp(self.min, self.max);
                if settled {
                    self.vel = 0.0;
                    self.phase = AxisPhase::Idle;
                }
                let changed = (self.pos - prev).abs() > 1e-4;
                AxisStepOutcome {
                    visual_changed: changed || self.phase == AxisPhase::Idle,
                    clamped_changed: changed,
                    snap_settled: false,
                    wheel_settled: settled,
                    chain_residual: None,
                }
            }
            AxisPhase::Momentum => {
                let Some(decay) = decay_opt else {
                    self.vel = 0.0;
                    self.phase = AxisPhase::Idle;
                    return AxisStepOutcome {
                        visual_changed: true,
                        ..Default::default()
                    };
                };
                let prev_pos = self.pos;
                let prev_ov = self.overscroll;
                self.elapsed_s += dt_s;
                let (cur_x, cur_v) =
                    decay.evaluate(self.start_pos, self.start_vel, self.elapsed_s);

                if cur_x < self.min || cur_x > self.max {
                    let bound = if cur_x < self.min { self.min } else { self.max };
                    let t_hit = decay
                        .time_to_reach(self.start_pos, self.start_vel, bound)
                        .map_or(self.elapsed_s, |th| th.clamp(0.0, self.elapsed_s));
                    let (_, v_hit) = decay.evaluate(self.start_pos, self.start_vel, t_hit);
                    let t_rem = (self.elapsed_s - t_hit).max(0.0);
                    self.pos = bound;

                    if self.overscroll_behavior == OverscrollBehavior::Auto
                        && can_chain_ancestor
                        && v_hit.abs() >= min_fling_vel
                    {
                        self.vel = 0.0;
                        self.overscroll = 0.0;
                        self.phase = AxisPhase::Idle;
                        let clamped_changed = (self.pos - prev_pos).abs() > 1e-4;
                        return AxisStepOutcome {
                            visual_changed: true,
                            clamped_changed,
                            snap_settled: false,
                            wheel_settled: false,
                            chain_residual: Some((v_hit, t_rem)),
                        };
                    }

                    let impact_v = IMPACT_VEL_DAMPING * v_hit;
                    if self.bounce_enabled && impact_v.abs() >= SPRING_VEL_EPS_PX_S {
                        self.start_pos = 0.0;
                        self.start_vel = impact_v;
                        self.elapsed_s = 0.0;
                        self.phase = AxisPhase::RubberBand;
                        let _ = self.step_rubber_band(t_rem, spring);
                    } else {
                        self.vel = 0.0;
                        self.overscroll = 0.0;
                        self.phase = AxisPhase::Idle;
                    }
                } else {
                    self.pos = cur_x.clamp(self.min, self.max);
                    self.vel = cur_v;
                    if DecayState::new(self.pos, self.vel).is_settled(&decay) {
                        self.vel = 0.0;
                        self.phase = AxisPhase::Idle;
                    }
                }
                let clamped_changed = (self.pos - prev_pos).abs() > 1e-4;
                let visual_changed = clamped_changed
                    || (self.overscroll - prev_ov).abs() > 1e-4
                    || self.phase == AxisPhase::Idle;
                AxisStepOutcome {
                    visual_changed,
                    clamped_changed,
                    snap_settled: false,
                    wheel_settled: false,
                    chain_residual: None,
                }
            }
            AxisPhase::RubberBand => AxisStepOutcome {
                visual_changed: self.step_rubber_band(dt_s, spring),
                ..Default::default()
            },
            AxisPhase::Snap => {
                let (visual_changed, clamped_changed, snap_settled) = self.step_snap(dt_s, spring);
                AxisStepOutcome {
                    visual_changed,
                    clamped_changed,
                    snap_settled,
                    wheel_settled: false,
                    chain_residual: None,
                }
            }
        }
    }
}

/// Outcome of ending a drag gesture on one [`ActiveScrollAxis`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FinishDragOutcome {
    pub(crate) pos_changed: bool,
    pub(crate) snap_settled: bool,
}

/// Outcome of advancing one [`ActiveScrollAxis`] by one frame timestep.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AxisStepOutcome {
    pub(crate) visual_changed: bool,
    pub(crate) clamped_changed: bool,
    pub(crate) snap_settled: bool,
    pub(crate) wheel_settled: bool,
    pub(crate) chain_residual: Option<(f32, f32)>,
}
