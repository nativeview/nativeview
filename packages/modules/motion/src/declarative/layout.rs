//! Post-layout anchored geometry glide/morph (`anchor-fill` / `matchedGeometryEffect` / `layoutId`)
//! for [`DeclarativeMotionTickHook`]: interpolates `(x, y, width, height)` via publish-time
//! `OVERRIDE_RECT` overrides with 0 per-frame layout, velocity-preserving spring interruption, and
//! `prefers-reduced-motion` instant snap.

use nativeview_abi::{NvLayoutRect, NV_BOX_KIND_BOX, NV_LAYOUT_FLAG_SCROLL_ONLY};
use nativeview_engine::{FrameTickHook, TickDemand};

use crate::table::{TransitionProperty, TransitionSpec};

use super::channels::ScalarAnim;
use super::source::MotionSource;
use super::DeclarativeMotionTickHook;

const RECT_SPEC_IDX: [usize; 4] = [0, 0, 1, 2]; // x->Inset, y->Inset, w->Width, h->Height

#[inline]
pub(super) fn read_rect_specs<S: MotionSource>(
    src: &S,
    id: nativeview_abi::NodeId,
) -> [Option<TransitionSpec>; 3] {
    [
        src.resolve_spec(id, TransitionProperty::Inset),
        src.resolve_spec(id, TransitionProperty::Width),
        src.resolve_spec(id, TransitionProperty::Height),
    ]
}

#[inline]
fn rect_axes(r: NvLayoutRect) -> [f32; 4] {
    [r.x, r.y, r.width, r.height]
}

