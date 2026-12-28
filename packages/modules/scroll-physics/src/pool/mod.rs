//! Reusable zero-allocation fixed-cap active pool ([`PooledScrollPhysics<B>`]) tracking only
//! currently animating/stretched `Scroll` containers (`0 B` on idle containers).

mod engine_impl;

use nativeview_layout::{
    MAX_TREE_DEPTH, ScrollBoundsLookup, ScrollContainerCtx, ScrollInputKind, ScrollOffsets,
    ScrollTimestampMs, ScrollTouchPhase,
};
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{OverscrollBehavior, Scroll};

use crate::axis::{ActiveScrollAxis, AxisPhase};
use crate::behavior::ScrollBehavior;
use nativeview_layout::push_unique_node;

use crate::resolve::{resolve_bounce, resolve_decay, resolve_smooth_wheel, resolve_spring};
use crate::table::ScrollPhysics;

/// Upper bound on concurrently active/stretched scroll containers tracked in [`PooledScrollPhysics`].
pub const MAX_ACTIVE_SCROLL_ENTRIES: usize = 16;

/// Active scroll physics record for one animated/stretched `Scroll` container (`Copy`, 0 heap).
#[derive(Debug, Clone, Copy, Default)]
pub struct ActiveScrollEntry {
    /// Scroll container node owning this active physics entry.
    pub node: NodeId,
    /// Horizontal axis physics state.
    pub x: ActiveScrollAxis,
    /// Vertical axis physics state.
    pub y: ActiveScrollAxis,
}

impl ActiveScrollEntry {
    #[inline]
    pub(super) fn new(node: NodeId, x_pos: f32, y_pos: f32, now_ms: ScrollTimestampMs) -> Self {
        let x = ActiveScrollAxis {
            pos: x_pos,
            target: x_pos,
            drag_start_pos: x_pos,
            last_input_ms: now_ms,
            ..Default::default()
        };
        let y = ActiveScrollAxis {
            pos: y_pos,
            target: y_pos,
            drag_start_pos: y_pos,
            last_input_ms: now_ms,
            ..Default::default()
        };
        Self { node, x, y }
    }

    #[inline]
    pub(super) fn last_activity_ms(&self) -> ScrollTimestampMs {
        self.x.last_input_ms.max(self.y.last_input_ms)
    }

    #[inline]
    pub(super) fn axis_mut(&mut self, is_y: bool) -> &mut ActiveScrollAxis {
        if is_y { &mut self.y } else { &mut self.x }
    }

    #[inline]
    pub(super) fn is_idle(&self) -> bool {
        self.x.is_idle() && self.y.is_idle()
    }

