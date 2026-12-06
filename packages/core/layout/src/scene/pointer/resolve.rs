//! [`LaidOutScene::apply_pointer`]: the mutating half of core pointer resolution (see the
//! parent module docs).

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
    NV_POINTER_ID_ALL,
};
use nativeview_engine::ext::input::{has_ancestor_listener, has_direct_listener};
use nativeview_engine::tracker::{CaptureError, PointerCaptureRequest, PointerKey, PointerSlot};
use nativeview_store::NodeStore;

use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::StoreLayoutEngine;
use crate::scene::LaidOutScene;

const CAPTURED_FLAGS: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

/// One resolved-event emitter for one pointer: the sample being resolved, or (`ev: None`) a
/// gesture deadline firing between samples.
#[derive(Clone, Copy)]
pub(super) struct Emit<'s, 'e> {
    pub(super) store: &'s NodeStore,
    pub(super) ev: Option<&'s ValidatedEvent<'e>>,
    pub(super) surface: SurfaceId,
    pub(super) timestamp: TimestampUs,
    pub(super) at: [f32; 2],
    pub(super) key: PointerKey,
    pub(super) primary: bool,
}

impl<'s, 'e> Emit<'s, 'e> {
    pub(super) fn sample(store: &'s NodeStore, ev: &'s ValidatedEvent<'e>, key: PointerKey, primary: bool) -> Self {
        Self { store, ev: Some(ev), surface: ev.surface(), timestamp: ev.timestamp(), at: [ev.x(), ev.y()], key, primary }
    }

    /// Pushes `kind` to `target` when `target` (`NO_BUBBLE`: itself) or an ancestor listens.
    pub(super) fn push(&self, out: &mut EventBatchBuf, kind: InteractionEvent, target: NodeId, extra: EventFlags) {
        let listens = if extra.contains(EventFlags::NO_BUBBLE) {
            has_direct_listener(self.store, target, kind)
        } else {
            has_ancestor_listener(self.store, target, kind)
        };
        if !listens {
            return;
        }
        let (id, kind_code) = (self.key.id, self.key.kind.as_u8());
        match self.ev {
            Some(ev) => out.push_resolved_pointer(ev, kind, target, id, kind_code, self.primary, extra),
            None => out.push_pointer_ex_norm(
                self.surface, target, self.timestamp, kind, self.at[0], self.at[1], id, 0, kind_code, self.primary,
                extra, None,
            ),
        }
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Applies probed raw sample `ev` to the tracker, appending the targeted events to `out`.
    pub fn apply_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let mut r = PointerResolution { painted: p.painted, ..PointerResolution::default() };
        if self.gestures.get(p.key).is_some_and(|a| a.taken_over()) {
            if p.phase != InteractionEvent::PointerDown {
                let primary = self.interaction.pointers().get(p.key).is_some_and(|s| s.primary);
                self.drive_taken_over(store, &Emit::sample(store, ev, p.key, primary), out, p, &mut r);
                return r;
            }
            // The host lost the taken-over contact's end: drop it before the new contact.
            self.cancel_arenas(store, p.key, p.timestamp);
            let _ = self.interaction.pointers_mut().end(p.key);
        }
        let slot = self.interaction.pointers().get(p.key).copied();
        let primary = slot.map_or_else(|| self.interaction.pointers().would_be_primary(p.key), |s| s.primary);
        let em = Emit::sample(store, ev, p.key, primary);
        if slot.is_some_and(|s| s.blocked) && p.phase != InteractionEvent::PointerLeave {
            if matches!(p.phase, InteractionEvent::PointerUp | InteractionEvent::PointerCancel) {
                let _ = self.interaction.pointers_mut().end(p.key);
            }
            r.outcome = if slot.is_some_and(|s| s.consumed) {
                PointerOutcomeFlags::CONSUMED
            } else {
                PointerOutcomeFlags::MODAL_BARRIER
            };
            return r;
        }
        let transitioned = match p.phase {
            kind @ (InteractionEvent::PointerDown | InteractionEvent::PointerUp) if p.button != 0 => {
                self.route_secondary_button(&em, out, p, kind, &mut r);
                false
            }
            InteractionEvent::PointerDown => self.apply_down(store, &em, out, p, &mut r),
            InteractionEvent::PointerMove => self.apply_move(store, &em, out, p, &mut r),
            InteractionEvent::PointerUp => self.apply_up(store, &em, out, p, &mut r),
            InteractionEvent::PointerCancel => self.apply_cancel(store, &em, out),
            _ => {
                let hovering = p.key.kind.hovers() && primary;
                if hovering {
                    let _ = self.interaction.pointer_leave_slice();
                    self.emit_transitions(&em, out);
                }
                hovering
            }
        };
        if transitioned {
            self.sync_tracker(store, &mut r);
        }
        r
    }