#[inline]
fn rect_is_finite(r: NvLayoutRect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

#[inline]
fn rect_differs(a: NvLayoutRect, b: NvLayoutRect) -> bool {
    let xa = rect_axes(a);
    let xb = rect_axes(b);
    (0..4).any(|i| (xa[i] - xb[i]).abs() > 1e-4)
}

impl DeclarativeMotionTickHook {
    pub(super) fn mark_anchored_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_anchored_list
        {
            state.in_anchored_list = true;
            self.anchored_slots.push(idx);
        }
    }

    pub(super) fn clear_anchored_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && state.in_anchored_list
        {
            state.in_anchored_list = false;
            if let Some(pos) = self.anchored_slots.iter().position(|&s| s == idx) {
                self.anchored_slots.swap_remove(pos);
            }
        }
    }

    /// Synchronizes cached anchor eligibility and `[Inset, Width, Height]` transition specs for
    /// tracked slot `idx` during `on_commit` (0 allocs once warm).
    pub(super) fn sync_anchor_metadata<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let Some((id, was_anchored, had_rect_anim)) = self
            .slots
            .get(idx)
            .and_then(Option::as_ref)
            .map(|s| (s.id, s.is_anchored, s.has_rect_anim()))
        else {
            return;
        };
        let is_anchored = src.is_anchored(id);
        let specs = if is_anchored {
            read_rect_specs(src, id)
        } else {
            [None; 3]
        };
        let mut rect_cancelled = false;
        let mut has_active = false;
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
            state.is_anchored = is_anchored;
            state.rect_specs = specs;
            if !is_anchored && (was_anchored || had_rect_anim) {
                state.target_rect = None;
                if state.has_rect_anim() {
                    state.rect = [None; 4];
                    rect_cancelled = true;
                }
            } else if had_rect_anim {
                for axis in 0..4 {
                    if state.rect[axis].is_some() && specs[RECT_SPEC_IDX[axis]].is_none() {
                        state.rect[axis] = None;
                    }
                }
                if !state.has_rect_anim() {
                    rect_cancelled = true;
                }
            }
            has_active = state.has_active();
        }
        if is_anchored {
            self.mark_anchored_slot(idx);
        } else {
            self.clear_anchored_slot(idx);
        }
        if rect_cancelled {
            self.emit_settled(id, false, false, false, true);
            if !has_active {
                self.clear_active_slot(idx);
            }
        }
    }

    /// Observes fresh post-layout `rects`, effective laid-out `box_kinds`, and `flags`
    /// (`NV_LAYOUT_FLAG_*`), seeding newly laid-out anchored nodes and starting or retargeting
    /// 4-axis `(x, y, width, height)` animations whenever an anchored target rect changes
    /// (anchor retarget OR grid/list layout morph). Scroll-only anchor updates shift `target_rect`
    /// and any in-flight axes synchronously without launching new springs/transitions.
    pub(super) fn sync_layout_rects(
        &mut self,
        rects: &[NvLayoutRect],
        box_kinds: &[u8],
        flags: u32,
    ) -> TickDemand {
        if self.anchored_slots.is_empty() {
            return TickDemand::Idle;
        }
        let pref = self.shared.preference();
        let scroll_only = (flags & NV_LAYOUT_FLAG_SCROLL_ONLY) != 0;
        let count = self.anchored_slots.len();
        for i in 0..count {
            let idx = self.anchored_slots[i];
            let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
                continue;
            };
            let id = state.id;
            let raw_next = (idx < rects.len()
                && box_kinds.get(idx).copied() == Some(NV_BOX_KIND_BOX))
            .then(|| rects[idx])
            .filter(|&r| rect_is_finite(r));
            let Some(raw_r) = raw_next else {
                let had_rect = state.has_rect_anim();
                state.target_rect = None;
                if had_rect {
                    state.rect = [None; 4];
                    let still_active = state.has_active();
                    self.emit_settled(id, false, false, false, true);
                    if !still_active {
                        self.clear_active_slot(idx);
                    }
                }
                continue;
            };
            let next_r = NvLayoutRect {
                x: raw_r.x,
                y: raw_r.y,
                width: raw_r.width.max(0.0),
                height: raw_r.height.max(0.0),
            };
            let Some(prev_r) = state.target_rect else {
                // First observed layout rect: seed without animating from (0, 0, 0, 0).
                state.target_rect = Some(next_r);
                continue;
            };
            if !rect_differs(prev_r, next_r) {
                continue;
            }

            if scroll_only {
                let prev_a = rect_axes(prev_r);
                let next_a = rect_axes(next_r);
                state.target_rect = Some(next_r);
                let mut shifted_active = false;
                for axis in 0..4 {
                    if let Some(anim) = state.rect[axis].as_mut() {
                        let d = next_a[axis] - prev_a[axis];
                        if d.is_finite() && d != 0.0 {
                            anim.shift_by(d);
                            shifted_active = true;
                        }
                    }
                }
                if shifted_active {
                    self.publish_dirty = true;
                }
                continue;
            }

            let cur_r = state.current_rect().unwrap_or(prev_r);
            let had_rect = state.has_rect_anim();
            let specs = state.rect_specs;
            state.target_rect = Some(next_r);

            let prev_a = rect_axes(prev_r);
            let cur_a = rect_axes(cur_r);
            let next_a = rect_axes(next_r);
            let mut started_or_changed = false;
            for axis in 0..4 {
                let spec = specs[RECT_SPEC_IDX[axis]];
                let axis_changed = (prev_a[axis] - next_a[axis]).abs() > 1e-4;
                if axis_changed {
                    state.rect[axis] = spec.and_then(|s| {
                        ScalarAnim::start_or_retarget(
                            state.rect[axis],
                            cur_a[axis],
                            next_a[axis],
                            &s,
                            pref,
                        )
                    });
                    started_or_changed |= state.rect[axis].is_some();
                } else if state.rect[axis].is_some() {
                    let cancel = match spec {
                        None => true,
                        Some(s) => pref.is_reduced() && s.reduced_motion_instant,
                    };
                    if cancel {
                        state.rect[axis] = None;
                        started_or_changed = true;
                    }
                }
            }
            let has_rect = state.has_rect_anim();
            let has_active = state.has_active();
            let rect_cancelled = had_rect && !has_rect;
            if rect_cancelled {
                self.emit_settled(id, false, false, false, true);
            }
            if started_or_changed {
                self.publish_dirty = true;
            }
            if has_active {
                self.mark_active_slot(idx);
            } else {
                self.clear_active_slot(idx);
            }
        }
        self.demand()
    }

    /// C-ABI `on_layout` entry point backed by raw post-layout `rects` and effective laid-out
    /// `box_kinds` slabs plus `flags` (`NV_LAYOUT_FLAG_*`).
    ///
    /// # Safety
    /// When `node_capacity > 0`, `rects` and `box_kinds` must be valid for `node_capacity` entries
    /// for the duration of this synchronous call.
    pub(crate) unsafe fn on_layout_view(
        &mut self,
        rects: *const NvLayoutRect,
        box_kinds: *const u8,
        node_capacity: u32,
        flags: u32,
    ) -> TickDemand {
        if node_capacity == 0 || rects.is_null() || box_kinds.is_null() {
            return TickDemand::Idle;
        }
        let len = node_capacity as usize;
        // SAFETY: Caller guarantees both slabs remain readable for `len` entries during this call.
        let r_slice = unsafe { core::slice::from_raw_parts(rects, len) };
        // SAFETY: Caller guarantees both slabs remain readable for `len` entries during this call.
        let k_slice = unsafe { core::slice::from_raw_parts(box_kinds, len) };
        self.sync_layout_rects(r_slice, k_slice, flags)
    }
}
