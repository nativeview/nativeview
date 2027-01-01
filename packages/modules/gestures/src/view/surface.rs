//! The per-`ReactiveSurface` gesture registry ([`ViewGestures`]): every node's attached
//! gestures (merged into one `nv.gesture` row), their callbacks by recognizer slot, the
//! automatic `touch-action`, and callback dispatch for both engine placements:
//!
//! - **Stage 2** (an engine in the host scene: `RuntimeGestureEngine`, the web host): its
//!   `NV_TABLE_GESTURE` events reach each gesture node's raw listeners.
//! - **Stage 3** (a host without one): [`ViewGestures::on_input`] feeds the targeted pointer and
//!   trackpad events the gesture nodes subscribe to into a surface-local
//!   [`GestureEngineState`], and [`ViewGestures::on_frame`] runs its deadlines on the host's
//!   frame clock (`ReactiveSurface::tick`) — unless a host engine runs on this thread
//!   ([`host_engine_installed`]); the first Stage 2 event also switches it off for good (an app
//!   in its own dynamic library sees no host marker), so no callback fires twice.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NV_POINTER_ID_ALL, NodeId, NvGesturePhase, SurfaceId,
    TimestampUs, ValidatedEvent,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::PointerPhase;
use nativeview_engine::ext::input::Disposition;
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey};
use nativeview_interop::traits::{ContainerSize, ReactiveTraitStore, use_trait_store};
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, in_scope, is_scope_alive, is_scope_faulted, throw_error,
};
use nativeview_store::{NodeSlotTable, NodeStore, Transaction};
use nativeview_view::{ContactNotice, EventCx, ViewInputCtx};

pub(crate) use super::attached::Needs;
use super::attached::{
    ActiveContact, AttachedGestures, Entry, Sample, ViewHost, finalize, needs_of, sample_of,
};
use super::gesture::Gesture;
use super::handlers::terminal;
use crate::compose::TreePriority;
use crate::engine::{
    GestureCommandQueue, GestureEngineState, GestureStateManager, Notice, Said, host_engine_installed,
};
use crate::events::GestureEvent;

/// Commands a Stage 3 dispatch applies before it returns (callbacks queueing commands from
/// callbacks of those commands' events stop here).
const MAX_COMMAND_ROUNDS: usize = 4;

/// Maximum delay after a taken-over pointer's `PointerUp` during which its same-event-turn
/// derived `Press` (`click`) can still arrive (`0 us` on `LaidOutScene`, `< 5 ms` on Web
/// `pointerup -> click`, while rapid post-drag human clicks at `>= 100-150 ms` never collide).
const DERIVED_PRESS_WINDOW_US: u64 = 50_000;

/// One released taken-over contact whose pointer-derived `Press` should be swallowed once.
#[derive(Clone, Copy)]
struct PendingSwallow {
    key: PointerKey,
    down_node: NodeId,
    up_node: NodeId,
    released_at: TimestampUs,
}

#[derive(Default)]
struct Inner {
    nodes: NodeSlotTable<AttachedGestures>,
    /// The surface's root trait store: its `ContainerSize` is the viewport the host reported.
    traits: Option<ReactiveTraitStore>,
    next_entry: u32,
    /// The host scene's engine emitted events (a host whose engine holds no
    /// `HostEngineMark` on this thread, such as an app built as a separate dynamic library).
    stage2: bool,
    /// Commands for a host engine that published no queue go nowhere.
    inert: GestureCommandQueue,
    local: GestureEngineState,
    out: EventBatchBuf,
    /// Active Stage 3 pointer contacts and their take-over state (fixed-size, zero allocation).
    contacts: [Option<ActiveContact>; MAX_ACTIVE_POINTERS],
    /// Released taken-over contacts waiting to swallow their derived `Press` (zero allocation).
    swallows: [Option<PendingSwallow>; MAX_ACTIVE_POINTERS],
}

/// The gesture registry of one `ReactiveSurface` (see the module docs).
#[derive(Default)]
pub(crate) struct ViewGestures {
    inner: RefCell<Inner>,
}

/// Runs `f` inside `scope`, routing a panic to its error boundary.
pub(super) fn invoke(scope: ScopeId, f: impl FnOnce()) {
    if !is_scope_alive(scope) || is_scope_faulted(scope) {
        return;
    }
    if let Err(e) = catch_boundary_panic(|| in_scope(scope, f)) {
        in_scope(scope, || throw_error(e));
    }
}

