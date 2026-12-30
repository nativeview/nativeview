//! Reconcile pending capture before each sample and route it according to its owner.

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, NodeId, ROOT_NODE_ID};
use nativeview_engine::ext::gesture::CoreRecognizer;
use nativeview_engine::tracker::{CaptureError, PointerCaptureRequest, PointerKey, PointerType};
use nativeview_store::NodeStore;

use super::resolve::Emit;
use super::{PointerOutcomeFlags, PointerResolution};
use crate::StoreLayoutEngine;
use crate::scene::LaidOutScene;

/// Implicit capture fixes the target while leaving its ancestors in the event path.
/// Only a control that claimed the contact owns the sample exclusively.
#[derive(Clone, Copy)]
pub(super) struct Capture {
    pub(super) node: NodeId,
    claimed: bool,
}

impl Capture {
    pub(super) fn flags(self) -> EventFlags {
        EventFlags::CAPTURE.with_bubbles(!self.claimed)
    }

    pub(super) fn report(self, r: &mut PointerResolution) {
        r.outcome.insert(PointerOutcomeFlags::TARGETED | PointerOutcomeFlags::CAPTURED);
        r.outcome.set(PointerOutcomeFlags::CLAIMED, self.claimed);
        r.capture = Some(self.node);
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// W3C `setPointerCapture` / `releasePointerCapture` from the app: sets the pointer's pending
    /// capture (applied before its next sample). Capture needs a connected, enabled target; a
    /// release of `NULL` releases whichever node holds the pending capture.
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
        self.interaction.pointers_mut().set_capture(req.key, req.node)?;
        if req.key.kind == PointerType::Touch && let Some(arena) = self.gestures.get_mut(req.key) {
            arena.note_capture_request();
        }
        Ok(())
    }

    /// Drops `em.key`'s capture targets that became invalid (disconnected, disabled) and applies
    /// its pending capture, emitting `LostPointerCapture` for every capture it lost since its last
    /// sample (a pruned target included) and `GotPointerCapture`; returns its capture target.
    pub(super) fn settle_capture(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf) -> Option<Capture> {
        self.interaction.pointers().get(em.key)?;
        let _ = self.prune_capture_of(store, em.key);
        if let Some(lost) = self.interaction.pointers_mut().take_lost(em.key) {
            let kind = InteractionEvent::LostPointerCapture;
            if store.is_connected(lost) {
                em.push(out, kind, lost, EventFlags::EMPTY);
            } else {
                // A removed hit lost its listener bits too. Deliver to the surviving
                // press path or the surface, even after slop cleared the active chain.
                // Skip a pending owner: that node hasn't lost capture.
                let slot = self.interaction.pointers().get(em.key)?;
                let target = if store.is_connected(slot.down_target) {
                    ROOT_NODE_ID
                } else {
                    self.surviving_press_ancestor(store, em.key, slot.pending_capture).unwrap_or(ROOT_NODE_ID)
                };
                Emit { extra_emit: em.extra_emit.with(kind), ..*em }.push(out, kind, target, EventFlags::EMPTY);
            }
        }
        let t = self.interaction.pointers_mut().process_pending_capture(em.key);
        if !t.lost.is_null() {
            em.push(out, InteractionEvent::LostPointerCapture, t.lost, EventFlags::EMPTY);
        }
        if !t.got.is_null() {
            em.push(out, InteractionEvent::GotPointerCapture, t.got, EventFlags::EMPTY);
        }
        let slot = self.interaction.pointers().get(em.key)?;
        (!slot.capture.is_null()).then_some(Capture { node: slot.capture, claimed: slot.claimed })
    }

    /// Wait for settlement before rejecting competitors: a withdrawn or invalidated
    /// request leaves them available. Same-node promotion counts as a claim too.
    pub(super) fn settle_app_capture(
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf, r: &mut PointerResolution,
    ) -> Option<Capture> {
        let cap = self.settle_capture(store, em, out)?;
        if cap.claimed && let Some(arena) = self.gestures.get_mut(em.key) {
            if arena.pending_hold_claim().is_some() {
                self.accept_app_drag(store, em.key, r);
            } else {
                let _ = arena.reject_kind(CoreRecognizer::ScrollDrag);
            }
        }
        Some(cap)
    }

    /// Drops every capture (current or pending) whose target became invalid (disconnected,
    /// disabled subtree); returns whether any was dropped. A dropped current capture owes its
    /// pointer a `LostPointerCapture` at its next sample.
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
        let invalid = |n: NodeId| !n.is_null() && !self.is_capture_target(store, n);
        let drop_cap = invalid(slot.capture);
        let drop_pending = slot.pending_capture != slot.capture && invalid(slot.pending_capture);
        if !drop_cap && !drop_pending {
            return false;
        }
        self.interaction.pointers_mut().prune_capture_of(key, |n| (drop_cap && n == slot.capture) || (drop_pending && n == slot.pending_capture))
    }
}
