//! Zero-allocation closed-form per-axis scroll physics primitives, platform-tuned profiles
//! (`Apple`/`Android`/`Windows`/`Linux`), rubber-band asymptote drag, critically-damped return
//! spring, discrete smooth-wheel easing, and cross-platform `Shift+Wheel` normalization.
//!
//! Strictly scoped to custom-drawn surfaces (`SkiaBackend` / `skia-shell`); OS-native scroll
//! widget hosts never drive synthetic scroll physics.

use nativeview_tables::tables::OverscrollBehavior;

use super::physics_pool::ScrollTimestampMs;

const RUBBER_BAND_C: f32 = 0.55;
const MIN_RUBBER_VIEWPORT: f32 = 200.0;
const MAX_VELOCITY_PX_S: f32 = 6000.0;
const MIN_FLING_VELOCITY_PX_S: f32 = 40.0;
const VELOCITY_STOP_EPS_PX_S: f32 = 10.0;
const VELOCITY_PAUSE_RESET_MS: u64 = 80;
const SPRING_POS_EPS_PX: f32 = 0.25;
const SPRING_VEL_EPS_PX_S: f32 = 5.0;
const SMOOTH_WHEEL_EPS_PX: f32 = 0.25;
const IMPACT_VEL_DAMPING: f32 = 0.35;

/// Platform-tuned scroll physics profile (`deceleration`, spring frequency, wheel line step,
/// smooth-wheel time constant, and default rubber-band elasticity).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollPhysicsProfile {
    Apple = 0,
    Android = 1,
    Windows = 2,
    Linux = 3,
}

impl Default for ScrollPhysicsProfile {
    #[inline]
    fn default() -> Self {
        Self::platform_default()
    }
}

impl ScrollPhysicsProfile {
    #[inline]
    pub const fn platform_default() -> Self {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            Self::Apple
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "windows"
        )))]
        {
            Self::Linux
        }
    }

    #[inline]
    pub const fn deceleration_per_ms(self) -> f32 {
        match self {
            Self::Apple => 0.998,
            Self::Android => 0.997,
            Self::Windows | Self::Linux => 0.996,
        }
    }

    #[inline]
    pub const fn spring_omega(self) -> f32 {
        match self {
            Self::Apple => 18.0,
            Self::Android | Self::Windows | Self::Linux => 20.0,
        }
    }

    #[inline]
    pub const fn wheel_smooth_tau(self) -> f32 {
        match self {
            Self::Apple => 0.045,
            Self::Windows => 0.060,
            Self::Android | Self::Linux => 0.050,
        }
    }

    #[inline]
    pub const fn px_per_line(self) -> f32 {
        match self {
            Self::Windows => 48.0,
            Self::Apple | Self::Android | Self::Linux => 40.0,
        }
    }

    #[inline]
    pub const fn rubber_band_default(self) -> bool {
        matches!(self, Self::Apple | Self::Android)
    }
}

/// Normalized trackpad/touch gesture phase for smooth pixel deltas.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollTouchPhase {
    #[default]
    None = 0,
    Started = 1,
    Moved = 2,
    Ended = 3,
    Cancelled = 4,
}

/// Scroll input modality driving chaining, wheel smoothing, and rubber-band/momentum physics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollInputKind {
    /// Discrete mouse-wheel detents (deltas already scaled into logical pixels).
    DiscreteLines,
    /// Continuous trackpad / touch pixel deltas with gesture phase and monotonic millisecond clock.
    SmoothPixels {
        phase: ScrollTouchPhase,
        timestamp_ms: u64,
    },
    /// Immediate deterministic delta without wheel smoothing or rubber-band animation.
    Instant,
}

/// Cross-platform `Shift+Wheel` normalization (zero macOS double-swap):
/// swaps `(0, dy) -> (dy, 0)` only when `shift` is held and `dx` is effectively zero.
/// macOS AppKit pre-swaps `Shift+Wheel` to `(dx, 0)`, so `dx.abs() >= 1e-4` makes this a no-op;
/// 2-axis trackpads and unshifted vertical wheels over horizontal carousels remain untouched.
#[inline]
pub fn normalize_shift_wheel(dx: f32, dy: f32, shift: bool) -> (f32, f32) {
    let dx = if dx.is_finite() { dx } else { 0.0 };
    let dy = if dy.is_finite() { dy } else { 0.0 };
    if shift && dx.abs() < 1e-4 && dy.abs() >= 1e-4 {
        (dy, 0.0)
    } else {
        (dx, dy)
    }
}

