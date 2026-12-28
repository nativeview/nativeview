//! Nested scroll chaining (`OverscrollBehavior::{Auto, Contain, None}`), per-axis `Scroll::axes`
//! enforcement, top-layer isolation, and zero-allocation delegation to the active
//! [`ScrollPhysicsEngine`].

use std::cell::Cell;

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{OverscrollBehavior, Scroll};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::{LaidOutScene, cascade_of};
use super::bounds_cache::ScrollBoundsCache;
use super::engine::{
    ScrollAxis, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollGestureEnd,
    ScrollInputKind, ScrollTimestampMs, ScrollTouchPhase,
};
use super::extent::compute_scroll_content_size_rtl;
use super::ScrollChainOutcome;

/// Appends `id` to `buf` if not already present (O(n) deduplication for tiny dirty lists).
#[inline]
pub fn push_unique_node(buf: &mut Vec<NodeId>, id: NodeId) {
    if !buf.contains(&id) {
        buf.push(id);
    }
}

#[derive(Clone, Copy)]
struct AutoOverscrollTarget {
    node: NodeId,
    viewport: (f32, f32),
    offset: (f32, f32),
    max_offset: (f32, f32),
    allow_axes: (bool, bool),
    overscroll_behavior: (OverscrollBehavior, OverscrollBehavior),
    bounce_requested: bool,
}

impl AutoOverscrollTarget {
    #[inline]
    fn as_ctx<'a>(&self, store: &'a NodeStore) -> ScrollContainerCtx<'a> {
        ScrollContainerCtx {
            store,
            node: self.node,
            viewport: self.viewport,
            offset: self.offset,
            max_offset: self.max_offset,
            allow_axes: self.allow_axes,
            overscroll_behavior: self.overscroll_behavior,
            bounce_requested: self.bounce_requested,
        }
    }
}

pub(crate) struct SceneScrollBounds<'a, L: StoreLayoutEngine> {
    pub(crate) layout: &'a L,
    pub(crate) interaction: &'a nativeview_engine::InteractionTracker,
    pub(crate) overlays: &'a super::super::OverlayState,
    pub(crate) bounds_cache: &'a Cell<ScrollBoundsCache>,
}