impl Inner {
    /// The viewport the host last reported (`[0, 0]` before the first layout, or without a
    /// root trait store).
    fn viewport(&self) -> [f32; 2] {
        self.traits.as_ref().map_or([0.0; 2], |t| {
            let size = t.peek::<ContainerSize>();
            [size.width, size.height]
        })
    }

    fn record_down(
        &mut self,
        store: &NodeStore,
        key: PointerKey,
        down_node: NodeId,
        now: TimestampUs,
    ) {
        self.prune_expired_swallows(now);
        let no_other_active = self.contacts.iter().flatten().all(|c| c.key == key);
        for slot in &mut self.swallows {
            let Some(sw) = *slot else { continue };
            let clear = sw.key == key
                || (now.0 > sw.released_at.0
                    && (no_other_active || nodes_overlap(store, down_node, sw)));
            if clear {
                *slot = None;
            }
        }
        let entry = ActiveContact { key, down_node, taken_by: None, before: None };
        if let Some(slot) = self.contacts.iter_mut().find(|s| s.is_some_and(|c| c.key == key)) {
            *slot = Some(entry);
            return;
        }
        if let Some(slot) = self.contacts.iter_mut().find(|s| s.is_none()) {
            *slot = Some(entry);
        }
    }

    fn take_contact(&mut self, key: PointerKey) -> Option<ActiveContact> {
        for slot in &mut self.contacts {
            if slot.is_some_and(|c| c.key == key) {
                return slot.take();
            }
        }
        None
    }

    fn prune_expired_swallows(&mut self, now: TimestampUs) {
        for slot in &mut self.swallows {
            if let Some(sw) = *slot
                && now.0.saturating_sub(sw.released_at.0) > DERIVED_PRESS_WINDOW_US
            {
                *slot = None;
            }
        }
    }

    fn clear_swallows_for_key(&mut self, key: PointerKey) {
        for slot in &mut self.swallows {
            if slot.is_some_and(|sw| sw.key == key) {
                *slot = None;
            }
        }
    }

    fn push_swallow(&mut self, sw: PendingSwallow) {
        self.prune_expired_swallows(sw.released_at);
        if let Some(slot) = self.swallows.iter_mut().find(|s| s.is_some_and(|e| e.key == sw.key)) {
            *slot = Some(sw);
            return;
        }
        if let Some(slot) = self.swallows.iter_mut().find(|s| s.is_none()) {
            *slot = Some(sw);
            return;
        }
        if let Some(oldest) = self
            .swallows
            .iter_mut()
            .min_by_key(|s| s.map_or(0, |e| e.released_at.0))
        {
            *oldest = Some(sw);
        }
    }

    fn consume_matching_swallow(
        &mut self,
        store: &NodeStore,
        press_node: NodeId,
        ts: TimestampUs,
    ) -> bool {
        self.prune_expired_swallows(ts);
        let mut best_idx: Option<usize> = None;
        let mut best_ts = u64::MAX;
        for (idx, slot) in self.swallows.iter().enumerate() {
            let Some(sw) = *slot else { continue };
            if ts.0 < sw.released_at.0 || ts.0 - sw.released_at.0 > DERIVED_PRESS_WINDOW_US {
                continue;
            }
            if swallow_matches_press(store, press_node, sw) && sw.released_at.0 < best_ts {
                best_ts = sw.released_at.0;
                best_idx = Some(idx);
            }
        }
        if let Some(idx) = best_idx {
            self.swallows[idx] = None;
            true
        } else {
            false
        }
    }
}

fn is_ancestor_or_same(store: &NodeStore, ancestor: NodeId, descendant: NodeId) -> bool {
    if ancestor.is_null() || descendant.is_null() {
        return false;
    }
    let mut cur = Some(descendant);
    while let Some(id) = cur {
        if id == ancestor {
            return true;
        }
        cur = store.parent(id);
    }
    false
}

fn nodes_overlap(store: &NodeStore, node: NodeId, sw: PendingSwallow) -> bool {
    if node.is_null() || !store.is_live(node) {
        return false;
    }
    is_ancestor_or_same(store, node, sw.down_node)
        || is_ancestor_or_same(store, sw.down_node, node)
        || is_ancestor_or_same(store, node, sw.up_node)
        || is_ancestor_or_same(store, sw.up_node, node)
}

fn swallow_matches_press(store: &NodeStore, press_node: NodeId, sw: PendingSwallow) -> bool {
    if press_node.is_null()
        || sw.down_node.is_null()
        || sw.up_node.is_null()
        || !store.is_live(sw.down_node)
        || !store.is_live(sw.up_node)
    {
        return false;
    }
    is_ancestor_or_same(store, press_node, sw.down_node)
        && is_ancestor_or_same(store, press_node, sw.up_node)
}

