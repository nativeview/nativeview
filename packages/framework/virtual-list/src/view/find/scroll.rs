//! Smooth/instant find-match scrolling honoring sticky-header clearance and `reduced_motion`.

use nativeview_reactive::untrack;
use nativeview_view::FrameLoop;

use crate::anchor::UserScrollState;
use crate::find::VirtualFindMatch;
use crate::layout::ScrollAlign;

use super::controller::VirtualFindController;

/// Smooth-scroll animation duration in seconds when reduced motion is off.
const SMOOTH_SCROLL_DURATION_SECS: f32 = 0.18;
/// Maximum initial smooth-scroll distance in viewport multiples; farther jumps teleport to this
/// distance before gliding smoothly into place so huge lists do not thrash recycled slots.
const MAX_SMOOTH_GLIDE_VIEWPORTS: f64 = 2.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct SmoothScrollAnim {
    pub target_item: usize,
    pub align: ScrollAlign,
    pub start_offset: f64,
    pub target_offset: f64,
    pub elapsed_secs: f32,
}

impl VirtualFindController {
    pub(super) fn scroll_to_match(self, matched: &VirtualFindMatch) {
        let Ok(opts) = self.signals.query.try_with_untracked(|q| q.options) else {
            return;
        };
        let list = self.list();
        let Ok(item_count) = untrack(|| list.item_count().try_read()) else {
            return;
        };
        if matched.item_index >= item_count {
            return;
        }
        let reduced = self.is_reduced_motion();
        if reduced || !opts.smooth_scroll {
            self.cancel_smooth_scroll();
            list.scroll_to_index(matched.item_index, opts.scroll_align);
            return;
        }

        // Cancel any in-flight momentum fling before starting an explicit smooth find jump so
        // `step_smooth_scroll` does not immediately abort on the first animation frame.
        if list.user_scroll_state() != UserScrollState::Idle {
            list.set_user_scroll_state(UserScrollState::Idle);
        }

        let vp = f64::from(untrack(|| list.viewport_main().try_read()).unwrap_or(0.0));
        let current = untrack(|| list.scroll_offset().try_read()).unwrap_or(0.0);
        let Some(target) =
            list.scroll_target_for_index_with_clearance(matched.item_index, opts.scroll_align)
        else {
            self.cancel_smooth_scroll();
            list.scroll_to_index(matched.item_index, opts.scroll_align);
            return;
        };
        if !vp.is_finite() || vp <= 0.0 || !target.is_finite() || (target - current).abs() < 1.0 {
            self.cancel_smooth_scroll();
            list.scroll_to_index(matched.item_index, opts.scroll_align);
            return;
        }

        // Clamp very large jumps to glide smoothly across at most `MAX_SMOOTH_GLIDE_VIEWPORTS`
        // so jumping from row 0 -> row 80,000 never thrashes intermediate recycled slots.
        let max_glide = vp * MAX_SMOOTH_GLIDE_VIEWPORTS;
        let delta = target - current;
        let start_offset = if delta.abs() > max_glide {
            (target - delta.signum() * max_glide).max(0.0)
        } else {
            current
        };

        let started = self
            .state
            .try_write(|st| {
                st.smooth_anim = Some(SmoothScrollAnim {
                    target_item: matched.item_index,
                    align: opts.scroll_align,
                    start_offset,
                    target_offset: target,
                    elapsed_secs: 0.0,
                });
                st.smooth_loop.as_ref().is_some_and(FrameLoop::start)
            })
            .unwrap_or(false);
        if started {
            let _ = self.signals.is_smooth_scrolling.try_set(true);
            if (start_offset - current).abs() >= 1.0 {
                list.scroll_to_offset(start_offset);
            }
        } else {
            self.cancel_smooth_scroll();
            list.scroll_to_index(matched.item_index, opts.scroll_align);
        }
    }

    pub(super) fn step_smooth_scroll(self, dt_secs: f32) -> bool {
        let list = self.list();
        // Yield immediately if the user grabbed or scrolled the list manually.
        if list.user_scroll_state() != UserScrollState::Idle {
            self.cancel_smooth_scroll();
            return false;
        }
        if self.is_reduced_motion() {
            self.finish_smooth_scroll_immediately();
            return false;
        }
        let Ok(step_result) = self.state.try_write(|st| {
            let mut anim = st.smooth_anim?;
            let dt = if dt_secs.is_finite() && dt_secs >= 0.0 {
                dt_secs
            } else {
                0.0
            };
            anim.elapsed_secs += dt;
            let progress = (anim.elapsed_secs / SMOOTH_SCROLL_DURATION_SECS).clamp(0.0, 1.0);
            if progress >= 1.0 {
                st.smooth_anim = None;
                Some(Err((anim.target_item, anim.align)))
            } else {
                let eased = 1.0 - (1.0 - progress).powi(3);
                let next_offset =
                    anim.start_offset + (anim.target_offset - anim.start_offset) * f64::from(eased);
                st.smooth_anim = Some(anim);
                Some(Ok(next_offset))
            }
        }) else {
            return false;
        };
        match step_result {
            Some(Ok(offset)) => {
                list.scroll_to_offset(offset);
                true
            }
            Some(Err((item, align))) => {
                let _ = self.signals.is_smooth_scrolling.try_set(false);
                list.scroll_to_index(item, align);
                false
            }
            None => {
                let _ = self.signals.is_smooth_scrolling.try_set(false);
                false
            }
        }
    }

    pub(super) fn finish_smooth_scroll_immediately(self) {
        let pending = self
            .state
            .try_write(|st| {
                if let Some(ref lp) = st.smooth_loop {
                    lp.stop();
                }
                st.smooth_anim.take()
            })
            .ok()
            .flatten();
        let _ = self.signals.is_smooth_scrolling.try_set(false);
        if let Some(anim) = pending {
            self.list().scroll_to_index(anim.target_item, anim.align);
        }
    }

    pub(super) fn cancel_smooth_scroll(self) {
        let _ = self.state.try_write(|st| {
            st.smooth_anim = None;
            if let Some(ref lp) = st.smooth_loop {
                lp.stop();
            }
        });
        if self
            .signals
            .is_smooth_scrolling
            .try_with_untracked(|&v| v)
            .unwrap_or(false)
        {
            let _ = self.signals.is_smooth_scrolling.try_set(false);
        }
    }
}
