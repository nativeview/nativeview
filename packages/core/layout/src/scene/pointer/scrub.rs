//! Press-drag-release: the contact that opened a menu goes on scrubbing it until it is released.
//!
//! A menu made of scene nodes needs nothing from the host: the long press that sent `ContextMenu`
//! keeps its contact, and the raw samples that follow are hit-tested here. A host that presents
//! its own menu (native widgets) feeds [`EventFlags::SCRUB`] samples instead, hit-tested against
//! its live views. Either way [`nativeview_engine::tracker::TouchScrubber`] in the scene's tracker
//! decides. A node target gets `:active` (and `:hover` for a mouse or pen), `PointerEnter` / `Leave` / `Move` /
//! `Up` and the canonical `Press`; a host-owned row only comes back as outcome bits
//! ([`PointerOutcomeFlags::TARGETED`], the haptics).

use core::cell::Cell;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, MenuInput, NodeId, ScrubTarget, ValidatedEvent,
};
use nativeview_engine::ext::input::{has_direct_listener, takes_menu_request};
use nativeview_engine::focus_query::is_focusable_self;
use nativeview_engine::is_within_subtree;
use nativeview_engine::tracker::{PointerKey, PointerType, ScrubHaptic};
use nativeview_store::NodeStore;

use super::resolve::Emit;
use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::scene::LaidOutScene;
use crate::StoreLayoutEngine;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Resolves one scrub sample, appending the targeted events to `out`. The host may name any
    /// node it hit (the label of a button): the target is the nearest one that takes a `Press`.
    /// A disabled or disconnected one counts as nothing under the contact. Zero-alloc steady state.
    pub fn resolve_scrub_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: EventSet<InteractionEvent>,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let mut r = PointerResolution::default();
        let (Some(phase), Some(kind)) = (ev.interaction(), PointerType::try_from_u8(ev.pointer_type())) else {
            return r;
        };
        let key = PointerKey::new(kind, ev.pointer_id());
        let hit = match ev.scrub_target() {
            Some(ScrubTarget::Node(node)) => self.press_target(store, node).map(ScrubTarget::Node),
            other => other,
        };
        let truncated = Cell::new(false);
        let em = Emit::sample(store, ev, key, true, extra_emit, &truncated);
        if phase == InteractionEvent::PointerDown {
            // The contact's press opened the surface: its own target sees `pointercancel`.
            let _ = self.apply_cancel(store, &em, out);
            self.sync_tracker(store, &mut r);
            self.scrub_trigger = None;
        }
        self.apply_scrub(store, &em, phase, hit, false, out, &mut r);
        r.truncated |= truncated.get();
        r
    }

    /// The contact a host scrubs its own menu with ([`Self::resolve_scrub_pointer`]).
    pub fn host_scrub(&self) -> Option<PointerKey> {
        self.interaction.scrub().contact().filter(|_| self.scrub_trigger.is_none())
    }

    /// A long press sent `ContextMenu` to `trigger`: its contact, still down, scrubs whatever menu
    /// the app opens for it. The samples keep coming as raw ones ([`Self::drive_held_scrub`]).
    pub(super) fn begin_held_scrub(&mut self, store: &NodeStore, em: &Emit<'_, '_>, trigger: NodeId) {
        let _ = self.interaction.scrub_with(em.key, |s| s.begin(em.key, em.at), |id| store.parent(id));
        self.scrub_trigger = Some(trigger);
    }

    /// A raw sample of the contact whose long press opened a menu, hit-tested by the probe.
    pub(super) fn drive_held_scrub(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) {
        self.drive_held_scrub_inner(store, em, out, p, r, false);
    }

    fn drive_held_scrub_inner(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
        captured: bool,
    ) {
        let Some(trigger) = self.scrub_trigger.filter(|_| self.interaction.scrub().owns(p.key)) else {
            return;
        };
        if matches!(p.phase, InteractionEvent::PointerMove | InteractionEvent::PointerUp | InteractionEvent::PointerCancel) {
            let hit = p.hit.and_then(|n| self.menu_control(store, trigger, n)).map(ScrubTarget::Node);
            self.apply_scrub(store, em, p.phase, hit, captured, out, r);
            if matches!(p.phase, InteractionEvent::PointerUp | InteractionEvent::PointerCancel) {
                self.scrub_trigger = None;
            }
        }
    }

    /// The control around `node` in a menu opened over `trigger`: a light-dismiss overlay the
    /// trigger is not itself part of. The page under the menu, and a part of it that takes a tap
    /// without being a control (the lifted preview the finger rests on), are nothing.
    fn menu_control(&self, store: &NodeStore, trigger: NodeId, node: NodeId) -> Option<NodeId> {
        let target = self.press_target(store, node).filter(|&t| is_focusable_self(store, t))?;
        self.open_overlays()
            .iter()
            .any(|o| {
                o.light_dismiss
                    && is_within_subtree(store, target, o.node)
                    && !is_within_subtree(store, trigger, o.node)
            })
            .then_some(target)
    }

    /// Feeds one hit-tested sample of `em.key` to the scrub and emits what it changed.
    #[allow(clippy::too_many_arguments)]
    fn apply_scrub(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        phase: InteractionEvent,
        hit: Option<ScrubTarget>,
        captured: bool,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let (key, at) = (em.key, em.at);
        let owned = phase == InteractionEvent::PointerDown || self.interaction.scrub().owns(key);
        let step = self.interaction.scrub_with(
            key,
            |s| match phase {
                InteractionEvent::PointerDown => s.begin(key, at),
                InteractionEvent::PointerMove => s.motion(key, at, hit),
                InteractionEvent::PointerUp => s.release(key, at, hit),
                _ => s.cancel(key),
            },
            |id| store.parent(id),
        );
        if !owned {
            return;
        }
        if let Some(ScrubTarget::Node(node)) = step.activated {
            em.push(out, InteractionEvent::PointerUp, node, EventFlags::EMPTY);
        }
        self.emit_transitions(em, out);
        self.sync_tracker(store, r);
        if let Some(target) = step.activated.or_else(|| self.interaction.scrub().target().copied()) {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            if !captured
                && let (ScrubTarget::Node(node), InteractionEvent::PointerMove) = (target, phase)
            {
                em.push(out, InteractionEvent::PointerMove, node, EventFlags::EMPTY);
            }
        }
        if let Some(ScrubTarget::Node(node)) = step.activated {
            out.push_press_with_modifiers(em.surface, node, em.timestamp, at[0], at[1], 1, em.input_flags());
            r.clicked = Some(node);
            r.click_count = 1;
            r.outcome.insert(PointerOutcomeFlags::PRESSED);
        }
        match step.haptic {
            Some(ScrubHaptic::Selection) => r.outcome.insert(PointerOutcomeFlags::HAPTIC_SELECTION),
            Some(ScrubHaptic::Impact) => r.outcome.insert(PointerOutcomeFlags::HAPTIC_IMPACT),
            None => {}
        }
    }

    /// The nearest node from `node` up that listens to `Press`, when it is enabled.
    fn press_target(&self, store: &NodeStore, node: NodeId) -> Option<NodeId> {
        if !self.is_capture_target(store, node) {
            return None;
        }
        let mut cur = node;
        for _ in 0..crate::MAX_TREE_DEPTH {
            if has_direct_listener(store, cur, InteractionEvent::Press) {
                return Some(cur);
            }
            cur = store.parent(cur).filter(|&p| p != cur)?;
        }
        None
    }

    /// Nearest `InteractionEvent::ContextMenu` listener at or above `start`, yielding to any
    /// closer native `menu_trigger` (e.g. an `nv.context_menu` row without a Custom listener)
    /// and rejecting disabled subtrees.
    pub(super) fn context_menu_listener_target(
        &self,
        store: &NodeStore,
        start: NodeId,
    ) -> Option<NodeId> {
        if !store.is_connected(start) || self.is_subtree_disabled(store, start) {
            return None;
        }
        // Match long press: inspect the open layer itself, never the row behind it.
        for cur in self.overlays.scroll_chain(store, start) {
            if takes_menu_request(store, cur, MenuInput::Pointer) {
                return Some(cur);
            }
            if self.menu_trigger.is_some_and(|is_trigger| is_trigger(store, cur)) {
                return None;
            }
        }
        None
    }

    /// Resolves the Windows button-up `Custom` `ContextMenu` target symmetrically with button-down:
    /// checks the deepest painted down/up nodes first so a nested non-listening native
    /// `menu_trigger` child blocks an outer Custom `ContextMenu` listener.
    pub(super) fn resolve_secondary_up_context_target(
        &self,
        store: &NodeStore,
        slot: nativeview_engine::tracker::PointerSlot,
        p: &PointerProbe,
    ) -> Option<NodeId> {
        let down_src = (!slot.down_painted.is_null())
            .then_some(slot.down_painted)
            .or_else(|| (!slot.down_target.is_null()).then_some(slot.down_target))?;
        let up_src = p.painted.or(p.hit)?;
        // Both endpoints must belong to a Custom listener (not blocked by a nested native trigger).
        let down = self.context_menu_listener_target(store, down_src)?;
        let up = self.context_menu_listener_target(store, up_src)?;
        if down == up {
            return Some(down);
        }
        // A release in another layer has no common menu, even if both endpoints have listeners.
        let common = self.overlays.scroll_chain(store, down)
            .find(|&node| self.overlays.scroll_chain(store, up).any(|n| n == node))?;
        self.context_menu_listener_target(store, common)
    }

    /// Drives a secondary mouse button held scrub (no gesture arena owns it): feeds `Move`,
    /// `Cancel`, and the held button's `Up` through [`Self::drive_held_scrub`], balances the
    /// initial `PointerDown` + pending pointer capture on release or cancel, and cleans up the
    /// pointer slot.
    pub(super) fn drive_secondary_held_scrub(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        out: &mut EventBatchBuf,
        p: &PointerProbe,
        r: &mut PointerResolution,
    ) {
        let slot_before = self.interaction.pointers().get(p.key).copied();
        let down_button = slot_before.map_or(2, |s| s.down_button);
        let matching_up = p.phase == InteractionEvent::PointerUp && p.button == down_button;
        let cap = self.settle_capture(store, em, out);
        if p.phase != InteractionEvent::PointerUp || matching_up {
            self.drive_held_scrub_inner(store, em, out, p, r, cap.is_some());
        }
        r.outcome.insert(PointerOutcomeFlags::CONSUMED);
        if let Some(cap) = cap {
            cap.report(r);
        }
        if p.phase == InteractionEvent::PointerMove {
            if let Some(cap) = cap {
                em.push(out, InteractionEvent::PointerMove, cap.node, cap.flags());
            }
        } else if p.phase == InteractionEvent::PointerCancel {
            self.scrub_trigger = None;
            self.emit_cancel(store, em, out);
            let _ = self.interaction.pointer_cancel(p.key);
        } else if matching_up {
            self.scrub_trigger = None;
            if let Some(cap) = cap {
                let end_kind = if r.clicked.is_none() {
                    InteractionEvent::PointerUp
                } else {
                    InteractionEvent::PointerCancel
                };
                em.push(out, end_kind, cap.node, cap.flags());
                em.push(out, InteractionEvent::LostPointerCapture, cap.node, EventFlags::EMPTY);
            } else if r.clicked.is_none() {
                let down_target = slot_before
                    .map(|s| s.down_target)
                    .filter(|&n| !n.is_null() && store.is_connected(n));
                if let Some(target) = down_target.or(p.hit) {
                    em.push(out, InteractionEvent::PointerUp, target, EventFlags::EMPTY);
                }
            } else if let Some(down_target) = slot_before
                .map(|s| s.down_target)
                .filter(|&n| !n.is_null() && store.is_connected(n) && Some(n) != r.clicked)
            {
                em.push(out, InteractionEvent::PointerCancel, down_target, EventFlags::EMPTY);
            }
            if self.interaction.pointers_mut().release_button(p.key, p.button) == Some(0) {
                let _ = self.interaction.pointers_mut().end(p.key);
            }
        }
    }

    /// A second contact went down on the surface (`ev`): ends a running scrub without activation.
    pub(super) fn end_scrub(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: EventSet<InteractionEvent>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) {
        let Some(key) = self.interaction.scrub().contact() else {
            return;
        };
        let _ = self.interaction.scrub_with(key, |s| s.reset(), |id| store.parent(id));
        self.scrub_trigger = None;
        let truncated = Cell::new(false);
        self.emit_transitions(&Emit::sample(store, ev, key, true, extra_emit, &truncated), out);
        self.sync_tracker(store, r);
        r.truncated |= truncated.get();
    }
}
