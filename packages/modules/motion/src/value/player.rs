//! [`ActiveAnimation`]: a [`MotionAnimation`] resolved against its start state, evaluated in
//! closed form at any elapsed time.
//!
//! Starting an animation runs one resolve pass that records, for every node, the exact value and
//! velocity it starts from, its duration, and the state it ends in. Every node starts from
//! exactly one state (a repeat replays its inner node from the repeat's own start), so
//! [`ActiveAnimation::eval_at`] is a walk from the root to one leaf evaluated analytically
//! ([`SpringState::eval_at`], [`DecayState::eval_at_clamped`], or an easing curve).
//! [`ActiveAnimation::step`] only advances the elapsed time and calls `eval_at`, so frame-stepped
//! playback and random access (Web `animation.currentTime` interruption) agree exactly.

use nativeview_physics::{DecayState, EasingCurve, SpringState};

use super::modifiers::{AnimationNode, MotionAnimation, Repeat, MAX_ANIMATION_NODES};
use crate::spring::MotionPreference;

/// Half-width of the central difference used for eased-timing velocities.
const EASING_DIFF_H: f32 = 1e-3;

/// Resolved timing of one [`AnimationNode`] within an [`ActiveAnimation`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResolvedSpan {
    /// Value the node starts from.
    pub start: f32,
    /// Velocity the node starts with (a spring's launch velocity).
    pub start_velocity: f32,
    /// Duration in seconds (`f32::INFINITY` for an infinite repeat).
    pub duration_s: f32,
    /// Value the node ends at (meaningless when `duration_s` is infinite).
    pub end: f32,
    /// Velocity the node ends with.
    pub end_velocity: f32,
}

/// A started [`MotionAnimation`]: exact `(value, velocity)` at any elapsed time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveAnimation {
    animation: MotionAnimation,
    spans: [ResolvedSpan; MAX_ANIMATION_NODES],
    reduced: bool,
    deferred: bool,
    start: (f32, f32),
    elapsed_s: f32,
    value: f32,
    velocity: f32,
}

impl ActiveAnimation {
    pub(super) fn new(
        animation: MotionAnimation,
        value: f32,
        velocity: f32,
        preference: MotionPreference,
    ) -> Self {
        let value = if value.is_finite() { value } else { 0.0 };
        let velocity = if velocity.is_finite() { velocity } else { 0.0 };
        let mut this = Self {
            animation,
            spans: [ResolvedSpan::default(); MAX_ANIMATION_NODES],
            reduced: preference.is_reduced(),
            deferred: false,
            start: (value, velocity),
            elapsed_s: 0.0,
            value,
            velocity,
        };
        this.resolve(animation.root(), value, velocity);
        (this.value, this.velocity) = this.eval_at(0.0);
        this
    }

    // A follower usually gets replaced on the next sample. Its first frame needs only
    // the closed-form solution, not a root search for the eventual settle time.
    pub(super) fn follower(target: f32, spec: nativeview_physics::SpringSpec, value: f32, velocity: f32, preference: MotionPreference) -> Self {
        let target = if target.is_finite() { target } else { 0.0 };
        let animation = super::with_spring(target, spec);
        if !value.is_finite() || !velocity.is_finite() || preference.is_reduced()
            || SpringState::with_velocity(value, velocity, target).is_settled(&spec)
        {
            return animation.start(value, velocity, preference);
        }
        let mut spans = [ResolvedSpan::default(); MAX_ANIMATION_NODES];
        spans[0] = ResolvedSpan { start: value, start_velocity: velocity, end: target, ..Default::default() };
        Self { animation, spans, reduced: false, deferred: true, start: (value, velocity), elapsed_s: 0.0, value, velocity }
    }

    #[cfg(test)]
    pub(super) fn pending_settle(&self) -> bool {
        self.deferred
    }

    /// The animation description.
    #[inline]
    pub const fn animation(&self) -> &MotionAnimation {
        &self.animation
    }

