//! Arbitration between an installed [`GestureEngine`] and the core gesture arenas (see the
//! `engine` module docs): the engine sees every raw sample first, its cancel requests apply
//! before the core resolves the sample (and again to the arena a `Down` opens), its takeovers
//! after; core takeovers are reported back to it.

use core::cell::Cell;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, EventSet, InteractionEvent, SurfaceId, TimestampUs, ValidatedEvent};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{CoreRecognizer, PointerSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::NodeStore;

use super::engine::{EngineRequests, GestureEngine, GestureEngineCx};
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
    /// cancel requests before the core resolves the sample. A press the top-layer modal barrier
    /// swallows never reaches the engine.
    pub(super) fn engine_on_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) -> Option<EngineRequests> {
        let engine = self.gesture_engine.as_mut()?;
        if p.press.is_some_and(|t| t.modal_barrier) {
            return None;
        }
        let pointers = self.interaction.pointers();
        let primary = pointers.get(p.key).map_or_else(|| pointers.would_be_primary(p.key), |s| s.primary);
        let sample = PointerSample::from_event(ev, primary)?;
        let mut cx = GestureEngineCx::new(store, ev.surface(), self.gesture, &self.gestures);
        cx.hit = p.hit;
        cx.painted = p.painted;
        engine.on_pointer(&mut cx, &sample, out);
        let requests = cx.requests;
        if requests.is_empty() {
            return None;
        }
        self.apply_engine_cancels(store, p.timestamp, &requests, r);
        Some(requests)
    }

    /// The engine requests left after the core resolved the sample: the cancels again (a `Down`
    /// opened its arena meanwhile), then the takeovers.
    pub(super) fn finish_engine_requests(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        p: &PointerProbe,
        requests: Option<EngineRequests>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let Some(requests) = requests else {
            return;
        };
        if p.phase == InteractionEvent::PointerDown {
            self.apply_engine_cancels(store, p.timestamp, &requests, r);
        }
        self.apply_engine_take_overs(store, surface, &requests, out, r);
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
        let mut cx = GestureEngineCx::new(store, surface, self.gesture, &self.gestures);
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
            self.apply_engine_cancels(store, ts, requests, r);
            self.apply_engine_take_overs(store, surface, requests, out, r);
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

    /// Scroll drags yield (pending ones reject, running ones end without momentum) and the named
    /// pointers' pending long-press menus reject.
    fn apply_engine_cancels(&mut self, store: &NodeStore, ts: TimestampUs, req: &EngineRequests, r: &mut PointerResolution) {
        let mut ended_scroll = false;
        let (keys, n) = self.gestures.keys();
        for &key in &keys[..n] {
            let scrolling = self.gestures.get(key).is_some_and(|a| a.scrolling());
            let mut d = Default::default();
            if req.cancel_scroll && scrolling {
                // The pointer stays blocked (the app saw `pointercancel`) until it ends.
                ended_scroll |= self.gestures.end(key).is_some();
            } else if let Some(a) = self.gestures.get_mut(key) {
                if req.cancel_scroll {
                    d = a.reject_kind(CoreRecognizer::ScrollDrag);
                }
                if req.cancelled_menus().contains(&key) {
                    let m = a.reject_kind(CoreRecognizer::ContextMenu);
                    d.tap_rejected |= m.tap_rejected;
                }
            }
            if d.tap_rejected {
                let _ = self.interaction.clear_active_of(key);
                self.sync_tracker(store, r);
            }
        }
        if ended_scroll {
            let end = ScrollGestureEnd { cancelled: true, release_velocity: None };
            let o = self.end_scroll_gesture(store, ts.0 / 1_000, end);
            r.scrolled |= o.any_visual_changed;
            r.animating = o.active_physics;
        }
    }

    /// The engine owns the requested pointers: their core arenas drop (a running scroll drag
    /// ends without momentum) and the app gets `pointercancel`.
    fn apply_engine_take_overs(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        req: &EngineRequests,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let truncated = Cell::new(false);
        for &(key, timestamp) in req.take_overs() {
            if self.gestures.end(key).is_some_and(|a| a.scrolling()) {
                let end = ScrollGestureEnd { cancelled: true, release_velocity: None };
                let o = self.end_scroll_gesture(store, timestamp.0 / 1_000, end);
                r.scrolled |= o.any_visual_changed;
                r.animating = o.active_physics;
            }
            let Some(s) = self.interaction.pointers().get(key).copied() else {
                continue;
            };
            if s.blocked {
                continue;
            }
            let em = Emit { store, ev: None, surface, timestamp, at: s.last_xy, key, primary: s.primary, extra_emit: EventSet::EMPTY, truncated: &truncated };
            let _ = self.cancel_for_takeover(store, &em, out, r, TakenBy::Engine);
        }
        r.truncated |= truncated.get();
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
                self.drive_taken_over(store, &Emit::sample(store, ev, p.key, primary, extra_emit, truncated), out, p, r);
                return;
            }
            // The host lost the taken-over contact's end: drop it before the new contact.
            self.cancel_arenas(store, p.key, p.timestamp);
            let _ = self.interaction.pointers_mut().end(p.key);
        }
        let em = Emit::sample(store, ev, p.key, true, extra_emit, truncated);
        if self.apply_sample(store, &em, out, p, r) {
            self.sync_tracker(store, r);
        }
    }
}
