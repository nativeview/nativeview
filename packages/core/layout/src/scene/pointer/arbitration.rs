//! Arbitration between an installed [`GestureEngine`] and the core gesture arenas (see the
//! `engine` module docs): the engine sees every raw sample first and its requests apply before
//! the core resolves the sample, so an engine takeover on a `Move` or `Up` beats the core's own
//! slop and release. Only a `Down`'s requests for the contact it opens wait until the core has
//! opened its slot and arena. Core takeovers are reported back to the engine.

use core::cell::Cell;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, EventSet, InteractionEvent, SurfaceId, TimestampUs, ValidatedEvent};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{CoreRecognizer, PointerSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::NodeStore;

use super::engine::{EngineRequests, GestureEngine, GestureEngineCx, PointerClaim};
use super::resolve::Emit;
use super::{PointerProbe, PointerResolution};
use crate::scene::{LaidOutScene, ScrollGestureEnd};
use crate::StoreLayoutEngine;

/// Who took a pointer from the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TakenBy {
    /// A core arena member won.
    Core(CoreRecognizer),
    /// A host gesture (drag and drop).
    Host,
    /// The installed gesture engine (it knows).
    Engine,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Installs `engine` as this surface's gesture recognizer suite (replacing any previous one),
    /// handing it the settings in effect.
    pub fn set_gesture_engine(&mut self, mut engine: Box<dyn GestureEngine>) {
        engine.set_settings(self.gesture);
        self.gesture_engine = Some(engine);
    }

    /// Removes the installed gesture engine, returning it.
    pub fn clear_gesture_engine(&mut self) -> Option<Box<dyn GestureEngine>> {
        self.gesture_engine.take()
    }

    /// The installed gesture engine.
    #[inline]
    pub fn gesture_engine(&self) -> Option<&dyn GestureEngine> {
        self.gesture_engine.as_deref()
    }

    /// Mutable access to the installed gesture engine.
    #[inline]
    pub fn gesture_engine_mut(&mut self) -> Option<&mut (dyn GestureEngine + 'static)> {
        self.gesture_engine.as_deref_mut()
    }

    /// Forwards new settings to the installed engine.
    pub(super) fn engine_settings(&mut self, settings: NvGestureSettings) {
        if let Some(e) = self.gesture_engine.as_mut() {
            e.set_settings(settings);
        }
    }

    /// The engine's frame demand merged into the core arenas' `demand`.
    pub(super) fn engine_demand(&self, now_ms: u64, demand: TickDemand) -> TickDemand {
        self.gesture_engine.as_ref().map_or(demand, |e| demand.merge(e.demand(now_ms)))
    }

    /// Feeds raw pointer sample `ev` (probed as `p`) to the installed engine and applies its
    /// requests before the core resolves the sample. Returns the requests a `Down` leaves for
    /// [`Self::finish_engine_requests`]. A contact the top-layer modal barrier blocked never
    /// reaches the engine.
    pub(super) fn engine_on_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) -> Option<EngineRequests> {
        let engine = self.gesture_engine.as_mut()?;
        let pointers = self.interaction.pointers();
        let slot = pointers.get(p.key);
        let barred = if p.phase == InteractionEvent::PointerDown {
            p.press.is_some_and(|t| t.modal_barrier)
        } else {
            slot.is_some_and(|s| s.blocked && !s.consumed)
        };
        if barred {
            return None;
        }
        let primary = slot.map_or_else(|| pointers.would_be_primary(p.key), |s| s.primary);
        let sample = PointerSample::from_event(ev, primary)?;
        let mut cx = GestureEngineCx::new(store, ev.surface(), self.gesture, self.viewport, &self.gestures);
        cx.hit = p.hit;
        cx.painted = p.engine_painted;
        engine.on_pointer(&mut cx, &sample, out);
        let requests = cx.requests;
        if requests.is_empty() {
            return None;
        }
        let opening = (p.phase == InteractionEvent::PointerDown).then_some(p.key);
        self.apply_engine_cancels(store, ev.surface(), p.timestamp, &requests, out, r);
        self.apply_engine_claims(store, ev.surface(), &requests, |k| Some(k) != opening, out, r);
        opening.map(|_| requests)
    }

    /// The requests of a `Down` once the core opened its slot and arena: the cancels again (they
    /// reach the new arena), then any claim on the new contact.
    pub(super) fn finish_engine_requests(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        p: &PointerProbe,
        requests: Option<EngineRequests>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        if let Some(requests) = requests {
            self.apply_engine_cancels(store, surface, p.timestamp, &requests, out, r);
            self.apply_engine_claims(store, surface, &requests, |k| k == p.key, out, r);
        }
    }

    /// Runs the installed engine's due deadlines on the frame clock and applies its requests.
    pub(super) fn tick_engine(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        now_ms: u64,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let Some(engine) = self.gesture_engine.as_mut() else {
            return;
        };
        let mut cx = GestureEngineCx::new(store, surface, self.gesture, self.viewport, &self.gestures);
        engine.tick(&mut cx, now_ms, out);
        let requests = cx.requests;
        self.apply_engine_requests(store, surface, TimestampUs(now_ms.saturating_mul(1_000)), &requests, out, r);
    }

    /// Applies requests an engine left outside a pointer sample (a tick, a trackpad sample).
    pub(super) fn apply_engine_requests(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        ts: TimestampUs,
        requests: &EngineRequests,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        if !requests.is_empty() {
            self.apply_engine_cancels(store, surface, ts, requests, out, r);
            self.apply_engine_claims(store, surface, requests, |_| true, out, r);
        }
    }

    /// Reports a takeover to the installed engine (unless the engine took the pointer itself).
    pub(super) fn notify_takeover(&mut self, key: PointerKey, by: TakenBy) {
        let by = match by {
            TakenBy::Core(kind) => Some(kind),
            TakenBy::Host => None,
            TakenBy::Engine => return,
        };
        if let Some(e) = self.gesture_engine.as_mut() {
            e.on_core_takeover(key, by);
        }
    }

    /// Scroll drags yield (pending ones reject, running ones end without momentum).
    fn apply_engine_cancels(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        ts: TimestampUs,
        req: &EngineRequests,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        if !req.cancel_scroll {
            return;
        }
        let mut ended_scroll = false;
        let (keys, n) = self.gestures.keys();
        for &key in &keys[..n] {
            if let Some(arena) = self.gestures.get_mut(key) {
                if arena.scrolling() {
                    // The pointer stays blocked (the app saw `pointercancel`) until it ends.
                    ended_scroll |= self.gestures.end(key).is_some();
                } else {
                    let _ = arena.reject_kind(CoreRecognizer::ScrollDrag);
                }
            }
        }
        if ended_scroll {
            self.end_cancelled_scroll(store, surface, ts, out, r);
        }
    }

    /// A recognized app drag owns the contact without cancelling its pointer stream.
    /// No pending scroll, long press or synthetic click may follow it.
    pub(super) fn accept_app_drag(&mut self, store: &NodeStore, key: PointerKey, r: &mut PointerResolution) {
        if self.gestures.get(key).is_some_and(|a| a.taken_over()) {
            return;
        }
        let _ = self.gestures.end(key);
        if self.interaction.active_key() == Some(key) {
            self.interaction.reset_click_count();
            let _ = self.interaction.clear_active_of(key);
            self.sync_tracker(store, r);
        }
    }

    /// Apply the strongest request for each selected pointer. Only an engine takeover
    /// blocks the contact and dispatches `pointercancel` to the app.
    fn apply_engine_claims(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        req: &EngineRequests,
        take: impl Fn(PointerKey) -> bool,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let truncated = Cell::new(false);
        for &(key, claim) in req.claims().iter().filter(|(k, _)| take(*k)) {
            let timestamp = match claim {
                PointerClaim::CancelMenu => {
                    if let Some(arena) = self.gestures.get_mut(key) {
                        let _ = arena.reject_kind(CoreRecognizer::ContextMenu);
                    }
                    continue;
                }
                PointerClaim::AppDrag => {
                    self.accept_app_drag(store, key, r);
                    continue;
                }
                PointerClaim::TakeOver(timestamp) => timestamp,
            };
            if self.gestures.end(key).is_some_and(|a| a.scrolling()) {
                self.end_cancelled_scroll(store, surface, timestamp, out, r);
            }
            let Some(s) = self.interaction.pointers().get(key).copied() else {
                continue;
            };
            if s.blocked {
                continue;
            }
            let em = Emit { store, ev: None, surface, timestamp, at: s.last_xy, key, primary: s.primary, extra_emit: EventSet::EMPTY, truncated: &truncated };
            self.cancel_for_takeover(store, &em, out, r, TakenBy::Engine);
        }
        r.truncated |= truncated.get();
    }

    /// Ends the running scroll drag without momentum (its arena already dropped), reporting the
    /// containers whose clamped offset it moved.
    pub(super) fn end_cancelled_scroll(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        ts: TimestampUs,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let end = ScrollGestureEnd { cancelled: true, release_velocity: None };
        let o = self.end_scroll_gesture(store, ts.0 / 1_000, end);
        r.scrolled |= o.any_visual_changed;
        r.animating |= o.active_physics;
        self.push_scroll_events(store, surface, ts, self.last_scroll_chain_clamped_changed(), out);
    }

    /// The core half of [`Self::apply_pointer_with_overrides`]: a pointer a core gesture took
    /// over drives it; any other sample runs the tracker.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_core_sample(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        extra_emit: EventSet<InteractionEvent>,
        truncated: &Cell<bool>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        if self.gestures.get(p.key).is_some_and(|a| a.taken_over()) {
            if p.phase != InteractionEvent::PointerDown {
                let primary = self.interaction.pointers().get(p.key).is_some_and(|s| s.primary);
                let em = Emit::sample(store, ev, p.key, primary, extra_emit, truncated);
                self.drive_held_scrub(store, &em, out, p, r);
                self.drive_taken_over(store, &em, out, p, r);
                return;
            }
            // The host lost the taken-over contact's end: drop it before the new contact.
            self.cancel_arenas(store, p.key, p.timestamp);
            let _ = self.interaction.pointers_mut().end(p.key);
        } else if self.scrub_trigger.is_some()
            && self.interaction.scrub().owns(p.key)
            && p.phase != InteractionEvent::PointerDown
        {
            let primary = self.interaction.pointers().get(p.key).is_some_and(|s| s.primary);
            let em = Emit::sample(store, ev, p.key, primary, extra_emit, truncated);
            self.drive_secondary_held_scrub(store, &em, out, p, r);
            return;
        }
        let em = Emit::sample(store, ev, p.key, true, extra_emit, truncated);
        if self.apply_sample(store, &em, out, p, r) {
            self.sync_tracker(store, r);
        }
    }
}
