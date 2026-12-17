//! Filter-list channel ([`FilterAnim`]): a node's `filter` or `backdrop-filter` list animated
//! with [`FilterList::interpolate`] (Filter Effects §14.1: pairwise, padding with initial values).
//!
//! Like corners, a list does not decompose into independent spring axes, so the channel animates
//! a scalar progress `0 -> 1` between two lists. Lists that do not interpolate (mismatched
//! function kinds) do not animate: the new list applies at once, like a browser without
//! `transition-behavior: allow-discrete`. A retarget mid-flight starts from the presented list; a
//! spring progress may overshoot, which extrapolates every value and lowering clamps it.

use nativeview_tables::filter::FilterList;

use crate::spring::MotionPreference;
use crate::table::TransitionSpec;

use super::channel::ScalarAnim;

/// One in-flight filter-list transition.
#[derive(Debug, Clone, Copy)]
pub struct FilterAnim {
    from: FilterList,
    to: FilterList,
    progress: ScalarAnim,
}

impl FilterAnim {
    /// Starts a transition from `current` toward `target` under `spec`; `None` when nothing
    /// animates (equal lists, lists that do not interpolate, reduced-motion snap, zero-length
    /// transition).
    pub fn start(current: FilterList, target: FilterList, spec: &TransitionSpec, pref: MotionPreference) -> Option<Self> {
        if current == target || !current.interpolates_with(&target) {
            return None;
        }
        let progress = ScalarAnim::start_or_retarget(None, 0.0, 1.0, spec, pref)?;
        Some(Self { from: current, to: target, progress })
    }

    /// The list to present this frame.
    #[inline]
    pub fn current(&self) -> FilterList {
        self.from.interpolate(&self.to, self.progress.current()).unwrap_or(self.to)
    }

    /// The list this transition ends at.
    #[inline]
    pub fn target(&self) -> FilterList {
        self.to
    }

    /// The animated progress (`0` at the start list, `1` at the target).
    #[inline]
    pub fn progress(&self) -> &ScalarAnim {
        &self.progress
    }

    /// Advances by `dt_s`; returns `(settled, presented_value_changed)`.
    #[inline]
    pub fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        self.progress.step(dt_s, pref)
    }

    /// See [`ScalarAnim::clear_just_started`].
    #[inline]
    pub fn clear_just_started(&mut self) {
        self.progress.clear_just_started();
    }
}