impl ViewGestures {
    /// Keeps the surface's root trait store (from the mounting scope's context) for the
    /// viewport custom recognizers see.
    pub(crate) fn bind_traits(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.traits.is_none() {
            inner.traits = use_trait_store();
        }
    }

    /// Attaches `gesture` to `node`, returning its entry id and what it needs (`None`: it does
    /// not compile; the node keeps its other gestures).
    pub(crate) fn attach(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        priority: TreePriority,
        gesture: Gesture,
        scope: ScopeId,
    ) -> Option<(u32, Needs)> {
        let mut needs = Needs::default();
        needs_of(&gesture, &mut needs);
        let mut cut = Vec::new();
        let attached = {
            let mut inner = self.inner.borrow_mut();
            inner.next_entry = inner.next_entry.wrapping_add(1);
            let id = inner.next_entry;
            let rec = inner.nodes.get_or_insert_with(node, AttachedGestures::default)?;
            rec.entries.push(Entry {
                id,
                priority,
                gesture,
                scope,
            });
            let ok = rec.resync(tx, node, &mut cut);
            if !ok {
                rec.entries.pop();
                if rec.is_empty() {
                    let _ = inner.nodes.remove(node);
                }
            }
            ok.then_some((id, needs))
        };
        finalize(cut);
        attached
    }