    /// Resolved timing of node `idx` (see [`MotionAnimation::nodes`]).
    #[inline]
    pub fn span(&self, idx: u8) -> ResolvedSpan {
        let mut span = self.spans[usize::from(idx)];
        if self.deferred && let AnimationNode::Spring { spec, .. } = self.animation.nodes()[usize::from(idx)] {
            span.duration_s = SpringState::with_velocity(span.start, span.start_velocity, span.end).settle_duration_s(&spec);
        }
        span
    }

    /// Total duration in seconds (`f32::INFINITY` for an infinite repeat).
    #[inline]
    pub fn duration_s(&self) -> f32 {
        self.span(self.animation.root()).duration_s
    }

    /// Seconds played so far.
    #[inline]
    pub const fn elapsed_s(&self) -> f32 {
        self.elapsed_s
    }

    /// Overshoot past [`Self::duration_s`] in seconds (`>= 0.0`), used to carry leftover frame
    /// time across multi-part `Timeline` seams within the same tick.
    #[inline]
    pub(super) fn overshoot_s(&self) -> f32 {
        let d = self.duration_s();
        if d.is_finite() {
            (self.elapsed_s - d).max(0.0)
        } else {
            0.0
        }
    }

    /// Value at [`Self::elapsed_s`].
    #[inline]
    pub const fn value(&self) -> f32 {
        self.value
    }

    /// Velocity (units/s) at [`Self::elapsed_s`].
    #[inline]
    pub const fn velocity(&self) -> f32 {
        self.velocity
    }

    /// Whether the animation was resolved for `prefers-reduced-motion`.
    #[inline]
    pub const fn is_reduced(&self) -> bool {
        self.reduced
    }

    /// Whether the elapsed time reached the (finite) duration.
    #[inline]
    pub fn is_finished(&self) -> bool {
        self.elapsed_s >= self.duration_s()
    }

    /// Value the animation comes to rest at, or `None` for an infinite repeat.
    #[inline]
    pub fn final_value(&self) -> Option<f32> {
        let root = self.span(self.animation.root());
        root.duration_s.is_finite().then_some(root.end)
    }

    /// Exact `(value, velocity)` at `t_s` seconds after the start, without mutating `self`.
    /// Negative or NaN times evaluate the start; times past the duration evaluate the end.
    pub fn eval_at(&self, t_s: f32) -> (f32, f32) {
        let t = if t_s.is_nan() { 0.0 } else { t_s.max(0.0) };
        self.eval_node(self.animation.root(), t)
    }

    /// Sets the elapsed time to `t_s` (e.g. a WAAPI `currentTime`) and evaluates it; returns
    /// whether the animation finished.
    #[inline]
    pub fn seek(&mut self, t_s: f32) -> bool {
        if t_s.is_finite() {
            self.elapsed_s = t_s.max(0.0);
        }
        (self.value, self.velocity) = self.eval_at(self.elapsed_s);
        self.is_finished()
    }

