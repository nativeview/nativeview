//! Nested scroll chaining (`OverscrollBehavior::{Auto, Contain, None}`), per-axis `Scroll::axes`
//! enforcement, gesture latching, and zero-allocation physics stepping on [`LaidOutScene`].

use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{OverscrollBehavior, Scroll};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::LaidOutScene;
use super::scroll::{ScrollChainOutcome, scroll_axes_allow};
use super::scroll_physics::{AxisPhase, ScrollInputKind, ScrollTouchPhase};
use super::scroll_physics_pool::{
    GestureLatch, MAX_ACTIVE_SCROLL_ENTRIES, ScrollPhysicsPool, ScrollTimestampMs,
};

#[inline]
fn push_unique(buf: &mut Vec<NodeId>, id: NodeId) {
    if !buf.contains(&id) {
        buf.push(id);
    }
}

#[inline]
fn is_in_ancestor_chain(store: &NodeStore, start: NodeId, target: NodeId) -> bool {
    let mut cur = Some(start);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(id) = cur else {
            return false;
        };
        if id == target {
            return true;
        }
        cur = store.parent(id).filter(|&p| p != id);
    }
    false
}

#[inline]
fn is_allowed_under_active_modal(
    store: &NodeStore,
    overlays: &super::overlay_scene::OverlayState,
    node: NodeId,
) -> bool {
    let open = overlays.open_overlays();
    let Some(modal_idx) = open.iter().rposition(|ro| ro.is_modal) else {
        return true;
    };
    let mut cur = Some(node);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(id) = cur else {
            return false;
        };
        if open[modal_idx..].iter().any(|ro| ro.node == id) {
            return true;
        }
        if overlays.get(id).is_some() {
            return false;
        }
        cur = store.parent(id).filter(|&p| p != id);
    }
    false
}

struct AxisChainStep {
    is_y: bool,
    allow: bool,
    ob: OverscrollBehavior,
    bounce: bool,
    cur: f32,
    other_cur: f32,
    max: f32,
    viewport: f32,
    smooth_wheel: bool,
    is_smooth_px: bool,
    is_phased_drag: bool,
    omega: f32,
    now_ms: ScrollTimestampMs,
    seed_ms: ScrollTimestampMs,
}