/// Apple asymptote rubber-band drag resistance: `sign(raw) * c*|raw|*D / (D + c*|raw|)`.
#[inline]
pub fn rubber_band_forward(raw: f32, viewport: f32) -> f32 {
    if !raw.is_finite() || raw == 0.0 {
        return 0.0;
    }
    let d = viewport.max(MIN_RUBBER_VIEWPORT);
    let c_abs = RUBBER_BAND_C * raw.abs();
    raw.signum() * (c_abs * d) / (d + c_abs)
}

/// Exact inverse of [`rubber_band_forward`] for smooth drag unwinding.
#[inline]
pub fn rubber_band_inverse(visual: f32, viewport: f32) -> f32 {
    if !visual.is_finite() || visual == 0.0 {
        return 0.0;
    }
    let d = viewport.max(MIN_RUBBER_VIEWPORT);
    let v = visual.abs().min(d * 0.95);
    visual.signum() * (v * d) / (RUBBER_BAND_C * (d - v))
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisPhase {
    #[default]
    Idle = 0,
    Dragging = 1,
    SmoothWheel = 2,
    Momentum = 3,
    RubberBand = 4,
}

impl AxisPhase {
    #[inline]
    pub const fn is_animating(self) -> bool {
        matches!(self, Self::SmoothWheel | Self::Momentum | Self::RubberBand)
    }
}

/// Per-axis closed-form scroll physics state (`Copy`, zero heap fields).
#[derive(Debug, Clone, Copy, Default)]
pub struct ActiveScrollAxis {
    pub phase: AxisPhase,
    pub pos: f32,
    pub vel: f32,
    pub overscroll: f32,
    pub target: f32,
    pub start_pos: f32,
    pub start_vel: f32,
    pub elapsed_s: f32,
    pub max: f32,
    pub viewport: f32,
    pub last_input_ms: ScrollTimestampMs,
    pub bounce_enabled: bool,
    pub overscroll_behavior: OverscrollBehavior,
}

impl ActiveScrollAxis {
    #[inline]
    pub(crate) fn is_idle(&self) -> bool {
        self.phase == AxisPhase::Idle && self.overscroll.abs() <= 1e-4
    }

    #[inline]
    pub(crate) fn sync_bounds(
        &mut self,
        pos: f32,
        max: f32,
        viewport: f32,
        bounce_enabled: bool,
        behavior: OverscrollBehavior,
    ) {
        self.max = max.max(0.0);
        self.viewport = viewport.max(1.0);
        self.bounce_enabled = bounce_enabled;
        self.overscroll_behavior = behavior;
        if self.phase == AxisPhase::Idle {
            self.pos = pos.clamp(0.0, self.max);
            self.target = self.pos;
        }
    }

    /// Updates exponentially-weighted release velocity estimator during `Dragging`.
    #[inline]
    pub(crate) fn record_drag_velocity(&mut self, delta: f32, dt_ms: u64) {
        if dt_ms == 0 {
            return;
        }
        if dt_ms > VELOCITY_PAUSE_RESET_MS {
            self.vel = 0.0;
            return;
        }
        let dt_s = (dt_ms as f32) * 0.001;
        let inst = (delta / dt_s).clamp(-MAX_VELOCITY_PX_S, MAX_VELOCITY_PX_S);
        self.vel = if self.vel == 0.0 {
            inst
        } else {
            (0.7 * inst + 0.3 * self.vel).clamp(-MAX_VELOCITY_PX_S, MAX_VELOCITY_PX_S)
        };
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
        let raw = rubber_band_inverse(prev, self.viewport);
        let raw_next = raw + rem;
        if (prev < 0.0 && raw_next >= 0.0) || (prev > 0.0 && raw_next <= 0.0) {
            self.overscroll = 0.0;
            self.start_pos = 0.0;
            self.start_vel = 0.0;
            self.elapsed_s = 0.0;
            if is_phased_drag {
                self.phase = AxisPhase::Dragging;
                self.record_drag_velocity(-prev, dt_ms);
            } else {
                self.phase = AxisPhase::Idle;
                self.vel = 0.0;
            }
            (true, raw_next)
        } else {
            let next_vis = rubber_band_forward(raw_next, self.viewport);
            let vis_delta = next_vis - prev;
            let changed = vis_delta.abs() > 1e-4;
            self.overscroll = next_vis;
            self.start_pos = next_vis;
            self.start_vel = 0.0;
            self.elapsed_s = 0.0;
            if is_phased_drag {
                self.phase = AxisPhase::Dragging;
                self.record_drag_velocity(vis_delta, dt_ms);
            } else if self.phase == AxisPhase::RubberBand {
                self.vel = 0.0;
            }
            (changed, 0.0)
        }
    }

    /// Feeds unconsumed residual `rem` into local rubber-band stretch when permitted,
    /// updating drag velocity from the damped visual displacement so pre-boundary velocity
    /// never launches the viewport outward on release.
    pub(crate) fn apply_rubber_band_drag(&mut self, rem: f32, dt_ms: u64) -> bool {
        if !self.bounce_enabled || rem.abs() <= 1e-5 {
            return false;
        }
        let prev = self.overscroll;
        let raw = rubber_band_inverse(prev, self.viewport);
        let next_vis = rubber_band_forward(raw + rem, self.viewport);
        let vis_delta = next_vis - prev;
        let changed = vis_delta.abs() > 1e-4;
        self.overscroll = next_vis;
        self.start_pos = next_vis;
        self.start_vel = 0.0;
        self.elapsed_s = 0.0;
        self.phase = AxisPhase::Dragging;
        self.record_drag_velocity(vis_delta, dt_ms);
        changed
    }

    /// Accumulates a discrete wheel step into smooth easing (`SmoothWheel`).
    pub(crate) fn accumulate_smooth_wheel(&mut self, cur_pos: f32, delta: f32) -> bool {
        let base_target = if self.phase == AxisPhase::SmoothWheel {
            self.target
        } else {
            self.pos = cur_pos.clamp(0.0, self.max);
            self.pos
        };
        let next_target = (base_target + delta).clamp(0.0, self.max);
        let changed = (next_target - self.pos).abs() > SMOOTH_WHEEL_EPS_PX
            || (next_target - base_target).abs() > 1e-4;
        self.target = next_target;
        self.overscroll = 0.0;
        self.vel = 0.0;
        if (self.target - self.pos).abs() > SMOOTH_WHEEL_EPS_PX {
            self.phase = AxisPhase::SmoothWheel;
        } else {
            self.pos = self.target;
            self.phase = AxisPhase::Idle;
        }
        changed
    }

    /// Transitions a `Dragging` axis on gesture end/cancel into `RubberBand`, `Momentum`, or `Idle`.
    pub(crate) fn finish_drag(
        &mut self,
        cancelled: bool,
        allow_synthetic_momentum: bool,
        omega: f32,
        paused_ms: u64,
    ) {
        if self.phase != AxisPhase::Dragging && self.overscroll.abs() <= 1e-4 {
            return;
        }
        if paused_ms > VELOCITY_PAUSE_RESET_MS {
            self.vel = 0.0;
        }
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
            return;
        }
        if !cancelled
            && allow_synthetic_momentum
            && self.vel.abs() >= MIN_FLING_VELOCITY_PX_S
            && self.max > 0.0
        {
            self.start_pos = self.pos.clamp(0.0, self.max);
            self.start_vel = self.vel.clamp(-MAX_VELOCITY_PX_S, MAX_VELOCITY_PX_S);
            self.elapsed_s = 0.0;
            self.phase = AxisPhase::Momentum;
        } else {
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
        }
    }

    /// Starts free-flight momentum explicitly (used for boundary chaining and direct tests).
    pub(crate) fn start_momentum(&mut self, pos: f32, vel: f32) {
        if vel.abs() < MIN_FLING_VELOCITY_PX_S || self.max <= 0.0 {
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
            return;
        }
        self.pos = pos.clamp(0.0, self.max);
        self.start_pos = self.pos;
        self.start_vel = vel.clamp(-MAX_VELOCITY_PX_S, MAX_VELOCITY_PX_S);
        self.vel = self.start_vel;
        self.elapsed_s = 0.0;
        self.overscroll = 0.0;
        self.phase = AxisPhase::Momentum;
    }

    fn step_rubber_band(&mut self, dt_s: f32, omega: f32) -> bool {
        let prev = self.overscroll;
        self.elapsed_s += dt_s;
        let t = f64::from(self.elapsed_s);
        let w = f64::from(omega);
        let e0 = f64::from(self.start_pos);
        let v0 = f64::from(self.start_vel);
        let decay = (-w * t).exp();
        let coeff = v0 + w * e0;
        let mut e = decay * (e0 + coeff * t);
        let mut v = decay * (v0 - w * coeff * t);
        if e0 != 0.0 && e * e0 < 0.0 {
            e = 0.0;
            v = 0.0;
        }
        if e.abs() < f64::from(SPRING_POS_EPS_PX) && v.abs() < f64::from(SPRING_VEL_EPS_PX_S) {
            self.overscroll = 0.0;
            self.vel = 0.0;
            self.phase = AxisPhase::Idle;
        } else {
            self.overscroll = e as f32;
            self.vel = v as f32;
        }
        (self.overscroll - prev).abs() > 1e-4 || self.phase == AxisPhase::Idle
    }

    /// Advances this axis by `dt_s`. Returns `(visual_changed, clamped_changed, chain_residual)`.
    pub(crate) fn step(
        &mut self,
        dt_s: f32,
        profile: ScrollPhysicsProfile,
        can_chain_ancestor: bool,
    ) -> (bool, bool, Option<(f32, f32)>) {
        if dt_s <= 0.0 || !dt_s.is_finite() {
            return (false, false, None);
        }
        match self.phase {
            AxisPhase::Idle | AxisPhase::Dragging => (false, false, None),
            AxisPhase::SmoothWheel => {
                let prev = self.pos;
                let tau = f64::from(profile.wheel_smooth_tau());
                let alpha = 1.0 - (-f64::from(dt_s) / tau).exp();
                let next = (f64::from(self.pos)
                    + (f64::from(self.target) - f64::from(self.pos)) * alpha)
                    as f32;
                if (self.target - next).abs() < SMOOTH_WHEEL_EPS_PX {
                    self.pos = self.target.clamp(0.0, self.max);
                    self.vel = 0.0;
                    self.phase = AxisPhase::Idle;
                } else {
                    self.pos = next.clamp(0.0, self.max);
                }
                let changed = (self.pos - prev).abs() > 1e-4;
                (changed || self.phase == AxisPhase::Idle, changed, None)
            }
            AxisPhase::Momentum => {
                let prev_pos = self.pos;
                let prev_ov = self.overscroll;
                self.elapsed_s += dt_s;
                let k = 1000.0 * f64::from(profile.deceleration_per_ms()).ln();
                let t = f64::from(self.elapsed_s);
                let v0 = f64::from(self.start_vel);
                let x0 = f64::from(self.start_pos);
                let cur_v = v0 * (k * t).exp();
                let cur_x = x0 + (v0 / k) * (k * t).exp_m1();

                if cur_x < 0.0 || cur_x > f64::from(self.max) {
                    let bound = if cur_x < 0.0 { 0.0 } else { f64::from(self.max) };
                    let q = if v0.abs() > 1e-6 {
                        1.0 + k * (bound - x0) / v0
                    } else {
                        0.0
                    };
                    let t_hit = if q > 0.0 {
                        (q.ln() / k).clamp(0.0, t)
                    } else {
                        t
                    };
                    let v_hit = (v0 * (k * t_hit).exp()) as f32;
                    let t_rem = (t - t_hit).max(0.0) as f32;
                    self.pos = bound as f32;

                    if self.overscroll_behavior == OverscrollBehavior::Auto
                        && can_chain_ancestor
                        && v_hit.abs() >= MIN_FLING_VELOCITY_PX_S
                    {
                        self.vel = 0.0;
                        self.overscroll = 0.0;
                        self.phase = AxisPhase::Idle;
                        let clamped_changed = (self.pos - prev_pos).abs() > 1e-4;
                        return (true, clamped_changed, Some((v_hit, t_rem)));
                    }

                    let impact_v = IMPACT_VEL_DAMPING * v_hit;
                    if self.bounce_enabled && impact_v.abs() >= SPRING_VEL_EPS_PX_S {
                        self.start_pos = 0.0;
                        self.start_vel = impact_v;
                        self.elapsed_s = 0.0;
                        self.phase = AxisPhase::RubberBand;
                        let _ = self.step_rubber_band(t_rem, profile.spring_omega());
                    } else {
                        self.vel = 0.0;
                        self.overscroll = 0.0;
                        self.phase = AxisPhase::Idle;
                    }
                } else {
                    self.pos = (cur_x as f32).clamp(0.0, self.max);
                    self.vel = cur_v as f32;
                    if self.vel.abs() < VELOCITY_STOP_EPS_PX_S {
                        self.vel = 0.0;
                        self.phase = AxisPhase::Idle;
                    }
                }
                let clamped_changed = (self.pos - prev_pos).abs() > 1e-4;
                let visual_changed = clamped_changed
                    || (self.overscroll - prev_ov).abs() > 1e-4
                    || self.phase == AxisPhase::Idle;
                (visual_changed, clamped_changed, None)
            }
            AxisPhase::RubberBand => {
                let changed = self.step_rubber_band(dt_s, profile.spring_omega());
                (changed, false, None)
            }
        }
    }
}