impl<L: StoreLayoutEngine> ScrollBoundsLookup for SceneScrollBounds<'_, L> {
    fn scroll_bounds(&self, store: &NodeStore, id: NodeId) -> Option<(f32, f32, f32, f32)> {
        let rect = self.layout.layout_of(id)?;
        let cascade = cascade_of(self.layout, self.interaction);
        let resp_epoch = self.layout.responsive_epoch();
        let mut cache = self.bounds_cache.take();
        let (cw, ch) = if let Some(hit) = cache.get(store, resp_epoch, id) {
            hit
        } else {
            let computed = compute_scroll_content_size_rtl(
                store,
                |n| self.layout.layout_of(n),
                |n| cascade.display(store, n),
                id,
                cascade.is_rtl(store, id),
            );
            match computed {
                Some(sz) => {
                    cache.insert(store, resp_epoch, id, sz);
                    sz
                }
                None => {
                    cache.record_miss();
                    (rect.width, rect.height)
                }
            }
        };
        self.bounds_cache.set(cache);
        let (allow_x, allow_y) = cascade.scroll_axes_allow(store, id);
        let max_x = if allow_x {
            (cw - rect.width).max(0.0)
        } else {
            0.0
        };
        let max_y = if allow_y {
            (ch - rect.height).max(0.0)
        } else {
            0.0
        };
        Some((rect.width.max(1.0), rect.height.max(1.0), max_x, max_y))
    }

    #[inline]
    fn scroll_axes_allow(&self, store: &NodeStore, id: NodeId) -> (bool, bool) {
        cascade_of(self.layout, self.interaction).scroll_axes_allow(store, id)
    }

    #[inline]
    fn is_rtl(&self, store: &NodeStore, node: NodeId) -> bool {
        cascade_of(self.layout, self.interaction).is_rtl(store, node)
    }

    #[inline]
    fn is_top_layer_boundary(&self, node: NodeId) -> bool {
        self.overlays.get(node).is_some()
    }

    fn resolve_item_snap(
        &self,
        store: &NodeStore,
        node: NodeId,
        axis: ScrollAxis,
        current_offset: f32,
        projected_offset: f32,
        velocity: f32,
    ) -> Option<super::snap::ResolvedSnapTarget> {
        let (_, _, max_x, max_y) = self.scroll_bounds(store, node)?;
        let cascade = cascade_of(self.layout, self.interaction);
        let is_rtl = cascade.is_rtl(store, node);
        let max_scroll = match axis {
            ScrollAxis::X => max_x,
            ScrollAxis::Y => max_y,
        };
        super::snap::resolve_scene_axis_snap(
            store,
            |n| self.layout.layout_of(n),
            cascade,
            is_rtl,
            node,
            axis,
            current_offset,
            projected_offset,
            velocity,
            max_scroll,
        )
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Walks from `start` up through ancestor `Scroll` containers to `NodeId::ROOT`, enforcing
    /// `Scroll::axes`, per-axis `OverscrollBehavior::{Auto, Contain, None}`, and top-layer
    /// containment, and delegating per-axis consumption, overscroll, wheel smoothing, and gesture
    /// transitions to the active [`crate::ScrollPhysicsEngine`] (0 steady-state allocs).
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

        let (is_smooth_px, touch_phase, now_ms) = match kind {
            ScrollInputKind::SmoothPixels {
                phase,
                timestamp_ms,
            } => (true, phase, ScrollTimestampMs::new(timestamp_ms)),
            _ => (false, ScrollTouchPhase::None, ScrollTimestampMs::new(0)),
        };

        let mut effective_start = start;
        let inert_start = self.is_inert_under_modal(store, effective_start);
        if inert_start {
            if is_smooth_px
                && matches!(
                    touch_phase,
                    ScrollTouchPhase::Moved | ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled
                )
                && self.scroll_physics.latched_target().is_some()
            {
                let end = ScrollGestureEnd {
                    cancelled: true,
                    release_velocity: None,
                };
                self.finish_scroll_gesture(store, now_ms, end);
            }
            return ScrollChainOutcome {
                consumed_x: false,
                consumed_y: false,
                any_visual_changed: !self.scroll.chain_changed_scratch.is_empty(),
                any_clamped_changed: !self.scroll.chain_clamped_scratch.is_empty(),
                active_physics: self.scroll_physics.has_active(),
            };
        }
        if is_smooth_px {
            match touch_phase {
                ScrollTouchPhase::Started => {
                    let bounds = SceneScrollBounds {
                        layout: &self.layout,
                        interaction: &self.interaction,
                        overlays: &self.overlays,
                        bounds_cache: &self.scroll_bounds_cache,
                    };
                    self.scroll_physics
                        .on_gesture_start(store, &bounds, start, now_ms);
                }
                ScrollTouchPhase::Moved | ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled => {
                    if let Some(latched) = self.scroll_physics.latched_target() {
                        if !store.is_live(latched) || self.is_inert_under_modal(store, latched) {
                            // Even when `start` itself is inside a newly opened modal, release any
                            // latched gesture behind the modal so it springs back immediately.
                            self.finish_scroll_gesture(
                                store,
                                now_ms,
                                ScrollGestureEnd {
                                    cancelled: true,
                                    release_velocity: None,
                                },
                            );
                        } else {
                            let (ax, ay) = self.scroll_axes_allow(store, latched);
                            if ax || ay {
                                effective_start = latched;
                            }
                        }
                    }
                }
                ScrollTouchPhase::None => {}
            }
        }

        let mut rem_x = dx;
        let mut rem_y = dy;
        let mut consumed_x = false;
        let mut consumed_y = false;
        let mut last_auto_x: Option<AutoOverscrollTarget> = None;
        let mut last_auto_y: Option<AutoOverscrollTarget> = None;

        let mut cur = Some(effective_start);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(id) = cur else {
                break;
            };
            if rem_x.abs() <= 1e-4 && rem_y.abs() <= 1e-4 {
                break;
            }
            let allow_axes = if store.is_live(id) {
                self.scroll_axes_allow(store, id)
            } else {
                (false, false)
            };
            if (allow_axes.0 || allow_axes.1)
                && let Some((vw, vh, max_x, max_y)) = self.scroll_bounds(store, id)
            {
                let sc = store.try_row::<Scroll>(id);
                let overscroll_behavior = sc.map_or(
                    (
                        nativeview_tables::tables::OverscrollBehavior::Auto,
                        nativeview_tables::tables::OverscrollBehavior::Auto,
                    ),
                    |s| (s.overscroll_behavior_x(), s.overscroll_behavior_y()),
                );
                let bounce_requested = sc.is_some_and(|s| s.bounce());
                let offset = self.scroll.get(id);
                let ctx = ScrollContainerCtx {
                    store,
                    node: id,
                    viewport: (vw, vh),
                    offset,
                    max_offset: (max_x, max_y),
                    allow_axes,
                    overscroll_behavior,
                    bounce_requested,
                };
                let mut res = ScrollDeltaResult {
                    next_offset: offset,
                    remaining: (rem_x, rem_y),
                    ..Default::default()
                };
                let is_rtl = self.style_cascade().is_rtl(store, id);
                self.scroll_physics
                    .on_scroll_delta_with_rtl(&ctx, rem_x, rem_y, kind, is_rtl, &mut res);

                if res.clamped_changed {
                    self.scroll.set_raw(id, res.next_offset.0, res.next_offset.1);
                    push_unique_node(&mut self.scroll.chain_clamped_scratch, id);
                }
                if res.visual_changed {
                    push_unique_node(&mut self.scroll.chain_changed_scratch, id);
                }
                if res.auto_overscroll_x {
                    last_auto_x = Some(AutoOverscrollTarget {
                        node: id,
                        viewport: (vw, vh),
                        offset: res.next_offset,
                        max_offset: (max_x, max_y),
                        allow_axes,
                        overscroll_behavior,
                        bounce_requested,
                    });
                }
                if res.auto_overscroll_y {
                    last_auto_y = Some(AutoOverscrollTarget {
                        node: id,
                        viewport: (vw, vh),
                        offset: res.next_offset,
                        max_offset: (max_x, max_y),
                        allow_axes,
                        overscroll_behavior,
                        bounce_requested,
                    });
                }
                consumed_x |= res.consumed_x;
                consumed_y |= res.consumed_y;
                rem_x = res.remaining.0;
                rem_y = res.remaining.1;
            }
            // Stop chaining at any open top-layer overlay root so scrolling inside a dialog or
            // popover never leaks out into a background DOM ancestor scroll container.
            if self.overlays.get(id).is_some() {
                break;
            }
            cur = store.parent(id).filter(|&p| p != id);
        }

        if is_smooth_px {
            if rem_x.abs() > 1e-4
                && let Some(target) = last_auto_x
            {
                let target_rtl = self.style_cascade().is_rtl(store, target.node);
                if self.scroll_physics.on_outermost_overscroll_with_rtl(
                    &target.as_ctx(store),
                    ScrollAxis::X,
                    rem_x,
                    kind,
                    target_rtl,
                ) {
                    push_unique_node(&mut self.scroll.chain_changed_scratch, target.node);
                }
            }
            if rem_y.abs() > 1e-4
                && let Some(target) = last_auto_y
                && self.scroll_physics.on_outermost_overscroll_with_rtl(
                    &target.as_ctx(store),
                    ScrollAxis::Y,
                    rem_y,
                    kind,
                    false,
                )
            {
                push_unique_node(&mut self.scroll.chain_changed_scratch, target.node);
            }

            match touch_phase {
                ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled => {
                    let end = ScrollGestureEnd {
                        cancelled: touch_phase == ScrollTouchPhase::Cancelled,
                        release_velocity: None,
                    };
                    self.finish_scroll_gesture(store, now_ms, end);
                }
                ScrollTouchPhase::Moved => {
                    self.scroll_physics.on_gesture_move(now_ms);
                }
                ScrollTouchPhase::Started | ScrollTouchPhase::None => {}
            }
        }

        ScrollChainOutcome {
            consumed_x,
            consumed_y,
            any_visual_changed: !self.scroll.chain_changed_scratch.is_empty(),
            any_clamped_changed: !self.scroll.chain_clamped_scratch.is_empty(),
            active_physics: self.scroll_physics.has_active(),
        }
    }

    /// Ends the latched phased gesture (`on_gesture_end`), appending its immediate changes to the
    /// chain's changed / clamped lists and draining any immediately settled snap targets into
    /// [`Self::last_physics_snapped_nodes`].
    fn finish_scroll_gesture(&mut self, store: &NodeStore, now_ms: ScrollTimestampMs, end: ScrollGestureEnd) {
        let mut out_visual = std::mem::take(&mut self.scroll.chain_changed_scratch);
        let mut out_clamped = std::mem::take(&mut self.scroll.chain_clamped_scratch);
        let bounds = SceneScrollBounds {
            layout: &self.layout,
            interaction: &self.interaction,
            overlays: &self.overlays,
            bounds_cache: &self.scroll_bounds_cache,
        };
        self.scroll_physics.on_gesture_end(
            store,
            &bounds,
            &mut self.scroll,
            now_ms,
            end,
            &mut out_visual,
            &mut out_clamped,
        );
        self.scroll.chain_changed_scratch = out_visual;
        self.scroll.chain_clamped_scratch = out_clamped;
        self.scroll_physics
            .take_snapped_nodes(&mut self.scroll.step_snapped_scratch);
    }

    /// Pending nodes whose scroll-snap target settled since the last explicit
    /// [`Self::clear_physics_snapped_nodes`] drain (append-only, deduplicated across
    /// `step_scroll_physics`, `apply_scroll_chain`, `end_scroll_gesture`, and
    /// `set_scroll_reduced_motion`).
    #[inline]
    pub fn last_physics_snapped_nodes(&self) -> &[NodeId] {
        &self.scroll.step_snapped_scratch
    }

    /// Clears [`Self::last_physics_snapped_nodes`] after a host drains its pending snap events.
    #[inline]
    pub fn clear_physics_snapped_nodes(&mut self) {
        self.scroll.step_snapped_scratch.clear();
    }

    /// Ends a core touch scroll drag (the gesture arena's `ScrollDrag`) with its release
    /// velocity: fling, paging and rubber-band return come from the [`crate::ScrollPhysicsEngine`]. The
    /// changed / clamped lists are the chain's ([`Self::last_scroll_chain_changed`]).
    pub fn end_scroll_gesture(&mut self, store: &NodeStore, timestamp_ms: u64, end: ScrollGestureEnd) -> ScrollChainOutcome {
        self.scroll.chain_changed_scratch.clear();
        self.scroll.chain_clamped_scratch.clear();
        self.finish_scroll_gesture(store, ScrollTimestampMs::new(timestamp_ms), end);
        ScrollChainOutcome {
            consumed_x: false,
            consumed_y: false,
            any_visual_changed: !self.scroll.chain_changed_scratch.is_empty(),
            any_clamped_changed: !self.scroll.chain_clamped_scratch.is_empty(),
            active_physics: self.scroll_physics.has_active(),
        }
    }

    /// Whether a scroll delta `(dx, dy)` starting at `start` would move any container of its
    /// scroll chain (or stretch a bouncing one), walking the same ancestors as
    /// [`Self::apply_scroll_chain`]: `Scroll::axes`, per-axis `overscroll-behavior` (`contain` /
    /// `none` keep the delta, so the container counts as consuming), and top-layer isolation.
    /// Pure: the gesture arena asks it once at the slop.
    pub fn scroll_chain_can_consume(&self, store: &NodeStore, start: NodeId, dx: f32, dy: f32) -> bool {
        if self.is_inert_under_modal(store, start) {
            return false;
        }
        let wants = |d: f32, offset: f32, lo: f32, hi: f32| {
            (d > 1e-4 && offset < hi - 1e-3) || (d < -1e-4 && offset > lo + 1e-3)
        };
        let mut cur = Some(start);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(id) = cur else {
                break;
            };
            if store.is_live(id)
                && let Some((_, _, max_x, max_y)) = self.scroll_bounds(store, id)
            {
                let (ax, ay) = self.scroll_axes_allow(store, id);
                if ax || ay {
                    let (ox, oy) = self.scroll.get(id);
                    let (lo_x, hi_x) = if self.style_cascade().is_rtl(store, id) {
                        (-max_x, 0.0)
                    } else {
                        (0.0, max_x)
                    };
                    if (ax && wants(dx, ox, lo_x, hi_x)) || (ay && wants(dy, oy, 0.0, max_y)) {
                        return true;
                    }
                    let (ob_x, ob_y, bounce) = match store.try_row::<Scroll>(id) {
                        Some(sc) => (
                            sc.overscroll_behavior_x(),
                            sc.overscroll_behavior_y(),
                            sc.bounce(),
                        ),
                        None => (OverscrollBehavior::Auto, OverscrollBehavior::Auto, false),
                    };
                    let keeps = |b: OverscrollBehavior| b != OverscrollBehavior::Auto;
                    if (dx.abs() > 1e-4 && ax && (keeps(ob_x) || (bounce && max_x > 1e-3)))
                        || (dy.abs() > 1e-4 && ay && (keeps(ob_y) || (bounce && max_y > 1e-3)))
                    {
                        return true;
                    }
                }
            }
            if self.overlays.get(id).is_some() {
                break;
            }
            cur = store.parent(id).filter(|&p| p != id);
        }
        false
    }

    /// Advances all active scroll animations in the installed [`crate::ScrollPhysicsEngine`] by `dt_s`
    /// seconds with zero steady-state allocations. Returns `(still_active, any_visual_changed)`.
    pub fn step_scroll_physics(&mut self, store: &NodeStore, dt_s: f32) -> (bool, bool) {
        self.scroll.step_visual_scratch.clear();
        self.scroll.step_clamped_scratch.clear();
        if dt_s <= 0.0 || !dt_s.is_finite() || !self.scroll_physics.has_active() {
            return (self.scroll_physics.has_active(), false);
        }
        let mut out_visual = std::mem::take(&mut self.scroll.step_visual_scratch);
        let mut out_clamped = std::mem::take(&mut self.scroll.step_clamped_scratch);
        let bounds = SceneScrollBounds {
            layout: &self.layout,
            interaction: &self.interaction,
            overlays: &self.overlays,
            bounds_cache: &self.scroll_bounds_cache,
        };
        let still_active = self.scroll_physics.step(
            store,
            &bounds,
            &mut self.scroll,
            dt_s,
            &mut out_visual,
            &mut out_clamped,
        );
        let any_visual = !out_visual.is_empty();
        self.scroll.step_visual_scratch = out_visual;
        self.scroll.step_clamped_scratch = out_clamped;
        self.scroll_physics
            .take_snapped_nodes(&mut self.scroll.step_snapped_scratch);
        (still_active, any_visual)
    }
}