    /// Applies the tracker's latest pseudo-state transition (epoch, inline paragraphs, relayout).
    pub(super) fn sync_tracker(&mut self, store: &NodeStore, r: &mut PointerResolution) {
        if !self.interaction.last_dirty().is_empty() {
            self.bump_interaction_epoch();
            r.changed = true;
            r.relayout |= self.sync_interaction_dirty(store);
        }
    }

    /// W3C `setPointerCapture` / `releasePointerCapture` from the app: sets the pointer's pending
    /// capture (applied before its next sample). Capture needs a connected, enabled target.
    pub fn request_pointer_capture(
        &mut self,
        store: &NodeStore,
        req: PointerCaptureRequest,
    ) -> Result<(), CaptureError> {
        if !req.capture {
            return self.interaction.pointers_mut().release_capture(req.key, req.node);
        }
        if !self.is_capture_target(store, req.node) {
            return Err(CaptureError::InvalidTarget);
        }
        self.interaction.pointers_mut().set_capture(req.key, req.node)
    }

    /// Non-zero mouse / pen buttons neither begin a pointer nor touch `:active`: the event goes
    /// to the capture target, else the hit.
    fn route_secondary_button(
        &self,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        kind: InteractionEvent,
        r: &mut PointerResolution,
    ) {
        if let Some(cap) = p.capture {
            r.outcome = PointerOutcomeFlags::TARGETED | PointerOutcomeFlags::CAPTURED;
            r.capture = Some(cap);
            em.push(out, kind, cap, CAPTURED_FLAGS);
        } else if let Some(hit) = p.hit {
            r.outcome = PointerOutcomeFlags::TARGETED;
            em.push(out, kind, hit, EventFlags::EMPTY);
        }
    }

    fn apply_down(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) -> bool {
        let at = [p.x, p.y];
        if p.press.is_some_and(|t| t.modal_barrier) {
            if let Ok(slot) = self.interaction.pointers_mut().begin(p.key, at, p.timestamp, NodeId::NULL) {
                slot.blocked = true;
            }
            r.outcome = PointerOutcomeFlags::MODAL_BARRIER;
            return false;
        }
        let primary = match self.interaction.pointer_down_with(p.key, at, p.timestamp, p.hit, |id| store.parent(id)) {
            Ok(primary) => primary,
            Err(_) => {
                r.outcome = PointerOutcomeFlags::REFUSED;
                if let Some(hit) = p.hit {
                    Emit { primary: false, ..*em }.push(out, InteractionEvent::PointerCancel, hit, EventFlags::EMPTY);
                }
                return false;
            }
        };
        let em = Emit { primary, ..*em };
        self.emit_transitions(&em, out);
        let capture = match (p.owner, p.hit) {
            (Some(owner), _) => Some((owner, true)),
            (None, Some(hit)) if p.key.kind.captures_implicitly() => Some((hit, false)),
            _ => None,
        };
        if let Some((node, claimed)) = capture {
            let _ = self.interaction.pointers_mut().capture_now(p.key, node, claimed);
        }
        if let Some(hit) = p.hit {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            let extra = if capture.is_some() { EventFlags::CAPTURE } else { EventFlags::EMPTY };
            em.push(out, InteractionEvent::PointerDown, hit, extra);
        }
        if let Some((node, claimed)) = capture {
            r.outcome.insert(PointerOutcomeFlags::CAPTURED);
            r.outcome.set(PointerOutcomeFlags::CLAIMED, claimed);
            r.capture = Some(node);
            em.push(out, InteractionEvent::GotPointerCapture, node, EventFlags::EMPTY);
        }
        self.open_arena(store, p, primary, p.owner);
        true
    }

    fn apply_move(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) -> bool {
        if self.arena_move(store, em, out, p, r) {
            return false;
        }
        if let Some(cap) = self.settle_capture(store, em, out) {
            self.mark_captured(p.key, cap, r);
            em.push(out, InteractionEvent::PointerMove, cap, CAPTURED_FLAGS);
            return false;
        }
        let _ = self.interaction.pointer_move_with(p.key, p.hit, |id| store.parent(id));
        self.emit_transitions(em, out);
        if let Some(slot) = self.interaction.pointers_mut().get_mut(p.key) {
            slot.last_xy = [p.x, p.y];
            slot.last_target = p.hit.unwrap_or(NodeId::NULL);
        }
        if let Some(hit) = p.hit {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            em.push(out, InteractionEvent::PointerMove, hit, EventFlags::EMPTY);
        }
        true
    }

    fn apply_up(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) -> bool {
        self.arena_up(store, p, r);
        let cap = self.settle_capture(store, em, out);
        if let Some(cap) = cap {
            self.mark_captured(p.key, cap, r);
        }
        if let Some(cap) = cap {
            em.push(out, InteractionEvent::PointerUp, cap, CAPTURED_FLAGS);
            em.push(out, InteractionEvent::LostPointerCapture, cap, EventFlags::EMPTY);
        } else if let Some(hit) = p.hit {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            em.push(out, InteractionEvent::PointerUp, hit, EventFlags::EMPTY);
        }
        // Boundary events of the release (a released capture re-targets hover) follow
        // `lostpointercapture` and precede the click (W3C).
        let end = self.interaction.pointer_up_with(p.key, p.hit, |id| store.parent(id));
        self.emit_transitions(em, out);
        if let Some(clicked) = end.clicked {
            out.push_press(em.surface, clicked, p.timestamp, p.x, p.y);
            r.clicked = Some(clicked);
        }
        true
    }