#[allow(clippy::too_many_arguments)]
fn apply_axis_chain_step(
    physics: &mut ScrollPhysicsPool,
    id: NodeId,
    cfg: AxisChainStep,
    rem: &mut f32,
    consumed: &mut bool,
    next_pos: &mut f32,
    node_visual: &mut bool,
    node_clamped: &mut bool,
    last_auto_bounce: &mut Option<(NodeId, f32, f32, f32)>,
) {
    if rem.abs() <= 1e-4 {
        return;
    }
    if let Some(idx) = physics.entry_idx(id) {
        let ax = physics.entries[idx].axis_mut(cfg.is_y);
        ax.sync_bounds(cfg.cur, cfg.max, cfg.viewport, cfg.bounce, cfg.ob);
        let dt_ms = cfg.now_ms.saturating_sub(ax.last_input_ms);
        let (unwound, left) = ax.unwind_overscroll(*rem, cfg.is_phased_drag, dt_ms);
        if unwound {
            ax.last_input_ms = cfg.now_ms;
            *consumed = true;
            *node_visual = true;
            *rem = left;
        }
    }
    if cfg.allow && cfg.max > 0.0 && rem.abs() > 1e-4 {
        let (init_x, init_y) = if cfg.is_y {
            (cfg.other_cur, cfg.cur)
        } else {
            (cfg.cur, cfg.other_cur)
        };
        if cfg.smooth_wheel {
            let idx = physics.get_or_insert_idx(id, init_x, init_y, cfg.now_ms);
            let ax = physics.entries[idx].axis_mut(cfg.is_y);
            ax.sync_bounds(cfg.cur, cfg.max, cfg.viewport, cfg.bounce, cfg.ob);
            let base = if ax.phase == AxisPhase::SmoothWheel {
                ax.target
            } else {
                cfg.cur
            };
            let used = (base + *rem).clamp(0.0, cfg.max) - base;
            if used.abs() > 1e-4 {
                if ax.accumulate_smooth_wheel(cfg.cur, used) {
                    *node_visual = true;
                }
                *rem -= used;
                *consumed = true;
            }
        } else {
            let used = (cfg.cur + *rem).clamp(0.0, cfg.max) - cfg.cur;
            if used.abs() > 1e-4 {
                *next_pos = cfg.cur + used;
                *rem -= used;
                *consumed = true;
                *node_visual = true;
                *node_clamped = true;
                if cfg.is_phased_drag {
                    let (nx, ny) = if cfg.is_y {
                        (cfg.other_cur, *next_pos)
                    } else {
                        (*next_pos, cfg.other_cur)
                    };
                    let idx = physics.get_or_insert_idx(id, nx, ny, cfg.seed_ms);
                    let ax = physics.entries[idx].axis_mut(cfg.is_y);
                    let dt_ms = cfg.now_ms.saturating_sub(ax.last_input_ms);
                    ax.sync_bounds(*next_pos, cfg.max, cfg.viewport, cfg.bounce, cfg.ob);
                    ax.pos = *next_pos;
                    ax.phase = AxisPhase::Dragging;
                    ax.record_drag_velocity(used, dt_ms);
                    ax.last_input_ms = cfg.now_ms;
                } else if let Some(idx) = physics.entry_idx(id) {
                    let ax = physics.entries[idx].axis_mut(cfg.is_y);
                    ax.pos = *next_pos;
                    ax.target = *next_pos;
                    ax.vel = 0.0;
                    ax.phase = AxisPhase::Idle;
                }
            }
        }
    }
    if rem.abs() > 1e-4 && cfg.allow {
        match cfg.ob {
            OverscrollBehavior::Auto => {
                if cfg.is_smooth_px && cfg.max > 0.0 && cfg.bounce {
                    *last_auto_bounce = Some((id, *next_pos, cfg.max, cfg.viewport));
                }
            }
            OverscrollBehavior::Contain => {
                if cfg.is_smooth_px && cfg.max > 0.0 && cfg.bounce {
                    let (nx, ny) = if cfg.is_y {
                        (cfg.other_cur, *next_pos)
                    } else {
                        (*next_pos, cfg.other_cur)
                    };
                    let idx = physics.get_or_insert_idx(id, nx, ny, cfg.seed_ms);
                    let ax = physics.entries[idx].axis_mut(cfg.is_y);
                    let dt_ms = cfg.now_ms.saturating_sub(ax.last_input_ms);
                    ax.sync_bounds(*next_pos, cfg.max, cfg.viewport, true, cfg.ob);
                    if ax.apply_rubber_band_drag(*rem, dt_ms) {
                        *node_visual = true;
                    }
                    ax.last_input_ms = cfg.now_ms;
                    if !cfg.is_phased_drag {
                        ax.finish_drag(true, false, cfg.omega, 0);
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

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Walks from `start` up through ancestor `Scroll` containers to `NodeId::ROOT`, unwinding
    /// active rubber-band overscroll first, enforcing `Scroll::axes` and per-axis
    /// `OverscrollBehavior::{Auto, Contain, None}`, and feeding residual input into smooth-wheel
    /// or rubber-band/momentum physics on custom-drawn surfaces (0 steady-state allocs).
    pub fn apply_scroll_chain(
        &mut self,
        store: &NodeStore,
        start: NodeId,
        dx: f32,
        dy: f32,
        kind: ScrollInputKind,
    ) -> ScrollChainOutcome {
        self.scroll.chain_changed_scratch.clear();
        self.scroll.chain_clamped_scratch.clear();
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let dy = if dy.is_finite() { dy } else { 0.0 };
        let profile = self.scroll.physics.profile;
        let smooth_wheel = matches!(kind, ScrollInputKind::DiscreteLines)
            && !self.scroll.physics.reduced_motion;
        let omega = profile.spring_omega();
        let (is_smooth_px, touch_phase, now_ms) = match kind {
            ScrollInputKind::SmoothPixels {
                phase,
                timestamp_ms,
            } => (true, phase, ScrollTimestampMs::new(timestamp_ms)),
            _ => (false, ScrollTouchPhase::None, ScrollTimestampMs::new(0)),
        };
        let is_phased_drag = is_smooth_px && touch_phase != ScrollTouchPhase::None;

        let mut effective_start = start;
        if is_smooth_px {
            match touch_phase {
                ScrollTouchPhase::Started => {
                    self.scroll.physics.latch = GestureLatch {
                        target: start,
                        active_phase: true,
                        last_event_ms: now_ms,
                    };
                    // Catch active fling/smooth-wheel/rubber-band on `start`'s ancestor chain
                    // and finalize any stale `Dragging` entries abandoned on other containers.
                    for e in &mut self.scroll.physics.entries {
                        if is_in_ancestor_chain(store, start, e.node) {
                            for ax in [&mut e.x, &mut e.y] {
                                if matches!(
                                    ax.phase,
                                    AxisPhase::Momentum
                                        | AxisPhase::SmoothWheel
                                        | AxisPhase::RubberBand
                                ) {
                                    ax.phase = AxisPhase::Dragging;
                                    ax.vel = 0.0;
                                    ax.start_pos = ax.overscroll;
                                    ax.start_vel = 0.0;
                                    ax.elapsed_s = 0.0;
                                    ax.last_input_ms = now_ms;
                                }
                            }
                        } else {
                            if e.x.phase == AxisPhase::Dragging {
                                e.x.finish_drag(true, false, omega, 0);
                            }
                            if e.y.phase == AxisPhase::Dragging {
                                e.y.finish_drag(true, false, omega, 0);
                            }
                        }
                    }
                }
                ScrollTouchPhase::Moved | ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled => {
                    let latched = self.scroll.physics.latch;
                    if latched.active_phase
                        && store.is_live(latched.target)
                        && store.has::<Scroll>(latched.target)
                        && is_allowed_under_active_modal(store, &self.overlays, latched.target)
                    {
                        effective_start = latched.target;
                    }
                }
                ScrollTouchPhase::None => {}
            }
        }
        let seed_ms = if is_phased_drag
            && self.scroll.physics.latch.active_phase
            && self.scroll.physics.latch.last_event_ms.as_u64() > 0
        {
            self.scroll.physics.latch.last_event_ms
        } else {
            now_ms
        };

        let mut rem_x = dx;
        let mut rem_y = dy;
        let mut consumed_x = false;
        let mut consumed_y = false;
        let mut last_auto_bounce_x: Option<(NodeId, f32, f32, f32)> = None;
        let mut last_auto_bounce_y: Option<(NodeId, f32, f32, f32)> = None;

        let mut cur = Some(effective_start);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(id) = cur else {
                break;
            };
            if rem_x.abs() <= 1e-4 && rem_y.abs() <= 1e-4 {
                break;
            }
            if store.is_live(id)
                && store.has::<Scroll>(id)
                && let Some((vw, vh, max_x, max_y)) = self.scroll_bounds(store, id)
                && let Some(sc) = store.try_row::<Scroll>(id)
            {
                let (allow_x, allow_y) = scroll_axes_allow(store, id);
                let ob_x = sc.overscroll_behavior_x();
                let ob_y = sc.overscroll_behavior_y();
                let bounce_x = (sc.bounce() || profile.rubber_band_default())
                    && ob_x != OverscrollBehavior::None;
                let bounce_y = (sc.bounce() || profile.rubber_band_default())
                    && ob_y != OverscrollBehavior::None;
                let (cur_x, cur_y) = self.scroll.get(id);
                let mut next_x = cur_x;
                let mut next_y = cur_y;
                let mut node_visual = false;
                let mut node_clamped = false;

                apply_axis_chain_step(
                    &mut self.scroll.physics,
                    id,
                    AxisChainStep {
                        is_y: false,
                        allow: allow_x,
                        ob: ob_x,
                        bounce: bounce_x,
                        cur: cur_x,
                        other_cur: cur_y,
                        max: max_x,
                        viewport: vw,
                        smooth_wheel,
                        is_smooth_px,
                        is_phased_drag,
                        omega,
                        now_ms,
                        seed_ms,
                    },
                    &mut rem_x,
                    &mut consumed_x,
                    &mut next_x,
                    &mut node_visual,
                    &mut node_clamped,
                    &mut last_auto_bounce_x,
                );
                apply_axis_chain_step(
                    &mut self.scroll.physics,
                    id,
                    AxisChainStep {
                        is_y: true,
                        allow: allow_y,
                        ob: ob_y,
                        bounce: bounce_y,
                        cur: cur_y,
                        other_cur: next_x,
                        max: max_y,
                        viewport: vh,
                        smooth_wheel,
                        is_smooth_px,
                        is_phased_drag,
                        omega,
                        now_ms,
                        seed_ms,
                    },
                    &mut rem_y,
                    &mut consumed_y,
                    &mut next_y,
                    &mut node_visual,
                    &mut node_clamped,
                    &mut last_auto_bounce_y,
                );

                if node_clamped {
                    self.scroll.set_raw(id, next_x, next_y);
                    push_unique(&mut self.scroll.chain_clamped_scratch, id);
                }
                if node_visual {
                    push_unique(&mut self.scroll.chain_changed_scratch, id);
                }
            }
            // Stop chaining at any open top-layer overlay root so scrolling inside a dialog or
            // popover never leaks out into a background DOM ancestor scroll container.
            if self.overlays.get(id).is_some() {
                break;
            }
            cur = store.parent(id).filter(|&p| p != id);
        }

        // Feed remaining unconsumed Auto-chain delta into outermost eligible bounce container.
        if is_smooth_px {
            self.apply_outermost_bounce(
                false,
                rem_x,
                last_auto_bounce_x,
                is_phased_drag,
                omega,
                now_ms,
                seed_ms,
            );
            self.apply_outermost_bounce(
                true,
                rem_y,
                last_auto_bounce_y,
                is_phased_drag,
                omega,
                now_ms,
                seed_ms,
            );
            if matches!(
                touch_phase,
                ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled
            ) {
                let cancelled = touch_phase == ScrollTouchPhase::Cancelled;
                let allow_mom = self.scroll.physics.synthetic_momentum;
                let had_dx = dx.abs() > 1e-4;
                let had_dy = dy.abs() > 1e-4;
                for e in &mut self.scroll.physics.entries {
                    let paused_x = if had_dx {
                        0
                    } else {
                        now_ms.saturating_sub(e.x.last_input_ms)
                    };
                    let paused_y = if had_dy {
                        0
                    } else {
                        now_ms.saturating_sub(e.y.last_input_ms)
                    };
                    e.x.finish_drag(cancelled, allow_mom, omega, paused_x);
                    e.y.finish_drag(cancelled, allow_mom, omega, paused_y);
                }
                self.scroll.physics.latch = GestureLatch::default();
            } else if touch_phase == ScrollTouchPhase::Moved {
                self.scroll.physics.latch.last_event_ms = now_ms;
            }
        }
        self.scroll.physics.prune_idle();

        ScrollChainOutcome {
            consumed_x,
            consumed_y,
            any_visual_changed: !self.scroll.chain_changed_scratch.is_empty(),
            any_clamped_changed: !self.scroll.chain_clamped_scratch.is_empty(),
            active_physics: self.scroll.physics.is_active(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_outermost_bounce(
        &mut self,
        is_y: bool,
        rem: f32,
        target: Option<(NodeId, f32, f32, f32)>,
        is_phased_drag: bool,
        omega: f32,
        now_ms: ScrollTimestampMs,
        seed_ms: ScrollTimestampMs,
    ) {
        if rem.abs() <= 1e-4 {
            return;
        }
        let Some((id, pos, max, viewport)) = target else {
            return;
        };
        let (cur_x, cur_y) = self.scroll.get(id);
        let (init_x, init_y) = if is_y { (cur_x, pos) } else { (pos, cur_y) };
        let idx = self
            .scroll
            .physics
            .get_or_insert_idx(id, init_x, init_y, seed_ms);
        let ax = self.scroll.physics.entries[idx].axis_mut(is_y);
        let dt_ms = now_ms.saturating_sub(ax.last_input_ms);
        ax.sync_bounds(pos, max, viewport, true, OverscrollBehavior::Auto);
        if ax.apply_rubber_band_drag(rem, dt_ms) {
            push_unique(&mut self.scroll.chain_changed_scratch, id);
        }
        ax.last_input_ms = now_ms;
        if !is_phased_drag {
            ax.finish_drag(true, false, omega, 0);
        }
    }

    fn find_ancestor_with_room(
        &self,
        store: &NodeStore,
        start: NodeId,
        is_y: bool,
        vel: f32,
    ) -> Option<NodeId> {
        let mut cur = store.parent(start).filter(|&p| p != start);
        for _ in 0..MAX_TREE_DEPTH {
            let id = cur?;
            if store.is_live(id)
                && store.has::<Scroll>(id)
                && let Some((_, _, max_x, max_y)) = self.scroll_bounds(store, id)
            {
                let (allow_x, allow_y) = scroll_axes_allow(store, id);
                let (cx, cy) = self.scroll.get(id);
                let (allow, cur_v, max_v) = if is_y {
                    (allow_y, cy, max_y)
                } else {
                    (allow_x, cx, max_x)
                };
                if allow
                    && max_v > 0.0
                    && ((vel > 0.0 && cur_v < max_v - 1e-3) || (vel < 0.0 && cur_v > 1e-3))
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
            cur = store.parent(id).filter(|&p| p != id);
        }
        None
    }

    /// Advances all active scroll animations (`SmoothWheel`, `Momentum`, `RubberBand`) by `dt_s`
    /// seconds with zero steady-state allocations. Returns `(still_active, any_visual_changed)`.
    pub fn step_scroll_physics(&mut self, store: &NodeStore, dt_s: f32) -> (bool, bool) {
        self.scroll.physics.step_visual_scratch.clear();
        self.scroll.physics.step_clamped_scratch.clear();
        if self.scroll.physics.entries.is_empty() || dt_s <= 0.0 || !dt_s.is_finite() {
            return (self.scroll.physics.is_active(), false);
        }
        let profile = self.scroll.physics.profile;
        let mut pending_chains = [(NodeId::NULL, false, 0.0f32, 0.0f32); MAX_ACTIVE_SCROLL_ENTRIES * 2];
        let mut pending_count = 0usize;
        let mut i = 0usize;
        while i < self.scroll.physics.entries.len() {
            let entry = self.scroll.physics.entries[i];
            let id = entry.node;
            if !store.is_live(id) || !store.has::<Scroll>(id) {
                self.scroll.physics.entries.swap_remove(i);
                continue;
            }
            let can_chain_x = (entry.x.phase == AxisPhase::Momentum
                && entry.x.overscroll_behavior == OverscrollBehavior::Auto
                && entry.x.vel != 0.0)
                .then(|| self.find_ancestor_with_room(store, id, false, entry.x.vel))
                .flatten();
            let can_chain_y = (entry.y.phase == AxisPhase::Momentum
                && entry.y.overscroll_behavior == OverscrollBehavior::Auto
                && entry.y.vel != 0.0)
                .then(|| self.find_ancestor_with_room(store, id, true, entry.y.vel))
                .flatten();

            let (xv, xc, x_chain) =
                self.scroll.physics.entries[i]
                    .x
                    .step(dt_s, profile, can_chain_x.is_some());
            let (yv, yc, y_chain) =
                self.scroll.physics.entries[i]
                    .y
                    .step(dt_s, profile, can_chain_y.is_some());
            let nx = self.scroll.physics.entries[i].x.pos;
            let ny = self.scroll.physics.entries[i].y.pos;

            if xc || yc {
                self.scroll.set_raw(id, nx, ny);
                push_unique(&mut self.scroll.physics.step_clamped_scratch, id);
            }
            if xv || yv {
                push_unique(&mut self.scroll.physics.step_visual_scratch, id);
            }

            if let (Some(anc), Some((v_hit, t_rem))) = (can_chain_x, x_chain)
                && pending_count < pending_chains.len()
            {
                pending_chains[pending_count] = (anc, false, v_hit, t_rem);
                pending_count += 1;
            }
            if let (Some(anc), Some((v_hit, t_rem))) = (can_chain_y, y_chain)
                && pending_count < pending_chains.len()
            {
                pending_chains[pending_count] = (anc, true, v_hit, t_rem);
                pending_count += 1;
            }
            i += 1;
        }
        // Apply boundary momentum transfers after the main loop so no chained ancestor steps twice.
        for &(anc, is_y, v_hit, t_rem) in &pending_chains[..pending_count] {
            self.chain_momentum_to_ancestor(store, anc, is_y, v_hit, t_rem);
        }
        self.scroll.physics.prune_idle();
        (
            self.scroll.physics.is_active(),
            !self.scroll.physics.step_visual_scratch.is_empty(),
        )
    }

    fn chain_momentum_to_ancestor(
        &mut self,
        store: &NodeStore,
        anc: NodeId,
        is_y: bool,
        vel: f32,
        t_rem: f32,
    ) {
        let Some((vw, vh, max_x, max_y)) = self.scroll_bounds(store, anc) else {
            return;
        };
        let Some(sc) = store.try_row::<Scroll>(anc) else {
            return;
        };
        let profile = self.scroll.physics.profile;
        let (cx, cy) = self.scroll.get(anc);
        let idx = self
            .scroll
            .physics
            .get_or_insert_idx(anc, cx, cy, ScrollTimestampMs::new(0));
        let ob = if is_y {
            sc.overscroll_behavior_y()
        } else {
            sc.overscroll_behavior_x()
        };
        let bounce =
            (sc.bounce() || profile.rubber_band_default()) && ob != OverscrollBehavior::None;
        let (pos, max, vp) = if is_y {
            (cy, max_y, vh)
        } else {
            (cx, max_x, vw)
        };
        let ax = self.scroll.physics.entries[idx].axis_mut(is_y);
        ax.sync_bounds(pos, max, vp, bounce, ob);
        ax.start_momentum(pos, vel);
        let (visual, clamped, _) = ax.step(t_rem, profile, false);
        let nx = self.scroll.physics.entries[idx].x.pos;
        let ny = self.scroll.physics.entries[idx].y.pos;
        if clamped {
            self.scroll.set_raw(anc, nx, ny);
            push_unique(&mut self.scroll.physics.step_clamped_scratch, anc);
        }
        if visual {
            push_unique(&mut self.scroll.physics.step_visual_scratch, anc);
        }
    }
}