    /// Advances by `dt_s` seconds under `preference` and returns whether the animation finished.
    ///
    /// Switching to [`MotionPreference::Reduce`] mid-flight re-resolves the animation from its
    /// original start with reduced timing (instant nodes take no time) at the same elapsed time.
    pub fn step(&mut self, dt_s: f32, preference: MotionPreference) -> bool {
        if self.deferred {
            // A long pause may exceed the physics settle cap. Resolve before seeking.
            if !preference.is_reduced() && (self.elapsed_s == 0.0 || dt_s <= 0.0)
                && dt_s.is_finite() && dt_s < 1.0
                && let AnimationNode::Spring { spec, target, .. } = self.animation.nodes()[0]
            {
                self.elapsed_s += dt_s.max(0.0);
                let state = SpringState::with_velocity(self.start.0, self.start.1, target);
                (self.value, self.velocity) = state.eval_at(&spec, self.elapsed_s);
                if self.value == target && self.velocity == 0.0 {
                    self.spans[0] = self.span(0);
                    self.deferred = false;
                    return true;
                }
                return false;
            }
            self.spans[0] = self.span(0);
            self.deferred = false;
        }
        if preference.is_reduced() != self.reduced {
            self.reduced = preference.is_reduced();
            self.resolve(self.animation.root(), self.start.0, self.start.1);
        }
        let dt = if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 };
        let next = self.elapsed_s + dt;
        self.seek(if next.is_finite() { next } else { f32::MAX })
    }

    /// `(value, velocity)` of node `idx` at local time `t` (`t >= 0`).
    pub fn eval_node(&self, idx: u8, t: f32) -> (f32, f32) {
        let span = self.span(idx);
        if t >= span.duration_s {
            return (span.end, span.end_velocity);
        }
        match self.animation.nodes()[usize::from(idx)] {
            // Leaves head to the resolved (sanitized) `span.end`, never the raw authored target.
            AnimationNode::Spring { spec, .. } => {
                SpringState::with_velocity(span.start, span.start_velocity, span.end).eval_at(&spec, t)
            }
            AnimationNode::Timing { easing, .. } => timing_at(span.start, span.end, span.duration_s, easing, t),
            AnimationNode::Decay { spec, min, max, .. } => {
                DecayState::new(span.start, span.start_velocity).eval_at_clamped(&spec, t, min, max)
            }
            AnimationNode::Hold { .. } => (span.start, 0.0),
            AnimationNode::Then { first, second } => {
                let d1 = self.span(first).duration_s;
                if t < d1 {
                    self.eval_node(first, t)
                } else {
                    self.eval_node(second, t - d1)
                }
            }
            AnimationNode::Repeat { inner, repeat, reverse } => {
                let d = self.span(inner).duration_s;
                if !d.is_finite() {
                    return self.eval_node(inner, t);
                }
                let mut k = (t / d).floor();
                if let Repeat::Finite(n) = repeat {
                    k = k.min(n.saturating_sub(1) as f32);
                }
                let local = (t - k * d).clamp(0.0, d);
                if reverse && k % 2.0 == 1.0 {
                    let (v, vel) = self.eval_node(inner, d - local);
                    (v, -vel)
                } else {
                    self.eval_node(inner, local)
                }
            }
            AnimationNode::Clamp { min, max, inner } => {
                clamp_state(self.eval_node(inner, t), min, max)
            }
        }
    }

    /// `(value, velocity)` node `idx` presents at its start: [`Self::eval_node`] at `0` for a
    /// node that takes time, otherwise its start state through any enclosing clamps.
    fn eval_start(&self, idx: u8) -> (f32, f32) {
        let span = self.span(idx);
        if span.duration_s > 0.0 {
            return self.eval_node(idx, 0.0);
        }
        match self.animation.nodes()[usize::from(idx)] {
            AnimationNode::Clamp { min, max, inner } => clamp_state(self.eval_start(inner), min, max),
            AnimationNode::Then { first: inner, .. } | AnimationNode::Repeat { inner, .. } => self.eval_start(inner),
            _ => (span.start, 0.0),
        }
    }

    /// Records every node's span starting at `(start, start_velocity)`; returns the node's span.
    fn resolve(&mut self, idx: u8, start: f32, start_velocity: f32) -> ResolvedSpan {
        let instant = self.reduced && self.animation.is_instant_when_reduced(idx);
        let mut span = ResolvedSpan {
            start,
            start_velocity,
            duration_s: 0.0,
            end: start,
            end_velocity: start_velocity,
        };
        match self.animation.nodes()[usize::from(idx)] {
            AnimationNode::Spring { target, spec, velocity, has_velocity } => {
                if has_velocity {
                    span.start_velocity = velocity;
                }
                let state = SpringState::with_velocity(start, span.start_velocity, target);
                span.duration_s = if instant { 0.0 } else { state.settle_duration_s(&spec) };
                // `eval_at` snaps to the (sanitized) target once settled; a spring still moving at
                // the 10 s settle cap jumps there at the end, like its WAAPI stops.
                span.end = if target.is_finite() { target } else { 0.0 };
                span.end_velocity = 0.0;
            }
            AnimationNode::Timing { target, duration_s, easing } => {
                let d = if instant || !duration_s.is_finite() { 0.0 } else { duration_s.max(0.0) };
                span.duration_s = d;
                span.end = if target.is_finite() { target } else { start };
                span.end_velocity =
                    if d > 0.0 { timing_velocity(start, span.end, d, easing, 1.0) } else { 0.0 };
            }
            AnimationNode::Decay { spec, velocity, min, max } => {
                span.start_velocity = if velocity.is_finite() { velocity } else { 0.0 };
                let (t_stop, rest) =
                    DecayState::new(start, span.start_velocity).clamped_settle(&spec, min, max);
                span.duration_s = if instant { 0.0 } else { t_stop };
                span.end = rest;
                span.end_velocity = 0.0;
            }
            AnimationNode::Hold { duration_s } => {
                let d = if instant || !duration_s.is_finite() { 0.0 } else { duration_s.max(0.0) };
                span.duration_s = d;
                if d > 0.0 {
                    span.end_velocity = 0.0;
                }
            }
            AnimationNode::Then { first, second } => {
                let a = self.resolve(first, start, start_velocity);
                let b = self.resolve(second, a.end, a.end_velocity);
                span.duration_s = a.duration_s + b.duration_s;
                (span.end, span.end_velocity) = (b.end, b.end_velocity);
            }
            AnimationNode::Repeat { inner, repeat, reverse } => {
                let body = self.resolve(inner, start, start_velocity);
                // An instant body (reduced motion) keeps its iteration count, so an alternating
                // repeat still rests where its last iteration ends.
                let (duration_s, last) = match repeat {
                    Repeat::Finite(0) => (0.0, None),
                    Repeat::Finite(n) => (body.duration_s * n as f32, Some(n - 1)),
                    Repeat::Infinite if body.duration_s <= 0.0 => (0.0, Some(0)),
                    Repeat::Infinite => (f32::INFINITY, Some(0)),
                };
                span.duration_s = duration_s;
                match last {
                    None => span.end_velocity = 0.0,
                    Some(k) if reverse && k % 2 == 1 => {
                        // A reversed iteration ends where the body starts playing (clamped and
                        // with its launch slope), moving backwards.
                        let (v, vel) = self.eval_start(inner);
                        (span.end, span.end_velocity) = (v, -vel);
                    }
                    Some(_) => (span.end, span.end_velocity) = (body.end, body.end_velocity),
                }
            }
            AnimationNode::Clamp { min, max, inner } => {
                let body = self.resolve(inner, start, start_velocity);
                span.duration_s = body.duration_s;
                (span.end, span.end_velocity) = clamp_state((body.end, body.end_velocity), min, max);
            }
        }
        self.spans[usize::from(idx)] = span;
        span
    }
}

