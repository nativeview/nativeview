//! Stage 3b of pointer resolution: the core gesture arena (`nativeview_engine::ext::gesture`).
//!
//! A primary touch / pen down opens an arena over its hit chain (innermost first): a Tap for the
//! hit, a ScrollDrag when a scroll container on the chain may pan under the effective
//! `touch-action` (intersected from the hit up to that container, CSS), a ContextMenu for the
//! nearest `ContextMenu` listener (long press), or a lone CapturePan for a
//! `capture_on_primary_down` owner (the eager winner: nothing takes it over). The mouse keeps W3C
//! click rules and opens no arena.
//!
//! A takeover winner ([`CoreRecognizer::takes_over`]) sends the app W3C `pointercancel` (+
//! `lostpointercapture`), drops the press's `:active`, and from then on owns the contact
//! ([`PointerOutcomeFlags::CONSUMED`]): a scroll drag feeds `apply_scroll_chain` with
//! `SmoothPixels { Started → Moved → Ended }` and ends with the arena's `VelocityTracker::DRAG`
//! release velocity (fling, paging, chaining and rubber band come from the
//! [`ScrollPhysicsEngine`](crate::ScrollPhysicsEngine)); a long press sends `ContextMenu` and goes
//! on scrubbing the menu it opened (`super::scrub`).
//! Long-press deadlines run on the frame clock ([`LaidOutScene::tick_gestures`],
//! [`LaidOutScene::gesture_demand`]).

use core::cell::Cell;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, InteractionEvent, MenuInput, NodeId, ScrollEvent, SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{ArenaDecision, CoreRecognizer, PointerArena};
use nativeview_engine::ext::input::takes_menu_request;
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, Scroll, TouchAction};

use super::arbitration::TakenBy;
use super::resolve::Emit;
use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::scene::{LaidOutScene, ScrollGestureEnd, ScrollInputKind, ScrollTouchPhase};
use crate::StoreLayoutEngine;

