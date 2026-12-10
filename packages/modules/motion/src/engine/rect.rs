//! 4-axis `(x, y, width, height)` layout-rect channel set ([`RectChannels`]) for anchored
//! geometry glides, shared by `DeclarativeMotionTickHook` and the Skia `MotionDriver`.

use crate::spring::MotionPreference;
use crate::table::{TransitionProperty, TransitionSpec};

use super::channel::{ChannelValue, ScalarAnim};

/// Resolves the per-axis specs for [`RectChannels::retarget`].
#[inline]
pub fn rect_axis_specs(
    resolve: impl Fn(TransitionProperty) -> Option<TransitionSpec>,
) -> [Option<TransitionSpec>; 4] {
    let inset = resolve(TransitionProperty::Inset);
    [inset, inset, resolve(TransitionProperty::Width), resolve(TransitionProperty::Height)]
}

/// Whether any `[x, y, width, height]` axis differs beyond the scalar channel tolerance.
#[inline]
pub fn rect_axes_differ(a: [f32; 4], b: [f32; 4]) -> bool {
    a.into_iter().zip(b).any(|(x, y)| f32::differs(x, y))
}

/// Independent velocity-preserving animations of a layout rect's `[x, y, width, height]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RectChannels {
    /// Per-axis animation, `None` when the axis rests at its target.
    pub axes: [Option<ScalarAnim>; 4],
}

impl RectChannels {
    /// Whether any axis is animating.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.axes.iter().any(Option::is_some)
    }

    /// Stops every axis.
    #[inline]
    pub fn clear(&mut self) {
        self.axes = [None; 4];
    }

    /// `target` with animating axes replaced by their presented value (`width`/`height >= 0`).
    #[inline]
    pub fn current(&self, target: [f32; 4]) -> [f32; 4] {
        core::array::from_fn(|i| {
            let v = self.axes[i].map_or(target[i], |a| a.current());
            if i >= 2 { v.max(0.0) } else { v }
        })
    }

    /// Retargets axes whose target moved from `prev` to `next`, starting from the presented
    /// `current(prev)`; in-flight springs keep their velocity. Axes losing their spec (or
    /// snapping under reduced motion) stop. Returns whether any axis started, retargeted, or
    /// stopped.
    pub fn retarget(
        &mut self,
        prev: [f32; 4],
        next: [f32; 4],
        specs: &[Option<TransitionSpec>; 4],
        pref: MotionPreference,
    ) -> bool {
        let cur = self.current(prev);
        let mut changed = false;
        for axis in 0..4 {
            let spec = specs[axis];
            if f32::differs(prev[axis], next[axis]) {
                let was_active = self.axes[axis].is_some();
                self.axes[axis] = spec.and_then(|s| {
                    ScalarAnim::start_or_retarget(self.axes[axis], cur[axis], next[axis], &s, pref)
                });
                changed |= was_active || self.axes[axis].is_some();
            } else if self.axes[axis].is_some()
                && spec.is_none_or(|s| pref.is_reduced() && s.reduced_motion_instant)
            {
                self.axes[axis] = None;
                changed = true;
            }
        }
        changed
    }

    /// Stops axes whose spec disappeared; returns whether any stopped.
    pub fn cancel_unspecified(&mut self, specs: &[Option<TransitionSpec>; 4]) -> bool {
        let mut changed = false;
        for (axis, spec) in self.axes.iter_mut().zip(specs) {
            if axis.is_some() && spec.is_none() {
                *axis = None;
                changed = true;
            }
        }
        changed
    }

    /// Shifts in-flight axes by `next - prev` (scroll-only anchor moves) without restarting
    /// them; returns whether any axis shifted.
    pub fn shift(&mut self, prev: [f32; 4], next: [f32; 4]) -> bool {
        let mut shifted = false;
        for (axis, anim) in self.axes.iter_mut().enumerate() {
            let d = next[axis] - prev[axis];
            if let Some(a) = anim
                && d.is_finite()
                && d != 0.0
            {
                a.shift_by(d);
                shifted = true;
            }
        }
        shifted
    }

    /// Advances every axis by `dt_s`; returns `(moved, any_axis_finished)`.
    pub fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        let (mut moved, mut finished) = (false, false);
        for slot in &mut self.axes {
            if let Some(a) = slot {
                let (done, m) = a.step(dt_s, pref);
                moved |= m;
                if done {
                    *slot = None;
                    finished = true;
                }
            }
        }
        (moved, finished)
    }

    /// Lets every axis advance on the next [`Self::step`].
    #[inline]
    pub fn clear_just_started(&mut self) {
        for a in self.axes.iter_mut().flatten() {
            a.clear_just_started();
        }
    }
}
