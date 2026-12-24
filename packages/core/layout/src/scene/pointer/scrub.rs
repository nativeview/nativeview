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
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, ScrubTarget, ValidatedEvent,
};
use nativeview_engine::ext::input::has_direct_listener;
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
        self.apply_scrub(store, &em, phase, hit, out, &mut r);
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
        let Some(trigger) = self.scrub_trigger.filter(|_| self.interaction.scrub().owns(p.key)) else {
            return;
        };
        if matches!(p.phase, InteractionEvent::PointerMove | InteractionEvent::PointerUp | InteractionEvent::PointerCancel) {
            let hit = p.hit.and_then(|n| self.menu_control(store, trigger, n)).map(ScrubTarget::Node);
            self.apply_scrub(store, em, p.phase, hit, out, r);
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
    fn apply_scrub(
        &mut self,
        store: &NodeStore,
        em: &Emit<'_, '_>,
        phase: InteractionEvent,
        hit: Option<ScrubTarget>,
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
            if let (ScrubTarget::Node(node), InteractionEvent::PointerMove) = (target, phase) {
                em.push(out, InteractionEvent::PointerMove, node, EventFlags::EMPTY);
            }
        }
        if let Some(ScrubTarget::Node(node)) = step.activated {
            out.push_press_with_detail(em.surface, node, em.timestamp, at[0], at[1], 1);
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