#[inline]
const fn ms(ts: TimestampUs) -> u64 {
    ts.0 / 1_000
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Installs the host's live OS gesture settings (resolved against `GESTURE_POLICY`): slop,
    /// long-press time, minimum fling velocity and the `PointerTable` capacity.
    pub fn set_gesture_settings(&mut self, settings: NvGestureSettings) {
        self.gesture = settings.resolved();
        self.interaction.pointers_mut().set_limit(self.gesture.max_pointers as usize);
        self.engine_settings(self.gesture);
    }

    /// Nodes `is_trigger` accepts ask for a context menu on a long press without listening to
    /// `ContextMenu`: a host that draws the menu of a table row (`nv.context_menu`) itself opens it
    /// for the event [`Self::tick_gestures`] emits.
    pub fn set_menu_trigger(&mut self, is_trigger: Option<fn(&NodeStore, NodeId) -> bool>) {
        self.menu_trigger = is_trigger;
    }

    /// The resolved gesture settings in effect.
    #[inline]
    pub fn gesture_settings(&self) -> NvGestureSettings {
        self.gesture
    }

    /// The frame the gesture arenas and the installed gesture engine need next (frame clock
    /// `now_ms`): `Idle` without a pending deadline, so an idle scene costs no frames.
    #[inline]
    pub fn gesture_demand(&self, now_ms: u64) -> TickDemand {
        self.engine_demand(now_ms, self.gestures.demand(now_ms))
    }

    /// Arms new long-press countdowns on the frame clock, ticks the installed gesture engine, then
    /// fires the due core deadlines, appending the takeover events (`pointercancel`,
    /// `ContextMenu`) to `out`. The engine goes first, like on every sample: an engine deadline
    /// due in the same frame as a core long press may cancel that menu or take the pointer.
    pub fn tick_gestures(&mut self, store: &NodeStore, surface: SurfaceId, now_ms: u64, out: &mut EventBatchBuf) -> PointerResolution {
        let mut r = PointerResolution::default();
        if self.gestures.is_empty() && self.gesture_engine.is_none() {
            return r;
        }
        self.gestures.arm(now_ms);
        self.tick_engine(store, surface, now_ms, out, &mut r);
        if self.gestures.is_empty() {
            return r;
        }
        let truncated = Cell::new(false);
        // A stationary finger may have been claimed by an app timer since its last
        // sample. Validate and settle the request before a pending menu can win.
        let (keys, count) = self.gestures.keys();
        for &key in &keys[..count] {
            let Some((at, timestamp)) = self.gestures.get(key).and_then(PointerArena::pending_hold_claim) else {
                continue;
            };
            let Some(slot) = self.interaction.pointers().get(key).filter(|s| s.claimed) else {
                continue;
            };
            let em = Emit { store, ev: None, surface, timestamp, at, key, primary: slot.primary,
                extra_emit: nativeview_abi::EventSet::EMPTY, truncated: &truncated };
            let _ = self.settle_app_capture(store, &em, out, &mut r);
        }
        while let Some((key, d, timestamp)) = self.gestures.fire_due(now_ms) {
            let (at, primary) = match (self.gestures.get(key), self.interaction.pointers().get(key)) {
                (Some(a), Some(s)) => (a.last(), s.primary),
                _ => continue,
            };
            let em = Emit { store, ev: None, surface, timestamp, at, key, primary, extra_emit: nativeview_abi::EventSet::EMPTY, truncated: &truncated };
            self.apply_arena_decision(store, &em, out, d, &mut r);
        }
        r.truncated |= truncated.get();
        r
    }

    /// A host gesture (drag and drop) takes active pointer `key` over: its core arena drops (a
    /// pending long press can no longer fire, a running scroll drag ends without momentum), W3C
    /// `pointercancel` (+ `lostpointercapture`) goes to its capture / down target, its press
    /// loses `:active`, and its later samples are swallowed ([`PointerOutcomeFlags::CONSUMED`])
    /// until it ends.
    pub fn take_over_pointer(
        &mut self,
        store: &NodeStore,
        key: PointerKey,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let mut r = PointerResolution::default();
        if self.gestures.end(key).is_some_and(|a| a.scrolling()) {
            self.end_cancelled_scroll(store, surface, timestamp, out, &mut r);
        }
        let truncated = Cell::new(false);
        if let Some(s) = self.interaction.pointers().get(key).copied() {
            let em = Emit { store, ev: None, surface, timestamp, at: s.last_xy, key, primary: s.primary, extra_emit: nativeview_abi::EventSet::EMPTY, truncated: &truncated };
            self.cancel_for_takeover(store, &em, out, &mut r, TakenBy::Host);
        }
        r.truncated = truncated.get();
        r
    }

    /// The takeover itself: the installed gesture engine told, `pointercancel` emitted, the slot
    /// blocked, `:active` dropped.
    pub(super) fn cancel_for_takeover(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
        by: TakenBy,
    ) {
        self.notify_takeover(em.key, by);
        r.outcome.insert(PointerOutcomeFlags::CONSUMED);
        self.emit_cancel(store, em, out);
        self.interaction.pointer_take_over(em.key);
        self.sync_tracker(store, r);
    }

    /// Opens the arena of a primary touch / pen down (see the module docs).
    pub(super) fn open_arena(&mut self, store: &NodeStore, p: &PointerProbe, primary: bool, owner: Option<NodeId>) {
        if !primary || p.key.kind == PointerType::Mouse || p.button != 0 {
            return;
        }
        let at = [p.x, p.y];
        let (ts, slop) = (p.timestamp, self.gesture.touch_slop_dp);
        if let Some(owner) = owner {
            if let Some(a) = self.gestures.begin(p.key, at, ts, slop, (false, false)) {
                a.add(CoreRecognizer::CapturePan, owner, 0);
                let _ = a.close();
            }
            return;
        }
        // Start from the deepest painted node so a scroll container (and any `touch-action` on its
        // non-interactive descendants) is found even when `p.hit` resolved to a listener on an
        // ancestor above the scroll container.
        let Some(hit) = p.painted.or(p.hit) else {
            return;
        };
        let (mut touch_action, mut scroll, mut menu) = (TouchAction::AUTO, None, None);
        for (rank, cur) in self.overlays.scroll_chain(store, hit).enumerate() {
            if scroll.is_none() {
                if let Some(i) = store.try_row::<Interaction>(cur) {
                    touch_action &= i.touch_action();
                }
                let (ax, ay) = self.scroll_axes_allow(store, cur);
                if ax || ay {
                    scroll = Some((cur, rank, touch_action.pan_axes(), ax && ay));
                }
            }
            if menu.is_none()
                && (takes_menu_request(store, cur, MenuInput::Touch)
                    || self.menu_trigger.is_some_and(|is_trigger| is_trigger(store, cur)))
            {
                menu = Some((cur, rank));
            }
            if scroll.is_some() && menu.is_some() {
                break;
            }
        }
        let scroll = scroll.filter(|&(_, _, (x, y), _)| x || y);
        let Some(a) = self.gestures.begin(p.key, at, ts, slop, scroll.map_or((false, false), |(_, _, pan, _)| pan)) else {
            return;
        };
        a.add(CoreRecognizer::Tap, hit, 0);
        if let Some((scroller, rank, _, two_d)) = scroll {
            // The scroller owns this recognizer even if its pressed row is recycled.
            a.add(CoreRecognizer::ScrollDrag, scroller, rank);
            if two_d {
                a.allow_free_pan();
            }
        }
        if let Some((node, rank)) = menu {
            a.add(CoreRecognizer::ContextMenu, node, rank);
            a.start_long_press(self.gesture.long_press_ms.0);
        }
        let _ = a.close();
    }

    /// Feeds a move to the pointer's open arena; `true` when it took the pointer over (the move
    /// is consumed: the app saw `pointercancel` instead).
    pub(super) fn arena_move(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) -> bool {
        let Some(arena) = self.gestures.get(p.key) else {
            return false;
        };
        let mut a = *arena;
        let d = a.on_move([p.x, p.y], p.timestamp, |dx, dy| {
            // The arena calls this once, for the allowed dominant axis at slop. An app can
            // further restrict touch-action while a hold is pending. Never retarget a drag
            // to a new hit, even when the pressed row was recycled before this move.
            let node = |kind| arena.members().iter().find(|m| m.kind == kind).map(|m| m.node);
            let Some(scroller) = node(CoreRecognizer::ScrollDrag) else {
                return false;
            };
            let hit = node(CoreRecognizer::Tap).filter(|&n| store.is_connected(n)).unwrap_or(scroller);
            let axis = if dx != 0.0 { TouchAction::PAN_X } else { TouchAction::PAN_Y };
            for id in self.overlays.scroll_chain(store, hit) {
                if store.try_row::<Interaction>(id).is_some_and(|i| !i.touch_action().contains(axis)) {
                    return false;
                }
                if id == scroller {
                    return self.scroll_chain_can_consume(store, scroller, dx, dy);
                }
            }
            false
        });
        self.store_arena(a);
        self.apply_arena_decision(store, em, out, d, r)
    }

    /// Feeds the release to the pointer's open arena and closes it (a rejected tap drops
    /// `:active`, so the release clicks nothing).
    pub(super) fn arena_up(&mut self, store: &NodeStore, p: &PointerProbe, r: &mut PointerResolution) {
        if let Some(mut a) = self.gestures.end(p.key)
            && a.on_up([p.x, p.y], p.timestamp).tap_rejected
        {
            let _ = self.interaction.clear_active_of(p.key);
            self.sync_tracker(store, r);
        }
    }

    /// Drops `key`'s arena (every arena for `NV_POINTER_ID_ALL`), cancelling a running scroll
    /// drag (no momentum).
    pub(crate) fn cancel_arenas(&mut self, store: &NodeStore, key: PointerKey, ts: TimestampUs) {
        let mut scrolling = false;
        if key.id == nativeview_abi::NV_POINTER_ID_ALL {
            let (keys, n) = self.interaction.pointers().keys();
            for k in &keys[..n] {
                scrolling |= self.gestures.end(*k).is_some_and(|a| a.scrolling());
            }
            self.gestures.clear();
        } else {
            scrolling = self.gestures.end(key).is_some_and(|a| a.scrolling());
        }
        if scrolling {
            let end = ScrollGestureEnd { cancelled: true, release_velocity: None };
            let _ = self.end_scroll_gesture(store, ms(ts), end);
        }
    }

    /// A sample of a pointer a core gesture owns: moves scroll, the release flings, everything
    /// else is swallowed.
    pub(super) fn drive_taken_over(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) {
        r.outcome.insert(PointerOutcomeFlags::CONSUMED);
        let Some(mut a) = self.gestures.get(p.key).copied() else {
            return;
        };
        let (at, ts) = ([p.x, p.y], ms(p.timestamp));
        let prev = a.last();
        let start = a.winner().map_or(NodeId::NULL, |m| m.node);
        match p.phase {
            InteractionEvent::PointerMove => {
                let _ = a.on_move(at, p.timestamp, |_, _| false);
                self.store_arena(a);
                if a.scrolling() {
                    let phase = ScrollTouchPhase::Moved;
                    self.scroll_drag(store, em, out, &a, start, (prev[0] - at[0], prev[1] - at[1]), phase, r);
                }
            }
            InteractionEvent::PointerUp | InteractionEvent::PointerCancel => {
                let _ = self.gestures.end(p.key);
                let _ = self.interaction.pointers_mut().end(p.key);
                if !a.scrolling() {
                    return;
                }
                let cancelled = p.phase == InteractionEvent::PointerCancel;
                if !cancelled {
                    let _ = a.on_up(at, p.timestamp);
                    self.scroll_drag(store, em, out, &a, start, (prev[0] - at[0], prev[1] - at[1]), ScrollTouchPhase::Moved, r);
                    // Multi-finger touch scroll handoff: if another unblocked contact of the same
                    // device kind is active inside the same scroll container, hand the drag over
                    // instead of stopping or flinging prematurely.
                    if let Some(next) = self.find_scroll_handoff(store, p.key.kind, start) {
                        let next_em = Emit {
                            store,
                            ev: None,
                            surface: em.surface,
                            timestamp: p.timestamp,
                            at: next.last_xy,
                            key: next.key,
                            primary: next.primary,
                            extra_emit: em.extra_emit,
                            truncated: em.truncated,
                        };
                        self.cancel_for_takeover(store, &next_em, out, r, TakenBy::Core(CoreRecognizer::ScrollDrag));
                        if self.gestures.insert_rekeyed(a, next.key, next.last_xy, p.timestamp) {
                            return;
                        }
                    }
                }
                let release_velocity = (!cancelled).then(|| self.release_velocity(&a, ts));
                let o = self.end_scroll_gesture(store, ts, ScrollGestureEnd { cancelled, release_velocity });
                self.note_scroll(store, em, out, o.any_visual_changed, o.active_physics, r);
            }
            _ => {}
        }
    }

    /// A free contact in the same scroller can continue the drag without a position jump.
    fn find_scroll_handoff(
        &self,
        store: &NodeStore,
        kind: PointerType,
        scroller: NodeId,
    ) -> Option<nativeview_engine::tracker::PointerSlot> {
        if !store.is_connected(scroller) || !self.is_scroll_container(store, scroller) {
            return None;
        }
        self.interaction
            .pointers()
            .iter()
            .find(|s| {
                s.key.kind == kind
                    && !s.blocked
                    && !s.claimed
                    && !self.gestures.get(s.key).is_some_and(|a| a.taken_over())
                    && !s.last_target.is_null()
                    && self.overlays.scroll_chain(store, s.last_target).any(|id| id == scroller)
            })
            .copied()
    }

    /// The content velocity of a finished drag: the finger's, reversed, on the allowed axes, and
    /// zero below the host's minimum fling velocity.
    fn release_velocity(&self, a: &PointerArena, ts_ms: u64) -> (f32, f32) {
        let (vx, vy) = a.velocity_at(ts_ms);
        let (px, py) = a.pan();
        let v = (if px { -vx } else { 0.0 }, if py { -vy } else { 0.0 });
        if v.0.hypot(v.1) < self.gesture.min_fling_dp_s { (0.0, 0.0) } else { v }
    }

    /// Applies an arena step: a rejected tap drops `:active`; a takeover winner cancels the
    /// app's pointer and starts its gesture. Returns whether the pointer was taken over.
    fn apply_arena_decision(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        d: ArenaDecision,
        r: &mut PointerResolution,
    ) -> bool {
        let Some(won) = d.won.filter(|m| m.kind.takes_over()) else {
            if d.tap_rejected {
                let _ = self.interaction.clear_active_of(em.key);
                self.sync_tracker(store, r);
            }
            return false;
        };
        self.cancel_for_takeover(store, em, out, r, TakenBy::Core(won.kind));
        let Some(a) = self.gestures.get(em.key).copied() else {
            return true;
        };
        match won.kind {
            CoreRecognizer::ContextMenu => {
                let source = em.menu_source(MenuInput::Touch);
                self.push_context_menu(store, out, em.surface, won.node, em.timestamp, em.at, source);
                self.begin_held_scrub(store, em, won.node);
            }
            CoreRecognizer::ScrollDrag => {
                // The content follows the finger from the slop on: the travel inside the slop
                // never scrolls, so the takeover does not jump.
                let (down, last) = (a.down(), a.last());
                let (fx, fy) = (last[0] - down[0], last[1] - down[1]);
                let len = fx.hypot(fy);
                let k = if len > 0.0 { (len - a.slop()).max(0.0) / len } else { 0.0 };
                self.scroll_drag(store, em, out, &a, won.node, (0.0, 0.0), ScrollTouchPhase::Started, r);
                self.scroll_drag(store, em, out, &a, won.node, (-fx * k, -fy * k), ScrollTouchPhase::Moved, r);
            }
            CoreRecognizer::Tap | CoreRecognizer::CapturePan => {}
        }
        true
    }

    /// One `SmoothPixels` step of a scroll drag from `start` (deltas outside the allowed pan
    /// axes dropped), reporting `Scroll` events for the containers it moved.
    #[allow(clippy::too_many_arguments)]
    fn scroll_drag(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        a: &PointerArena,
        start: NodeId,
        (dx, dy): (f32, f32),
        phase: ScrollTouchPhase,
        r: &mut PointerResolution,
    ) {
        let (px, py) = a.pan();
        let (dx, dy) = (if px { dx } else { 0.0 }, if py { dy } else { 0.0 });
        if phase == ScrollTouchPhase::Moved && dx == 0.0 && dy == 0.0 {
            return;
        }
        let kind = ScrollInputKind::SmoothPixels { phase, timestamp_ms: ms(em.timestamp) };
        let o = self.apply_scroll_chain(store, start, dx, dy, kind);
        self.note_scroll(store, em, out, o.any_visual_changed, o.active_physics, r);
    }

    fn note_scroll(
        &self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        visual: bool,
        animating: bool,
        r: &mut PointerResolution,
    ) {
        r.scrolled |= visual;
        r.animating = animating;
        self.push_scroll_events(store, em.surface, em.timestamp, self.last_scroll_chain_clamped_changed(), out);
    }

    /// Appends a `ScrollEvent::Scroll` (offset + content size) for every node of `nodes` that
    /// listens for it: the clamped changes of a scroll chain step
    /// ([`Self::last_scroll_chain_clamped_changed`]) or a physics step
    /// ([`Self::last_physics_clamped_changed`]).
    pub fn push_scroll_events(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        nodes: &[NodeId],
        out: &mut EventBatchBuf,
    ) {
        for &id in nodes {
            if store.try_row::<Scroll>(id).is_some_and(|s| s.listeners().contains(ScrollEvent::Scroll)) {
                let (x, y) = self.scroll.get(id);
                let (cw, ch) = self.scroll_content_size(store, id).unwrap_or_default();
                self.scroll.note_told(id, (x, y));
                out.push_scroll(nativeview_abi::ScrollEventInput { surface, node: id, timestamp, x, y, content_width: cw, content_height: ch });
            }
        }
    }

    /// Appends a [`ScrollEvent::Snap`] (settled offset + content size) for every node of `nodes`
    /// that subscribes to `ScrollEvent::Snap`, or for every node when `force_emit` is `true`
    /// (e.g. a pre-dispatch `InputInterceptor` watches `ScrollEvent::Snap`).
    pub fn push_scroll_snap_events(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        nodes: &[NodeId],
        force_emit: bool,
        out: &mut EventBatchBuf,
    ) {
        for &id in nodes {
            if !store.is_live(id) {
                continue;
            }
            let Some(scroll) = store.try_row::<Scroll>(id) else {
                continue;
            };
            if force_emit || scroll.listeners().contains(ScrollEvent::Snap) {
                let (x, y) = self.scroll.get(id);
                let (cw, ch) = self.scroll_content_size(store, id).unwrap_or_default();
                let item_index = self.active_scroll_snap_index(store, id);
                out.push_scroll_snap_at(
                    nativeview_abi::ScrollEventInput {
                        surface,
                        node: id,
                        timestamp,
                        x,
                        y,
                        content_width: cw,
                        content_height: ch,
                    },
                    item_index,
                );
            }
        }
    }

    #[inline]
    fn store_arena(&mut self, a: PointerArena) {
        if let Some(slot) = self.gestures.get_mut(a.key()) {
            *slot = a;
        }
    }
}