    fn apply_cancel(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf) -> bool {
        self.cancel_arenas(store, em.key, em.timestamp);
        if em.key.id != NV_POINTER_ID_ALL {
            let end = self.interaction.pointer_cancel(em.key);
            self.emit_transitions(em, out);
            if let Some(slot) = end.slot {
                self.emit_cancel(store, em, out, &slot);
            }
            return true;
        }
        let (keys, n) = self.interaction.pointers().keys();
        for key in &keys[..n] {
            if let Some(slot) = self.interaction.pointers().get(*key).copied() {
                self.emit_cancel(store, &Emit { key: *key, primary: slot.primary, ..*em }, out, &slot);
            }
        }
        let _ = self.interaction.pointer_cancel_all();
        self.emit_transitions(em, out);
        true
    }

    /// W3C `pointercancel` to the ended pointer's capture target (else its down target), then
    /// `lostpointercapture`.
    pub(super) fn emit_cancel(&self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf, slot: &PointerSlot) {
        if slot.blocked {
            return;
        }
        if self.is_capture_target(store, slot.capture) {
            em.push(out, InteractionEvent::PointerCancel, slot.capture, CAPTURED_FLAGS);
            em.push(out, InteractionEvent::LostPointerCapture, slot.capture, EventFlags::EMPTY);
        } else if !slot.down_target.is_null() && store.is_connected(slot.down_target) {
            em.push(out, InteractionEvent::PointerCancel, slot.down_target, EventFlags::EMPTY);
        }
    }

    /// Drops `em.key`'s capture targets that became invalid (disconnected, disabled), applies its
    /// pending capture (emitting `LostPointerCapture` / `GotPointerCapture`), and returns its
    /// capture target.
    fn settle_capture(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf) -> Option<NodeId> {
        self.interaction.pointers().get(em.key)?;
        let _ = self.prune_capture_of(store, em.key);
        let t = self.interaction.pointers_mut().process_pending_capture(em.key);
        if !t.lost.is_null() {
            em.push(out, InteractionEvent::LostPointerCapture, t.lost, EventFlags::EMPTY);
        }
        if !t.got.is_null() {
            em.push(out, InteractionEvent::GotPointerCapture, t.got, EventFlags::EMPTY);
        }
        self.interaction.pointers().capture_of(em.key)
    }

    /// Drops every capture (current or pending) whose target became invalid (disconnected,
    /// disabled subtree); returns whether any was dropped.
    pub(crate) fn prune_invalid_captures(&mut self, store: &NodeStore) -> bool {
        let (keys, n) = self.interaction.pointers().keys();
        let mut changed = false;
        for &key in &keys[..n] {
            changed |= self.prune_capture_of(store, key);
        }
        changed
    }

    fn prune_capture_of(&mut self, store: &NodeStore, key: PointerKey) -> bool {
        let Some(slot) = self.interaction.pointers().get(key).copied() else {
            return false;
        };
        let cap_ok = slot.capture.is_null() || self.is_capture_target(store, slot.capture);
        let pending_ok = slot.pending_capture.is_null() || self.is_capture_target(store, slot.pending_capture);
        if cap_ok && pending_ok {
            return false;
        }
        if let Some(s) = self.interaction.pointers_mut().get_mut(key) {
            if !cap_ok {
                s.capture = NodeId::NULL;
                s.claimed = false;
            }
            if !pending_ok {
                s.pending_capture = NodeId::NULL;
            }
        }
        true
    }

    fn mark_captured(&self, key: PointerKey, cap: NodeId, r: &mut PointerResolution) {
        r.outcome.insert(PointerOutcomeFlags::TARGETED | PointerOutcomeFlags::CAPTURED);
        let claimed = self.interaction.pointers().get(key).is_some_and(|s| s.claimed);
        r.outcome.set(PointerOutcomeFlags::CLAIMED, claimed);
        r.capture = Some(cap);
    }

    /// Non-bubbling `PointerLeave` (bottom-up) then `PointerEnter` (top-down) for the tracker's
    /// latest hover transition.
    fn emit_transitions(&self, em: &Emit<'_, '_>, out: &mut EventBatchBuf) {
        let tracker = &self.interaction;
        for &node in tracker.exited() {
            em.push(out, InteractionEvent::PointerLeave, node, EventFlags::NO_BUBBLE);
        }
        for &node in tracker.entered() {
            em.push(out, InteractionEvent::PointerEnter, node, EventFlags::NO_BUBBLE);
        }
    }
}