/// `(value, velocity)` of an eased timing from `from` to `to` over `duration_s` at `t`.
#[inline]
pub(crate) fn timing_at(from: f32, to: f32, duration_s: f32, easing: EasingCurve, t: f32) -> (f32, f32) {
    if duration_s <= 0.0 || t >= duration_s {
        return (to, 0.0);
    }
    let p = (t / duration_s).clamp(0.0, 1.0);
    let e = easing.evaluate(p);
    (from + (to - from) * e, timing_velocity(from, to, duration_s, easing, p))
}

/// Velocity of an eased timing at progress `p` (central difference of the easing curve).
#[inline]
fn timing_velocity(from: f32, to: f32, duration_s: f32, easing: EasingCurve, p: f32) -> f32 {
    let lo = (p - EASING_DIFF_H).max(0.0);
    let hi = (p + EASING_DIFF_H).min(1.0);
    let slope = (easing.evaluate(hi) - easing.evaluate(lo)) / (hi - lo);
    let v = (to - from) * slope / duration_s;
    if v.is_finite() { v } else { 0.0 }
}

/// `(value, velocity)` clamped to `min..=max`; a clamped value stops (`velocity` `0.0`).
#[inline]
pub fn clamp_state((value, velocity): (f32, f32), min: f32, max: f32) -> (f32, f32) {
    if value < min {
        (min, 0.0)
    } else if value > max {
        (max, 0.0)
    } else {
        (value, velocity)
    }
}