    #[inline]
    pub(super) fn is_animating(&self) -> bool {
        self.x.phase.is_animating() || self.y.phase.is_animating()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct GestureLatch {
    pub(super) target: NodeId,
    pub(super) active_phase: bool,
    pub(super) last_event_ms: ScrollTimestampMs,
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PoolEntryLen(pub(super) usize);

/// Sparse, zero-allocation active scroll physics engine parameterized by any [`ScrollBehavior`].
///
/// Tracks at most [`MAX_ACTIVE_SCROLL_ENTRIES`] concurrently animating/stretched containers
/// (`0 B` on idle containers), reads per-container [`ScrollPhysics`] sparse table overrides in
/// `O(1)` (`CountingAlloc == 0`), and enforces macOS native-momentum rules by default.
///
/// # Examples
///
/// ```rust
/// use nativeview_scroll_physics::{ComposedScrollBehavior, PageSnap, PooledScrollPhysics};
///
/// let engine = PooledScrollPhysics::new(ComposedScrollBehavior::new().with_snap(PageSnap));
/// assert_eq!(engine.active_count(), 0);
/// ```
#[derive(Debug, Clone)]
pub struct PooledScrollPhysics<B: ScrollBehavior> {
    pub(super) behavior: B,
    pub(super) entries: [ActiveScrollEntry; MAX_ACTIVE_SCROLL_ENTRIES],
    pub(super) entry_len: PoolEntryLen,
    pub(super) snapped_nodes: [NodeId; MAX_ACTIVE_SCROLL_ENTRIES],
    pub(super) snapped_len: PoolEntryLen,
    pub(super) latch: GestureLatch,
    pub(super) reduced_motion: bool,
    pub(super) synthetic_momentum: bool,
}

impl<B: ScrollBehavior + Default> Default for PooledScrollPhysics<B> {
    fn default() -> Self {
        Self::new(B::default())
    }
}

impl<B: ScrollBehavior> PooledScrollPhysics<B> {
    /// Creates an empty physics pool driven by `behavior`.
    pub fn new(behavior: B) -> Self {
        // Initialize `nv.scroll_physics` slot metadata outside hot paths so steady-state
        // `store.try_row::<ScrollPhysics>(node)` calls perform 0 allocations.
        let _ = ScrollPhysics::slot();
        Self {
            behavior,
            entries: [ActiveScrollEntry::default(); MAX_ACTIVE_SCROLL_ENTRIES],
            entry_len: PoolEntryLen(0),
            snapped_nodes: [NodeId::NULL; MAX_ACTIVE_SCROLL_ENTRIES],
            snapped_len: PoolEntryLen(0),
            latch: GestureLatch::default(),
            reduced_motion: false,
            // CRITICAL macOS rule: AppKit already delivers native OS momentum via winit PixelDelta
            // + TouchPhase (and collapses Cancelled into Ended). Never spawn synthetic Momentum
            // from PixelDelta on macOS by default.
            synthetic_momentum: cfg!(not(target_os = "macos")),
        }
    }

    /// Returns a shared reference to the active [`ScrollBehavior`].
    #[inline]
    pub fn behavior(&self) -> &B {
        &self.behavior
    }

    /// Returns a mutable reference to the active [`ScrollBehavior`].
    #[inline]
    pub fn behavior_mut(&mut self) -> &mut B {
        &mut self.behavior
    }

    /// Returns whether reduced-motion mode is enabled (disables smooth wheel and snap springs).
    #[inline]
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Returns whether synthetic inertial momentum is enabled for phased trackpad/touch releases.
    #[inline]
    pub fn synthetic_momentum(&self) -> bool {
        self.synthetic_momentum
    }

    /// Returns the number of currently tracked animating or stretched containers in the pool.
    #[inline]
    pub fn active_count(&self) -> usize {
        self.entry_len.0
    }

    #[inline]
    pub(super) fn record_snapped(&mut self, id: NodeId) {
        if id.is_null() || self.snapped_nodes[..self.snapped_len.0].contains(&id) {
            return;
        }
        debug_assert!(
            self.snapped_len.0 < MAX_ACTIVE_SCROLL_ENTRIES,
            "PooledScrollPhysics::snapped_nodes overflowed MAX_ACTIVE_SCROLL_ENTRIES ({MAX_ACTIVE_SCROLL_ENTRIES}); callers must drain take_snapped_nodes after each step/gesture_end/set_reduced_motion"
        );
        if self.snapped_len.0 < MAX_ACTIVE_SCROLL_ENTRIES {
            self.snapped_nodes[self.snapped_len.0] = id;
            self.snapped_len.0 += 1;
        }
    }

    #[inline]
    pub(super) fn remove_snapped(&mut self, id: NodeId) {
        if let Some(pos) = self.snapped_nodes[..self.snapped_len.0].iter().position(|&n| n == id) {
            self.snapped_len.0 -= 1;
            if pos < self.snapped_len.0 {
                self.snapped_nodes[pos] = self.snapped_nodes[self.snapped_len.0];
            }
            self.snapped_nodes[self.snapped_len.0] = NodeId::NULL;
        }
    }

    #[inline]
    pub(super) fn active_entries(&self) -> &[ActiveScrollEntry] {
        &self.entries[..self.entry_len.0]
    }

    #[inline]
    pub(super) fn swap_remove_entry(&mut self, idx: usize) {
        debug_assert!(idx < self.entry_len.0);
        self.entry_len.0 -= 1;
        if idx < self.entry_len.0 {
            self.entries[idx] = self.entries[self.entry_len.0];
        }
        self.entries[self.entry_len.0] = ActiveScrollEntry::default();
    }

    /// Looks up the active physics state for scroll container `id`, if currently animating/stretched.
    #[inline]
    pub fn entry(&self, id: NodeId) -> Option<&ActiveScrollEntry> {
        self.active_entries().iter().find(|e| e.node == id)
    }

    #[inline]
    pub(super) fn entry_idx(&self, id: NodeId) -> Option<usize> {
        self.active_entries().iter().position(|e| e.node == id)
    }

    pub(super) fn get_or_insert_idx(
        &mut self,
        id: NodeId,
        x_pos: f32,
        y_pos: f32,
        now_ms: ScrollTimestampMs,
    ) -> usize {
        if let Some(idx) = self.entry_idx(id) {
            return idx;
        }
        if self.entry_len.0 >= MAX_ACTIVE_SCROLL_ENTRIES {
            let mut evict_idx = 0usize;
            for i in 1..self.entry_len.0 {
                let e = &self.entries[i];
                let best = &self.entries[evict_idx];
                let prefer = (!e.is_animating() && best.is_animating())
                    || (e.is_animating() == best.is_animating()
                        && e.last_activity_ms() < best.last_activity_ms());
                if prefer {
                    evict_idx = i;
                }
            }
            self.entries[evict_idx] = ActiveScrollEntry::new(id, x_pos, y_pos, now_ms);
            return evict_idx;
        }
        let idx = self.entry_len.0;
        self.entries[idx] = ActiveScrollEntry::new(id, x_pos, y_pos, now_ms);
        self.entry_len.0 += 1;
        idx
    }

    #[inline]
    pub(super) fn prune_idle(&mut self) {
        let mut i = 0;
        while i < self.entry_len.0 {
            if self.entries[i].is_idle() {
                self.swap_remove_entry(i);
            } else {
                i += 1;
            }
        }
    }

    #[inline]
    pub(super) fn seed_ms(
        &self,
        is_phased_drag: bool,
        now_ms: ScrollTimestampMs,
    ) -> ScrollTimestampMs {
        if is_phased_drag && self.latch.active_phase && self.latch.last_event_ms.as_u64() > 0 {
            self.latch.last_event_ms
        } else {
            now_ms
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_axis_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        is_y: bool,
        is_rtl: bool,
        kind: ScrollInputKind,
        rem: &mut f32,
        other_cur: f32,
        next_pos: &mut f32,
        consumed: &mut bool,
        visual_changed: &mut bool,
        clamped_changed: &mut bool,
        auto_overscroll: &mut bool,
    ) {
        if !rem.is_finite() {
            *rem = 0.0;
            return;
        }
        if rem.abs() <= 1e-4 {
            return;
        }
        let axis_rtl = !is_y && is_rtl;
        let (allow, ob, cur, max, viewport) = if is_y {
            (
                ctx.allow_axes.1,
                ctx.overscroll_behavior.1,
                ctx.offset.1,
                ctx.max_offset.1,
                ctx.viewport.1,
            )
        } else {
            (
                ctx.allow_axes.0,
                ctx.overscroll_behavior.0,
                ctx.offset.0,
                ctx.max_offset.0,
                ctx.viewport.0,
            )
        };
        let (lo_bound, hi_bound) = if axis_rtl { (-max, 0.0) } else { (0.0, max) };
        let bounce = resolve_bounce(&self.behavior, ctx.store, ctx.node, ctx.bounce_requested, ob);
        let smooth_wheel = matches!(kind, ScrollInputKind::DiscreteLines)
            && resolve_smooth_wheel(&self.behavior, ctx.store, ctx.node, self.reduced_motion)
                .is_some();
        let (is_smooth_px, touch_phase, now_ms) = match kind {
            ScrollInputKind::SmoothPixels {
                phase,
                timestamp_ms,
            } => (true, phase, ScrollTimestampMs::new(timestamp_ms)),
            _ => (false, ScrollTouchPhase::None, ScrollTimestampMs::new(0)),
        };
        let is_phased_drag = is_smooth_px && touch_phase != ScrollTouchPhase::None;
        let seed_ms = self.seed_ms(is_phased_drag, now_ms);

        if let Some(idx) = self.entry_idx(ctx.node) {
            let ax = self.entries[idx].axis_mut(is_y);
            ax.sync_bounds(cur, max, viewport, bounce, ob, axis_rtl);
            let dt_ms = now_ms.saturating_sub(ax.last_input_ms);
            let (unwound, left) = ax.unwind_overscroll(*rem, is_phased_drag, dt_ms);
            if unwound {
                ax.last_input_ms = now_ms;
                *consumed = true;
                *visual_changed = true;
                *rem = left;
            }
        }

        if allow && max > 0.0 && rem.abs() > 1e-4 {
            let (init_x, init_y) = if is_y {
                (other_cur, cur)
            } else {
                (cur, other_cur)
            };
            if smooth_wheel {
                let idx = self.get_or_insert_idx(ctx.node, init_x, init_y, now_ms);
                let ax = self.entries[idx].axis_mut(is_y);
                ax.sync_bounds(cur, max, viewport, bounce, ob, axis_rtl);
                let base = if ax.phase == AxisPhase::SmoothWheel {
                    ax.target
                } else {
                    cur
                };
                let used = (base + *rem).clamp(lo_bound, hi_bound) - base;
                if used.abs() > 1e-4 {
                    if ax.accumulate_smooth_wheel(cur, used) {
                        *visual_changed = true;
                    }
                    *rem -= used;
                    *consumed = true;
                }
            } else {
                let used = (cur + *rem).clamp(lo_bound, hi_bound) - cur;
                if used.abs() > 1e-4 {
                    *next_pos = cur + used;
                    *rem -= used;
                    *consumed = true;
                    *visual_changed = true;
                    *clamped_changed = true;
                    if is_phased_drag {
                        let idx = self.get_or_insert_idx(ctx.node, init_x, init_y, seed_ms);
                        let ax = self.entries[idx].axis_mut(is_y);
                        let dt_ms = now_ms.saturating_sub(ax.last_input_ms);
                        let entering_drag = ax.phase != AxisPhase::Dragging;
                        ax.sync_bounds(*next_pos, max, viewport, bounce, ob, axis_rtl);
                        if entering_drag {
                            ax.drag_start_pos = cur;
                        }
                        ax.pos = *next_pos;
                        ax.phase = AxisPhase::Dragging;
                        ax.record_drag_velocity(used, dt_ms);
                        ax.last_input_ms = now_ms;
                    } else if let Some(idx) = self.entry_idx(ctx.node) {
                        let ax = self.entries[idx].axis_mut(is_y);
                        ax.sync_bounds(*next_pos, max, viewport, bounce, ob, axis_rtl);
                        ax.pos = *next_pos;
                        ax.target = *next_pos;
                        ax.drag_start_pos = *next_pos;
                        ax.vel = 0.0;
                        ax.phase = AxisPhase::Idle;
                    }
                }
            }
        }

        if rem.abs() > 1e-4 && allow {
            match ob {
                OverscrollBehavior::Auto => {
                    if is_smooth_px && max > 0.0 && bounce.is_some() {
                        *auto_overscroll = true;
                    }
                }
                OverscrollBehavior::Contain => {
                    if is_smooth_px && max > 0.0 && bounce.is_some() {
                        let (nx, ny) = if is_y {
                            (other_cur, *next_pos)
                        } else {
                            (*next_pos, other_cur)
                        };
                        let idx = self.get_or_insert_idx(ctx.node, nx, ny, seed_ms);
                        let spring = resolve_spring(&self.behavior, ctx.store, ctx.node);
                        let ax = self.entries[idx].axis_mut(is_y);
                        let dt_ms = now_ms.saturating_sub(ax.last_input_ms);
                        ax.sync_bounds(*next_pos, max, viewport, bounce, ob, axis_rtl);
                        if ax.apply_rubber_band_drag(*rem, dt_ms) {
                            *visual_changed = true;
                        }
                        ax.last_input_ms = now_ms;
                        if !is_phased_drag {
                            let _ = ax.finish_drag(
                                true,
                                false,
                                self.reduced_motion,
                                None,
                                self.behavior.min_fling_velocity(),
                                spring,
                                |_| None,
                                0,
                            );
                        }
                    }
                    *rem = 0.0;
                }
                OverscrollBehavior::None => {
                    *rem = 0.0;
                }
            }
        }
    }

    pub(super) fn find_ancestor_with_room(
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &ScrollOffsets,
        start: NodeId,
        is_y: bool,
        vel: f32,
    ) -> Option<NodeId> {
        if bounds.is_top_layer_boundary(start) {
            return None;
        }
        let mut cur = store.parent(start).filter(|&p| p != start);
        for _ in 0..MAX_TREE_DEPTH {
            let id = cur?;
            if store.is_live(id)
                && store.has::<Scroll>(id)
                && let Some((_, _, max_x, max_y)) = bounds.scroll_bounds(store, id)
            {
                let (allow_x, allow_y) = bounds.scroll_axes_allow(store, id);
                let (cx, cy) = scroll.get(id);
                let (allow, cur_v, lo_v, hi_v) = if is_y {
                    (allow_y, cy, 0.0, max_y)
                } else if bounds.is_rtl(store, id) {
                    (allow_x, cx, -max_x, 0.0)
                } else {
                    (allow_x, cx, 0.0, max_x)
                };
                if allow
                    && (hi_v - lo_v) > 0.0
                    && ((vel > 0.0 && cur_v < hi_v - 1e-3) || (vel < 0.0 && cur_v > lo_v + 1e-3))
                {
                    return Some(id);
                }
                if allow && let Some(sc) = store.try_row::<Scroll>(id) {
                    let ob = if is_y {
                        sc.overscroll_behavior_y()
                    } else {
                        sc.overscroll_behavior_x()
                    };
                    if ob != OverscrollBehavior::Auto {
                        return None;
                    }
                }
            }
            if bounds.is_top_layer_boundary(id) {
                return None;
            }
            cur = store.parent(id).filter(|&p| p != id);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn chain_momentum_to_ancestor(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        anc: NodeId,
        is_y: bool,
        vel: f32,
        t_rem: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) {
        let Some((vw, vh, max_x, max_y)) = bounds.scroll_bounds(store, anc) else {
            return;
        };
        let Some(sc) = store.try_row::<Scroll>(anc) else {
            return;
        };
        let Some(decay) = resolve_decay(&self.behavior, store, anc) else {
            return;
        };
        let (cx, cy) = scroll.get(anc);
        let idx = self.get_or_insert_idx(anc, cx, cy, ScrollTimestampMs::new(0));
        let ob = if is_y {
            sc.overscroll_behavior_y()
        } else {
            sc.overscroll_behavior_x()
        };
        let bounce = resolve_bounce(&self.behavior, store, anc, sc.bounce(), ob);
        let spring = resolve_spring(&self.behavior, store, anc);
        let wheel = resolve_smooth_wheel(&self.behavior, store, anc, self.reduced_motion);
        let min_fling = self.behavior.min_fling_velocity();
        let max_vel = decay.max_velocity;
        let (pos, max, vp) = if is_y {
            (cy, max_y, vh)
        } else {
            (cx, max_x, vw)
        };
        let ax = self.entries[idx].axis_mut(is_y);
        let axis_rtl = !is_y && bounds.is_rtl(store, anc);
        ax.sync_bounds(pos, max, vp, bounce, ob, axis_rtl);
        ax.start_momentum(pos, vel, min_fling, max_vel);
        let out = ax.step(t_rem, Some(decay), min_fling, spring, wheel, false);
        let nx = self.entries[idx].x.pos;
        let ny = self.entries[idx].y.pos;
        if out.clamped_changed {
            scroll.set_raw(anc, nx, ny);
            push_unique_node(out_clamped, anc);
        }
        if out.visual_changed {
            push_unique_node(out_visual, anc);
        }
    }
}