    /// Detaches entry `id` from `node` (`tx` is `None` outside a surface transaction or once the
    /// node is gone), running `on_finalize(false)` for the recognizers caught mid-gesture: the
    /// entry's own, and, as the node's graph changes, every other one.
    pub(crate) fn detach(&self, tx: Option<&mut Transaction<'_>>, node: NodeId, id: u32) {
        let mut cut = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            let Some(rec) = inner.nodes.get_mut(node) else {
                return;
            };
            rec.entries.retain(|e| e.id != id);
            let synced = match tx {
                Some(tx) if tx.store().is_live(node) => rec.resync(tx, node, &mut cut),
                _ => false,
            };
            if !synced {
                cut.extend(
                    rec.slots
                        .iter()
                        .filter(|s| s.entry == id && s.live)
                        .map(|s| Rc::clone(&s.handlers)),
                );
                rec.slots.retain(|s| s.entry != id);
            }
            if rec.is_empty() {
                let _ = inner.nodes.remove(node);
            }
        }
        // The gesture's scope may be disposing: its finalizers run directly (scope disposal
        // isolates their panics).
        finalize(cut);
    }

    /// Adds (`true`) or removes a `manual_touch_action` marker on `node`.
    pub(crate) fn mark_manual_touch(&self, tx: Option<&mut Transaction<'_>>, node: NodeId, on: bool) {
        let mut cut = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            let Some(rec) = inner.nodes.get_or_insert_with(node, AttachedGestures::default) else {
                return;
            };
            rec.manual_touch = if on {
                rec.manual_touch + 1
            } else {
                rec.manual_touch.saturating_sub(1)
            };
            if let Some(tx) = tx.filter(|tx| tx.store().is_live(node)) {
                rec.resync(tx, node, &mut cut);
            }
            if rec.is_empty() {
                let _ = inner.nodes.remove(node);
            }
        }
        finalize(cut);
    }

    /// Runs the callbacks of `ev` (recognizer `slot` of `node`); `entry` limits them to one
    /// attached gesture (each gesture's own Stage 2 listener).
    fn dispatch(
        &self,
        node: NodeId,
        slot: u16,
        ev: &GestureEvent,
        entry: Option<u32>,
        queue: GestureCommandQueue,
    ) {
        let (scope, handlers) = {
            let mut inner = self.inner.borrow_mut();
            let phase = ev.common().phase;
            // Every gesture starts with `Began`, once: anything else for a slot that is not live
            // is a late event of a graph the node replaced (its slots already finalized), and a
            // `Began` for a live slot repeats what Stage 3 reported for the same sample before
            // the first Stage 2 event of the batch switched it off.
            let Some(s) = inner
                .nodes
                .get_mut(node)
                .and_then(|r| r.slots.get_mut(usize::from(slot)))
                .filter(|s| entry.is_none_or(|e| e == s.entry))
                .filter(|s| s.live != (phase == NvGesturePhase::Began))
            else {
                return;
            };
            s.live = terminal(phase).is_none();
            (s.scope, Rc::clone(&s.handlers))
        };
        let manager = GestureStateManager::new(queue, node, slot);
        invoke(scope, || handlers.fire(ev, &manager));
    }

    /// A Stage 2 `NV_TABLE_GESTURE` event for attached gesture `entry` of `node`.
    pub(crate) fn on_stage2(&self, node: NodeId, entry: u32, cx: &mut EventCx<'_, ValidatedEvent<'_>>) {
        let ev = cx.event();
        let (Some(g), Some(slot)) = (GestureEvent::decode(ev), ev.gesture_slot()) else {
            return;
        };
        let surface = ev.surface();
        let queue = {
            let mut inner = self.inner.borrow_mut();
            if !inner.stage2 {
                // The host scene recognizes: the local engine stands down for good.
                inner.stage2 = true;
                inner.local.reset();
                inner.contacts = [None; MAX_ACTIVE_POINTERS];
                inner.swallows = [None; MAX_ACTIVE_POINTERS];
            }
            // Looked up per event: the host may replace its engine (and queue) at any time.
            GestureCommandQueue::published(surface).unwrap_or_else(|| inner.inert.clone())
        };
        // A browser goes on with the samples of a contact that a gesture took. A scene cancels it.
        for key in queue.taken_by(node).into_iter().flatten() {
            let _is_new = cx.claim_pointer(key, node);
        }
        self.dispatch(node, slot, &g, Some(entry), queue);
    }

    /// Passes on to the engine what `node` decided about the contact `key`. Only this side knows what is around a control.
    pub(crate) fn on_notice(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        key: PointerKey,
        node: NodeId,
        notice: ContactNotice,
    ) {
        let inner = self.inner.borrow();
        let queue = GestureCommandQueue::published(surface).unwrap_or_else(|| inner.local.commands());
        let notice = match notice {
            ContactNotice::Deciding => Notice::Deciding,
            ContactNotice::Declined => Notice::Declined,
            ContactNotice::Taken => Notice::Taken,
            ContactNotice::Grabbed => {
                std::iter::successors(store.parent(node), |&at| store.parent(at))
                    .filter(|&around| inner.nodes.get(around).is_some())
                    .for_each(|node| queue.notify(Said { key, node, notice: Notice::Grabbed }));
                return;
            }
        };
        queue.notify(Said { key, node, notice });
    }

    /// Whether the surface-local engine recognizes: gestures are attached and neither a host
    /// engine on this thread nor the host scene's events showed one runs.
    fn stage3(inner: &Inner) -> bool {
        !inner.stage2 && !inner.nodes.is_empty() && !host_engine_installed()
    }

    /// A targeted interaction event (Stage 3): pointer and trackpad samples drive the local
    /// engine until the host scene shows it runs one. Deadlines (long press, double-tap
    /// windows) arm and fire on the frame clock ([`Self::on_frame`]). Consumes a pointer-derived
    /// `Press` (`detail > 0`) targeting the dragged contact's node/common ancestor within
    /// [`DERIVED_PRESS_WINDOW_US`] of `PointerUp` (matching Stage 2 and Web behavior), without
    /// ever swallowing keyboard `Press` (`detail == 0`) or unrelated simultaneous taps.
    /// Returns `(callbacks_ran, disposition)`.
    pub(crate) fn on_input(&self, cx: &mut ViewInputCtx<'_>, ev: &ValidatedEvent<'_>) -> (bool, Disposition) {
        if ev.interaction() == Some(InteractionEvent::Press) {
            let mut inner = self.inner.borrow_mut();
            if !Self::stage3(&inner) || ev.payload_u32(2) == 0 {
                return (false, Disposition::PassThrough);
            }
            let consumed = inner.consume_matching_swallow(cx.store(), ev.node(), ev.timestamp());
            let disp = if consumed {
                Disposition::Consumed
            } else {
                Disposition::PassThrough
            };
            return (false, disp);
        }
        if !Self::stage3(&self.inner.borrow()) {
            return (false, Disposition::PassThrough);
        }
        let Some(sample) = sample_of(ev) else {
            return (false, Disposition::PassThrough);
        };
        if let Sample::Pointer(ref s) = sample
            && s.phase == PointerPhase::Down
        {
            self.inner
                .borrow_mut()
                .record_down(cx.store(), s.key, ev.node(), s.timestamp);
        }
        if let Sample::Pointer(ref s) = sample {
            let mut inner = self.inner.borrow_mut();
            if let Some(contact) = inner.contacts.iter_mut().flatten().find(|c| c.key == s.key && c.taken_by.is_none()) {
                contact.before = cx.pointer_claimant(ev);
            }
        }
        let hit = Some(ev.node()).filter(|n| !n.is_null());
        let ran = self.drive(cx.store(), ev.surface(), |local, host, out| {
            host.hit = hit;
            match &sample {
                Sample::Pointer(s) => local.on_pointer(host, s, out),
                Sample::Trackpad(t) => local.on_trackpad(host, t, out),
            }
            host.hit = None;
        });
        if let Sample::Pointer(ref s) = sample {
            match s.phase {
                PointerPhase::Up => {
                    let mut inner = self.inner.borrow_mut();
                    if let Some(contact) = inner.take_contact(s.key)
                        && contact.taken_by.is_some()
                    {
                        let up_node = ev.node();
                        if !contact.down_node.is_null()
                            && cx.store().is_live(contact.down_node)
                            && !up_node.is_null()
                            && cx.store().is_live(up_node)
                        {
                            inner.push_swallow(PendingSwallow {
                                key: s.key,
                                down_node: contact.down_node,
                                up_node,
                                released_at: s.timestamp,
                            });
                        }
                    }
                }
                PointerPhase::Cancel => {
                    let mut inner = self.inner.borrow_mut();
                    if s.key.id == NV_POINTER_ID_ALL {
                        inner.contacts = [None; MAX_ACTIVE_POINTERS];
                    } else {
                        let _ = inner.take_contact(s.key);
                        inner.clear_swallows_for_key(s.key);
                    }
                }
                // A gesture took it with this sample, or since the last one: a hold does that while the finger rests.
                PointerPhase::Down | PointerPhase::Move => {
                    let inner = self.inner.borrow();
                    let contact = inner.contacts.iter().flatten().find(|contact| contact.key == s.key);
                    if let Some((node, before)) = contact.and_then(|contact| Some((contact.taken_by?, contact.before))) {
                        let _is_new = cx.claim_pointer(ev, node, before);
                    }
                }
                PointerPhase::Leave => {}
            }
        }
        (ran, Disposition::PassThrough)
    }

    /// A frame at frame-clock `now_ms` (Stage 3): arms the deadlines the last samples set and
    /// fires the due ones. Returns `true` when gesture callbacks ran.
    pub(crate) fn on_frame(&self, store: &NodeStore, surface: SurfaceId, now_ms: u64) -> bool {
        if !Self::stage3(&self.inner.borrow()) {
            return false;
        }
        self.drive(store, surface, |local, host, out| local.tick(host, now_ms, out))
    }

    /// The frame the Stage 3 engine needs next at `now_ms` (`Idle` while it does not recognize).
    pub(crate) fn frame_demand(&self, now_ms: u64) -> TickDemand {
        let inner = self.inner.borrow();
        if Self::stage3(&inner) {
            inner.local.demand(now_ms)
        } else {
            TickDemand::Idle
        }
    }

    /// Runs `step` on the local engine, then the callbacks of the gestures it reported and the
    /// commands those callbacks queued. Returns `true` when callbacks ran.
    fn drive(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        step: impl FnOnce(&mut GestureEngineState, &mut ViewHost<'_>, &mut EventBatchBuf),
    ) -> bool {
        let mut out = {
            let mut inner = self.inner.borrow_mut();
            let viewport = inner.viewport();
            let inner = &mut *inner;
            let mut host = ViewHost {
                store,
                surface,
                hit: None,
                viewport,
                contacts: &mut inner.contacts,
            };
            let mut out = core::mem::take(&mut inner.out);
            out.clear();
            step(&mut inner.local, &mut host, &mut out);
            out
        };
        let mut ran = false;
        for _ in 0..MAX_COMMAND_ROUNDS {
            let queue = self.inner.borrow().local.commands();
            for g in out.as_validated().iter() {
                if let (Some(e), Some(slot)) = (GestureEvent::decode(&g), g.gesture_slot()) {
                    self.dispatch(g.node(), slot, &e, None, queue.clone());
                    ran = true;
                }
            }
            out.clear();
            if !queue.is_pending() {
                break;
            }
            let mut inner = self.inner.borrow_mut();
            let viewport = inner.viewport();
            let inner = &mut *inner;
            let mut host = ViewHost {
                store,
                surface,
                hit: None,
                viewport,
                contacts: &mut inner.contacts,
            };
            inner.local.apply_commands(&mut host, &mut out);
        }
        out.clear();
        self.inner.borrow_mut().out = out;
        ran
    }
}
