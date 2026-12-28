//! [`ScrollPhysicsEngine`] implementation for [`PooledScrollPhysics<B>`].

use nativeview_layout::{
    ScrollAxis, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollInputKind,
    ScrollGestureEnd, ScrollOffsets, ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase,
    push_unique_node,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{OverscrollBehavior, Scroll};

use crate::axis::AxisPhase;
use crate::behavior::ScrollBehavior;
use crate::resolve::{
    is_in_ancestor_chain, reconcile_axis, resolve_bounce, resolve_decay, resolve_smooth_wheel,
    resolve_snap_target, resolve_spring,
};

use super::{
    ActiveScrollEntry, GestureLatch, MAX_ACTIVE_SCROLL_ENTRIES, PoolEntryLen, PooledScrollPhysics,
};

impl<B: ScrollBehavior> ScrollPhysicsEngine for PooledScrollPhysics<B> {
    fn on_gesture_start(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        start: NodeId,
        now_ms: ScrollTimestampMs,
    ) {
        self.latch = GestureLatch {
            target: start,
            active_phase: true,
            last_event_ms: now_ms,
        };
        let reduced = self.reduced_motion;
        let min_fling = self.behavior.min_fling_velocity();
        for e in &mut self.entries[..self.entry_len.0] {
            if is_in_ancestor_chain(store, bounds, start, e.node) {
                for ax in [&mut e.x, &mut e.y] {
                    if ax.phase.is_animating() {
                        ax.drag_start_pos = ax.pos;
                        ax.phase = AxisPhase::Dragging;
                        ax.vel = 0.0;
                        ax.start_pos = ax.overscroll;
                        ax.start_vel = 0.0;
                        ax.elapsed_s = 0.0;
                        ax.last_input_ms = now_ms;
                    }
                }
            } else {
                let spring = resolve_spring(&self.behavior, store, e.node);
                if e.x.phase == AxisPhase::Dragging {
                    let _ = e.x.finish_drag(
                        true,
                        false,
                        reduced,
                        None,
                        min_fling,
                        spring,
                        |_| None,
                        0,
                    );
                }
                if e.y.phase == AxisPhase::Dragging {
                    let _ = e.y.finish_drag(
                        true,
                        false,
                        reduced,
                        None,
                        min_fling,
                        spring,
                        |_| None,
                        0,
                    );
                }
            }
        }
    }

    #[inline]
    fn latched_target(&self) -> Option<NodeId> {
        self.latch.active_phase.then_some(self.latch.target)
    }

    #[inline]
    fn on_gesture_move(&mut self, now_ms: ScrollTimestampMs) {
        self.latch.last_event_ms = now_ms;
    }

    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        dy: f32,
        kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        self.on_scroll_delta_with_rtl(ctx, dx, dy, kind, ctx.is_rtl(), out);
    }

    fn on_scroll_delta_with_rtl(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        dy: f32,
        kind: ScrollInputKind,
        is_rtl: bool,
        out: &mut ScrollDeltaResult,
    ) {
        let mut rem_x = dx;
        let mut rem_y = dy;
        let mut next_x = ctx.offset.0;
        let mut next_y = ctx.offset.1;

        self.apply_axis_delta(
            ctx,
            false,
            is_rtl,
            kind,
            &mut rem_x,
            ctx.offset.1,
            &mut next_x,
            &mut out.consumed_x,
            &mut out.visual_changed,
            &mut out.clamped_changed,
            &mut out.auto_overscroll_x,
        );
        self.apply_axis_delta(
            ctx,
            true,
            false,
            kind,
            &mut rem_y,
            next_x,
            &mut next_y,
            &mut out.consumed_y,
            &mut out.visual_changed,
            &mut out.clamped_changed,
            &mut out.auto_overscroll_y,
        );

        out.next_offset = (next_x, next_y);
        out.remaining = (rem_x, rem_y);
        self.prune_idle();
    }

    fn on_outermost_overscroll(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        axis: ScrollAxis,
        rem: f32,
        kind: ScrollInputKind,
    ) -> bool {
        self.on_outermost_overscroll_with_rtl(ctx, axis, rem, kind, ctx.is_rtl())
    }

    fn on_outermost_overscroll_with_rtl(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        axis: ScrollAxis,
        rem: f32,
        kind: ScrollInputKind,
        is_rtl: bool,
    ) -> bool {
        if !rem.is_finite() || rem.abs() <= 1e-4 {
            return false;
        }
        let (touch_phase, now_ms) = match kind {
            ScrollInputKind::SmoothPixels {
                phase,
                timestamp_ms,
            } => (phase, ScrollTimestampMs::new(timestamp_ms)),
            _ => return false,
        };
        let is_y = axis == ScrollAxis::Y;
        let is_phased_drag = touch_phase != ScrollTouchPhase::None;
        let seed_ms = self.seed_ms(is_phased_drag, now_ms);
        let (pos, max, viewport, ob) = if is_y {
            (
                ctx.offset.1,
                ctx.max_offset.1,
                ctx.viewport.1,
                ctx.overscroll_behavior.1,
            )
        } else {
            (
                ctx.offset.0,
                ctx.max_offset.0,
                ctx.viewport.0,
                ctx.overscroll_behavior.0,
            )
        };
        let Some(rb) = resolve_bounce(&self.behavior, ctx.store, ctx.node, ctx.bounce_requested, ob)
        else {
            return false;
        };
        let idx = self.get_or_insert_idx(ctx.node, ctx.offset.0, ctx.offset.1, seed_ms);
        let spring = resolve_spring(&self.behavior, ctx.store, ctx.node);
        let min_fling = self.behavior.min_fling_velocity();
        let reduced = self.reduced_motion;
        let ax = self.entries[idx].axis_mut(is_y);
        let dt_ms = now_ms.saturating_sub(ax.last_input_ms);
        let axis_rtl = !is_y && is_rtl;
        ax.sync_bounds(pos, max, viewport, Some(rb), OverscrollBehavior::Auto, axis_rtl);
        let changed = ax.apply_rubber_band_drag(rem, dt_ms);
        ax.last_input_ms = now_ms;
        if !is_phased_drag {
            let _ = ax.finish_drag(true, false, reduced, None, min_fling, spring, |_| None, 0);
        }
        self.prune_idle();
        changed
    }

    fn on_gesture_end(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        now_ms: ScrollTimestampMs,
        end: ScrollGestureEnd,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) {
        let cancelled = end.cancelled;
        // A core touch drag has no OS momentum to defer to: it always flings synthetically.
        let allow_mom = self.synthetic_momentum || end.release_velocity.is_some();
        let reduced = self.reduced_motion;
        let min_fling = self.behavior.min_fling_velocity();
        for idx in 0..self.entry_len.0 {
            let id = self.entries[idx].node;
            let decay = resolve_decay(&self.behavior, store, id);
            let spring = resolve_spring(&self.behavior, store, id);
            let paused_x = now_ms.saturating_sub(self.entries[idx].x.last_input_ms);
            let paused_y = now_ms.saturating_sub(self.entries[idx].y.last_input_ms);
            if let Some((vx, vy)) = end.release_velocity {
                self.entries[idx].x.adopt_release_velocity(vx, paused_x);
                self.entries[idx].y.adopt_release_velocity(vy, paused_y);
            }
            let x_out = self.entries[idx].x.finish_drag(
                cancelled,
                allow_mom,
                reduced,
                decay,
                min_fling,
                spring,
                |q| resolve_snap_target(&self.behavior, store, bounds, id, ScrollAxis::X, q),
                paused_x,
            );
            let y_out = self.entries[idx].y.finish_drag(
                cancelled,
                allow_mom,
                reduced,
                decay,
                min_fling,
                spring,
                |q| resolve_snap_target(&self.behavior, store, bounds, id, ScrollAxis::Y, q),
                paused_y,
            );
            if x_out.pos_changed || y_out.pos_changed {
                let (nx, ny) = (self.entries[idx].x.pos, self.entries[idx].y.pos);
                scroll.set_raw(id, nx, ny);
                push_unique_node(out_visual, id);
                push_unique_node(out_clamped, id);
            }
            if (x_out.snap_settled || y_out.snap_settled)
                && self.entries[idx].x.phase != AxisPhase::Snap
                && self.entries[idx].y.phase != AxisPhase::Snap
            {
                self.record_snapped(id);
            }
        }
        self.latch = GestureLatch::default();
        self.prune_idle();
    }

    fn step(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        if self.entry_len.0 == 0 || dt_s <= 0.0 || !dt_s.is_finite() {
            return self.has_active();
        }
        let mut pending_chains =
            [(NodeId::NULL, false, 0.0f32, 0.0f32); MAX_ACTIVE_SCROLL_ENTRIES * 2];
        let mut pending_count = 0usize;
        let min_fling = self.behavior.min_fling_velocity();
        let mut i = 0usize;
        while i < self.entry_len.0 {
            let entry = self.entries[i];
            let id = entry.node;
            if !store.is_live(id) || !store.has::<Scroll>(id) {
                self.swap_remove_entry(i);
                self.remove_snapped(id);
                continue;
            }
            let can_chain_x = (entry.x.phase == AxisPhase::Momentum
                && entry.x.overscroll_behavior == OverscrollBehavior::Auto
                && entry.x.vel != 0.0)
                .then(|| Self::find_ancestor_with_room(store, bounds, scroll, id, false, entry.x.vel))
                .flatten();
            let can_chain_y = (entry.y.phase == AxisPhase::Momentum
                && entry.y.overscroll_behavior == OverscrollBehavior::Auto
                && entry.y.vel != 0.0)
                .then(|| Self::find_ancestor_with_room(store, bounds, scroll, id, true, entry.y.vel))
                .flatten();

            let decay = resolve_decay(&self.behavior, store, id);
            let spring = resolve_spring(&self.behavior, store, id);
            let wheel = resolve_smooth_wheel(&self.behavior, store, id, self.reduced_motion);

            let x_out = self.entries[i].x.step(
                dt_s,
                decay,
                min_fling,
                spring,
                wheel,
                can_chain_x.is_some(),
            );
            let y_out = self.entries[i].y.step(
                dt_s,
                decay,
                min_fling,
                spring,
                wheel,
                can_chain_y.is_some(),
            );
            let mut extra_snap_settled = false;
            let mut extra_clamped = false;
            let mut extra_visual = false;
            if x_out.wheel_settled
                && let Some(res) = bounds.resolve_item_snap(
                    store,
                    id,
                    ScrollAxis::X,
                    self.entries[i].x.pos,
                    self.entries[i].x.pos,
                    0.0,
                )
            {
                let out = self.entries[i].x.start_snap_to(res.offset, self.reduced_motion);
                extra_clamped |= out.pos_changed;
                extra_visual |= out.pos_changed || self.entries[i].x.phase == AxisPhase::Snap;
                extra_snap_settled |= out.snap_settled;
            }
            if y_out.wheel_settled
                && let Some(res) = bounds.resolve_item_snap(
                    store,
                    id,
                    ScrollAxis::Y,
                    self.entries[i].y.pos,
                    self.entries[i].y.pos,
                    0.0,
                )
            {
                let out = self.entries[i].y.start_snap_to(res.offset, self.reduced_motion);
                extra_clamped |= out.pos_changed;
                extra_visual |= out.pos_changed || self.entries[i].y.phase == AxisPhase::Snap;
                extra_snap_settled |= out.snap_settled;
            }

            let nx = self.entries[i].x.pos;
            let ny = self.entries[i].y.pos;

            if x_out.clamped_changed || y_out.clamped_changed || extra_clamped {
                scroll.set_raw(id, nx, ny);
                push_unique_node(out_clamped, id);
            }
            if x_out.visual_changed || y_out.visual_changed || extra_visual {
                push_unique_node(out_visual, id);
            }
            if (x_out.snap_settled || y_out.snap_settled || extra_snap_settled)
                && self.entries[i].x.phase != AxisPhase::Snap
                && self.entries[i].y.phase != AxisPhase::Snap
            {
                self.record_snapped(id);
            }

            if let (Some(anc), Some((v_hit, t_rem))) = (can_chain_x, x_out.chain_residual)
                && pending_count < pending_chains.len()
            {
                pending_chains[pending_count] = (anc, false, v_hit, t_rem);
                pending_count += 1;
            }
            if let (Some(anc), Some((v_hit, t_rem))) = (can_chain_y, y_out.chain_residual)
                && pending_count < pending_chains.len()
            {
                pending_chains[pending_count] = (anc, true, v_hit, t_rem);
                pending_count += 1;
            }
            i += 1;
        }
        // Apply boundary momentum transfers after the main loop so no chained ancestor steps twice.
        for &(anc, is_y, v_hit, t_rem) in &pending_chains[..pending_count] {
            self.chain_momentum_to_ancestor(
                store,
                bounds,
                scroll,
                anc,
                is_y,
                v_hit,
                t_rem,
                out_visual,
                out_clamped,
            );
        }
        self.prune_idle();
        self.has_active()
    }

    #[inline]
    fn overscroll(&self, id: NodeId) -> (f32, f32) {
        if self.entry_len.0 == 0 {
            return (0.0, 0.0);
        }
        self.active_entries()
            .iter()
            .find(|e| e.node == id)
            .map_or((0.0, 0.0), |e| (e.x.overscroll, e.y.overscroll))
    }

    #[inline]
    fn has_active(&self) -> bool {
        self.active_entries().iter().any(ActiveScrollEntry::is_animating)
    }

    #[inline]
    fn px_per_line(&self) -> f32 {
        self.behavior.px_per_line()
    }

    #[inline]
    fn cancel_node(&mut self, id: NodeId) {
        if let Some(idx) = self.entry_idx(id) {
            self.swap_remove_entry(idx);
        }
        self.remove_snapped(id);
        if self.latch.target == id {
            self.latch = GestureLatch::default();
        }
    }

    fn reconcile_node(
        &mut self,
        id: NodeId,
        new_pos: (f32, f32),
        max: (f32, f32),
        anchor_delta: (f32, f32),
        explicit_seek: bool,
    ) {
        let inferred_rtl = self
            .entry_idx(id)
            .is_some_and(|i| self.entries[i].x.min.is_sign_negative())
            || new_pos.0 < 0.0;
        self.reconcile_node_with_rtl(id, new_pos, max, anchor_delta, explicit_seek, inferred_rtl);
    }

    fn reconcile_node_with_rtl(
        &mut self,
        id: NodeId,
        new_pos: (f32, f32),
        max: (f32, f32),
        anchor_delta: (f32, f32),
        explicit_seek: bool,
        is_rtl: bool,
    ) {
        if explicit_seek {
            if let Some(idx) = self.entry_idx(id) {
                self.swap_remove_entry(idx);
            }
            self.remove_snapped(id);
            return;
        }
        let Some(idx) = self.entry_idx(id) else {
            return;
        };
        let e = &mut self.entries[idx];
        let x_rtl = is_rtl;
        if x_rtl {
            let ext = max.0.max(0.0);
            e.x.min = -ext;
            e.x.max = 0.0;
            let start_pos_is_content_offset =
                matches!(e.x.phase, AxisPhase::Momentum | AxisPhase::Snap);
            if anchor_delta.0.abs() > 1e-4 {
                e.x.pos = (e.x.pos + anchor_delta.0).clamp(e.x.min, e.x.max);
                e.x.drag_start_pos = (e.x.drag_start_pos + anchor_delta.0).clamp(e.x.min, e.x.max);
                if start_pos_is_content_offset {
                    e.x.start_pos = (e.x.start_pos + anchor_delta.0).clamp(e.x.min, e.x.max);
                }
                e.x.target = (e.x.target + anchor_delta.0).clamp(e.x.min, e.x.max);
            } else {
                e.x.pos = new_pos.0.clamp(e.x.min, e.x.max);
                e.x.drag_start_pos = e.x.drag_start_pos.clamp(e.x.min, e.x.max);
                if start_pos_is_content_offset {
                    e.x.start_pos = e.x.start_pos.clamp(e.x.min, e.x.max);
                }
                e.x.target = e.x.target.clamp(e.x.min, e.x.max);
            }
        } else {
            e.x.min = 0.0;
            reconcile_axis(&mut e.x, new_pos.0, max.0, anchor_delta.0);
        }
        reconcile_axis(&mut e.y, new_pos.1, max.1, anchor_delta.1);
    }

    fn prune_missing(&mut self, store: &NodeStore) {
        let mut i = 0;
        while i < self.entry_len.0 {
            let id = self.entries[i].node;
            if !store.is_live(id) || !store.has::<Scroll>(id) {
                self.swap_remove_entry(i);
            } else {
                i += 1;
            }
        }
        let mut s = 0;
        while s < self.snapped_len.0 {
            let id = self.snapped_nodes[s];
            if !store.is_live(id) || !store.has::<Scroll>(id) {
                self.snapped_len.0 -= 1;
                if s < self.snapped_len.0 {
                    self.snapped_nodes[s] = self.snapped_nodes[self.snapped_len.0];
                }
                self.snapped_nodes[self.snapped_len.0] = NodeId::NULL;
            } else {
                s += 1;
            }
        }
        if self.latch.active_phase
            && (!store.is_live(self.latch.target) || !store.has::<Scroll>(self.latch.target))
        {
            self.latch = GestureLatch::default();
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.entries[..self.entry_len.0].fill(ActiveScrollEntry::default());
        self.entry_len = PoolEntryLen(0);
        self.snapped_len = PoolEntryLen(0);
        self.latch = GestureLatch::default();
    }

    fn set_reduced_motion(
        &mut self,
        reduced: bool,
        scroll: &mut ScrollOffsets,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        self.reduced_motion = reduced;
        let mut snapped = false;
        if reduced {
            for idx in 0..self.entry_len.0 {
                let id = self.entries[idx].node;
                let mut changed = false;
                let mut settled_snap = false;
                if matches!(self.entries[idx].x.phase, AxisPhase::SmoothWheel | AxisPhase::Snap) {
                    settled_snap |= self.entries[idx].x.phase == AxisPhase::Snap;
                    self.entries[idx].x.pos = self.entries[idx]
                        .x
                        .target
                        .clamp(self.entries[idx].x.min, self.entries[idx].x.max);
                    self.entries[idx].x.vel = 0.0;
                    self.entries[idx].x.phase = AxisPhase::Idle;
                    changed = true;
                }
                if matches!(self.entries[idx].y.phase, AxisPhase::SmoothWheel | AxisPhase::Snap) {
                    settled_snap |= self.entries[idx].y.phase == AxisPhase::Snap;
                    self.entries[idx].y.pos = self.entries[idx]
                        .y
                        .target
                        .clamp(self.entries[idx].y.min, self.entries[idx].y.max);
                    self.entries[idx].y.vel = 0.0;
                    self.entries[idx].y.phase = AxisPhase::Idle;
                    changed = true;
                }
                if changed {
                    let (nx, ny) = (self.entries[idx].x.pos, self.entries[idx].y.pos);
                    scroll.set_raw(id, nx, ny);
                    push_unique_node(out_visual, id);
                    push_unique_node(out_clamped, id);
                    snapped = true;
                }
                if settled_snap {
                    self.record_snapped(id);
                }
            }
            self.prune_idle();
        }
        snapped
    }

    #[inline]
    fn set_synthetic_momentum(&mut self, enabled: bool) {
        self.synthetic_momentum = enabled;
    }

    #[inline]
    fn take_snapped_nodes(&mut self, out: &mut Vec<NodeId>) {
        for &id in &self.snapped_nodes[..self.snapped_len.0] {
            push_unique_node(out, id);
        }
        self.snapped_len = PoolEntryLen(0);
    }
}
