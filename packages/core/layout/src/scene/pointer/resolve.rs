//! [`LaidOutScene::apply_pointer`]: the mutating half of core pointer resolution (see the
//! parent module docs).

use core::cell::Cell;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, MenuInput, MenuSource, NodeId, NvEvent, PointerEventInput,
    ResolvedPointerTarget, SurfaceId, TimestampUs, ValidatedEvent, NV_POINTER_ID_ALL, ROOT_NODE_ID,
};
use nativeview_engine::ext::input::{has_ancestor_listener, has_direct_listener};
use nativeview_engine::tracker::{button_bit, PointerKey, PointerSlot, PointerType};
use nativeview_store::NodeStore;

use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::StoreLayoutEngine;
use crate::scene::LaidOutScene;

/// One resolved-event emitter for one pointer: the sample being resolved, or (`ev: None`) a
/// gesture deadline / host takeover firing between samples.
#[derive(Clone, Copy)]
pub(super) struct Emit<'s, 'e> {
    pub(super) store: &'s NodeStore,
    pub(super) ev: Option<&'s ValidatedEvent<'e>>,
    pub(super) surface: SurfaceId,
    pub(super) timestamp: TimestampUs,
    pub(super) at: [f32; 2],
    pub(super) key: PointerKey,
    pub(super) primary: bool,
    /// Extra interaction kinds requested by pre-dispatch interceptors (emitted even without a
    /// node-level `Interaction.listeners` bit).
    pub(super) extra_emit: EventSet<InteractionEvent>,
    /// An event did not fit the output batch (its `u32` limits).
    pub(super) truncated: &'s Cell<bool>,
}

impl<'s, 'e> Emit<'s, 'e> {
    pub(super) fn sample(
        store: &'s NodeStore,
        ev: &'s ValidatedEvent<'e>,
        key: PointerKey,
        primary: bool,
        extra_emit: EventSet<InteractionEvent>,
        truncated: &'s Cell<bool>,
    ) -> Self {
        Self {
            store,
            ev: Some(ev),
            surface: ev.surface(),
            timestamp: ev.timestamp(),
            at: [ev.x(), ev.y()],
            key,
            primary,
            extra_emit,
            truncated,
        }
    }

    /// Pushes `kind` to `target` when `target` (`NO_BUBBLE`: itself) or an ancestor listens, or
    /// when `extra_emit` requests `kind` (e.g. a runtime pre-dispatch `InputInterceptor`).
    pub(super) fn push(&self, out: &mut EventBatchBuf, kind: InteractionEvent, target: NodeId, extra: EventFlags) {
        let listens = self.extra_emit.contains(kind)
            || if extra.contains(EventFlags::NO_BUBBLE) {
                has_direct_listener(self.store, target, kind)
            } else {
                has_ancestor_listener(self.store, target, kind)
            };
        if !listens {
            return;
        }
        let (id, kind_code) = (self.key.id, self.key.kind.as_u8());
        let pushed = match self.ev {
            Some(ev) => out.try_push_resolved_pointer(ev, ResolvedPointerTarget {
                kind, target, pointer_id: id, pointer_type: kind_code, primary: self.primary, extra,
            }),
            None => {
                let base = PointerEventInput::at(self.surface, target, self.timestamp, kind, self.at[0], self.at[1]);
                let ev = NvEvent::pointer(PointerEventInput {
                    pointer_id: id, pointer_type: kind_code, primary: self.primary, flags: extra, ..base
                });
                out.try_push_raw(ev, &[])
            }
        };
        if pushed.is_err() {
            self.truncated.set(true);
        }
    }

    /// The flags of the sample, with the modifiers that were held (none for what core times itself).
    pub(super) fn input_flags(&self) -> EventFlags {
        self.ev.map_or(EventFlags::EMPTY, |ev| ev.flags())
    }

    /// What a request for a context menu of this pointer says about itself.
    pub(super) fn menu_source(&self, input: MenuInput) -> MenuSource {
        MenuSource { input, pointer_type: self.key.kind.as_u8(), input_flags: self.input_flags() }
    }

    /// The same emitter for pointer `key` (`primary`).
    fn with(&self, key: PointerKey, primary: bool) -> Self {
        Self { key, primary, ..*self }
    }

    /// Whether the pointer's boundary events come from its down chain (it does not drive
    /// `:hover`: touch, a secondary pen).
    fn boundary_from_down_chain(&self) -> bool {
        !(self.key.kind.hovers() && self.primary)
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Applies probed raw sample `ev` to the tracker, appending the targeted events to `out`.
    pub fn apply_pointer(
        &mut self, store: &NodeStore, ev: &ValidatedEvent<'_>, p: &PointerProbe, out: &mut EventBatchBuf,
    ) -> PointerResolution {
        self.apply_pointer_with_extra(store, ev, p, EventSet::EMPTY, out)
    }

    /// [`Self::apply_pointer`] emitting any additional interaction kinds in `extra_emit` (such as
    /// those watched by pre-dispatch runtime `InputInterceptor`s).
    pub fn apply_pointer_with_extra(
        &mut self, store: &NodeStore, ev: &ValidatedEvent<'_>, p: &PointerProbe,
        extra_emit: EventSet<InteractionEvent>, out: &mut EventBatchBuf,
    ) -> PointerResolution {
        self.apply_pointer_with_overrides(store, ev, p, extra_emit, |_, b| b, |_, b| b, out)
    }

    /// [`Self::apply_pointer_with_extra`] resolving live animated transforms and layout rect
    /// overrides so overlay scrollbar thumb drags remain locked in transformed local space.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_pointer_with_overrides(
        &mut self, store: &NodeStore, ev: &ValidatedEvent<'_>, p: &PointerProbe,
        extra_emit: EventSet<InteractionEvent>,
        resolve_transform: impl Fn(NodeId, Option<nativeview_tables::transform::Transform2D>) -> Option<nativeview_tables::transform::Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<nativeview_engine::LayoutRect>) -> Option<nativeview_engine::LayoutRect>,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let mut r = PointerResolution { painted: p.painted, ..PointerResolution::default() };
        if self.interaction.scrub().owns(p.key) && self.scrub_trigger.is_none() {
            // The contact scrubs a menu; the same samples forwarded by the surface under it are
            // not a second gesture. No outcome bit: the host must not claim the stream away from
            // the view that feeds the scrub.
            return r;
        }
        if p.phase == InteractionEvent::PointerDown {
            let is_chord_down = self.scrub_trigger.is_some()
                && self.interaction.scrub().contact() == Some(p.key)
                && self.interaction.pointers().get(p.key).is_some_and(|s| s.buttons & button_bit(p.button) == 0);
            self.end_scrub(store, ev, extra_emit, out, &mut r);
            if is_chord_down {
                if let Some(s) = self.interaction.pointers_mut().get_mut(p.key) {
                    s.buttons |= button_bit(p.button);
                    s.chorded = true;
                    s.scrub_consumed_buttons |= button_bit(p.button);
                    s.scrub_chorded = true;
                }
                r.outcome.insert(PointerOutcomeFlags::CONSUMED);
                return r;
            }
        }
        let truncated = Cell::new(false);
        if self.apply_scrollbar_sample(store, ev, p, resolve_transform, resolve_rect, out, &mut r) {
            r.truncated = truncated.get();
            return r;
        }
        let requests = self.engine_on_pointer(store, ev, p, out, &mut r);
        self.apply_core_sample(store, ev, p, extra_emit, &truncated, out, &mut r);
        self.finish_engine_requests(store, ev.surface(), p, requests, out, &mut r);
        r.truncated |= truncated.get();
        r
    }

    /// Applies the tracker's latest pseudo-state transition (epoch, inline paragraphs, relayout).
    pub(super) fn sync_tracker(&mut self, store: &NodeStore, r: &mut PointerResolution) {
        if !self.interaction.last_dirty().is_empty() {
            r.changed = true;
            r.relayout |= self.sync_interaction_dirty(store);
        }
    }

    /// [`Self::apply_pointer`] minus the pseudo-state sync; returns whether the tracker ran a transition.
    pub(super) fn apply_sample(
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf,
        p: &PointerProbe, r: &mut PointerResolution,
    ) -> bool {
        let presses = p.phase == InteractionEvent::PointerDown;
        let ends = matches!(p.phase, InteractionEvent::PointerUp | InteractionEvent::PointerCancel);
        // A refused contact delivers nothing after its `PointerCancel` until it ends; a new primary
        // press (its release was lost) tries again.
        if self.interaction.pointers().is_refused(p.key) && p.phase != InteractionEvent::PointerLeave {
            if !(presses && p.button == 0) {
                if ends {
                    let _ = self.interaction.pointers_mut().end_refused(p.key);
                }
                r.outcome = PointerOutcomeFlags::REFUSED;
                return false;
            }
            let _ = self.interaction.pointers_mut().end_refused(p.key);
        }
        let mut slot = self.interaction.pointers().get(p.key).copied();
        // A touch contact that never began (refused past the refused set, or cancelled by a
        // window blur) has no hover: its moves and release are orphans.
        if slot.is_none() && p.key.kind == PointerType::Touch && matches!(p.phase, InteractionEvent::PointerMove | InteractionEvent::PointerUp) {
            return false;
        }
        // A press of a button the slot already holds: its release was lost, so the stale press is
        // cancelled (W3C `pointercancel`) before the new one starts.
        let mut transitioned = false;
        if presses && slot.is_some_and(|s| s.buttons & button_bit(p.button) != 0) {
            transitioned = self.apply_cancel(store, em, out);
            slot = None;
        }
        if slot.is_some_and(|s| s.blocked) && p.phase != InteractionEvent::PointerLeave {
            if ends {
                let _ = self.interaction.pointers_mut().end(p.key);
            }
            r.outcome = if slot.is_some_and(|s| s.consumed) {
                PointerOutcomeFlags::CONSUMED
            } else {
                PointerOutcomeFlags::MODAL_BARRIER
            };
            return transitioned;
        }
        transitioned
            | match p.phase {
                InteractionEvent::PointerDown | InteractionEvent::PointerUp
                    if p.button != 0
                        || (p.phase == InteractionEvent::PointerUp
                            && slot.is_some_and(|s| s.scrub_consumed_buttons & button_bit(p.button) != 0)) =>
                {
                    self.apply_secondary_button(store, em, out, p, r)
                }
                InteractionEvent::PointerDown => self.apply_down(store, em, out, p, r),
                InteractionEvent::PointerMove => self.apply_move(store, em, out, p, r),
                InteractionEvent::PointerUp => self.apply_up(store, em, out, p, r),
                InteractionEvent::PointerCancel => self.apply_cancel(store, em, out),
                _ => {
                    let hovering = p.key.kind.hovers() && self.interaction.pointers().would_be_primary(p.key);
                    if hovering {
                        let _ = self.interaction.pointer_leave_slice();
                        self.emit_transitions(em, out);
                    }
                    hovering
                }
            }
    }

    /// Non-zero mouse / pen buttons never touch `:active` or `Press`. A press activates the
    /// pointer when no other button holds it (so `setPointerCapture` works during a right-drag),
    /// else joins its chord; the event goes to the capture target, else the hit. The release of
    /// the last held button ends the pointer (and its capture).
    fn apply_secondary_button(
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf,
        p: &PointerProbe, r: &mut PointerResolution,
    ) -> bool {
        let kind = p.phase;
        let active = self.interaction.pointers().get(p.key).is_some();
        if kind == InteractionEvent::PointerDown {
            self.interaction.reset_click_count();
            if !active && p.press.is_some_and(|t| t.modal_barrier) {
                match self.interaction.pointers_mut().begin(p.key, p.button, [p.x, p.y], p.timestamp, NodeId::NULL) {
                    Ok(slot) => {
                        slot.blocked = true;
                        r.outcome = PointerOutcomeFlags::MODAL_BARRIER;
                    }
                    Err(_) => self.refuse(em, out, p, r),
                }
                return false;
            }
            if active {
                if let Some(s) = self.interaction.pointers_mut().get_mut(p.key) {
                    s.buttons |= button_bit(p.button);
                    s.chorded = true;
                }
            } else {
                let target = p.hit.unwrap_or(NodeId::NULL);
                match self.interaction.pointers_mut().begin(p.key, p.button, [p.x, p.y], p.timestamp, target) {
                    Ok(slot) => slot.down_painted = p.painted.unwrap_or(NodeId::NULL),
                    Err(_) => { self.refuse(em, out, p, r); return false; }
                }
            }
        }
        let slot_before = self.interaction.pointers().get(p.key).copied();
        let primary = slot_before.map_or(em.primary, |s| s.primary);
        let em = em.with(p.key, primary);
        let cap = self.settle_capture(store, &em, out);
        let scrub_consumed_up = kind == InteractionEvent::PointerUp
            && slot_before.is_some_and(|s| s.scrub_consumed_buttons & button_bit(p.button) != 0);
        let scrub_owner_up = kind == InteractionEvent::PointerUp
            && slot_before.is_some_and(|s| s.scrub_chorded && p.button == s.down_button);
        if scrub_consumed_up {
            if let Some(s) = self.interaction.pointers_mut().get_mut(p.key) {
                s.scrub_consumed_buttons &= !button_bit(p.button);
            }
            r.outcome.insert(PointerOutcomeFlags::CONSUMED);
        } else if let Some(cap) = cap {
            cap.report(r);
            em.push(out, kind, cap.node, cap.flags());
        } else if scrub_owner_up {
            let down = slot_before.map(|s| s.down_target).filter(|&n| !n.is_null() && store.is_connected(n));
            if let Some(t) = down.or(p.hit) {
                r.outcome.insert(PointerOutcomeFlags::TARGETED);
                em.push(out, kind, t, EventFlags::EMPTY);
            }
        } else if let Some(hit) = p.hit {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            em.push(out, kind, hit, EventFlags::EMPTY);
        }
        let mut context_target = None;
        let mut begin_scrub = false;
        if kind == InteractionEvent::PointerDown
            && self.context_menu_on_secondary_down
            && p.button == 2
            && !active
            && cap.is_none()
        {
            context_target = p
                .painted
                .or(p.hit)
                .and_then(|h| self.context_menu_listener_target(store, h));
            begin_scrub = context_target.is_some();
        } else if kind == InteractionEvent::PointerUp {
            if !self.context_menu_on_secondary_down && p.button == 2 && cap.is_none()
                && let Some(slot) = slot_before.filter(|s| !s.chorded && s.down_button == 2 && s.buttons == button_bit(2))
            {
                context_target = self.resolve_secondary_up_context_target(store, slot, p);
            }
            if self.interaction.pointers_mut().release_button(p.key, p.button) == Some(0) {
                let _ = self.interaction.pointers_mut().end(p.key);
                if let Some(cap) = cap {
                    em.push(out, InteractionEvent::LostPointerCapture, cap.node, EventFlags::EMPTY);
                }
            }
        }
        if let Some(target) = context_target {
            self.push_context_menu(store, out, em.surface, target, p.timestamp, [p.x, p.y], em.menu_source(MenuInput::Pointer));
            r.outcome.insert(PointerOutcomeFlags::TARGETED | PointerOutcomeFlags::CONSUMED);
            if begin_scrub {
                self.begin_held_scrub(store, &em, target);
            }
        }
        false
    }

    /// The table is full: `PointerCancel` to the contact's hit target, nothing more until it ends.
    fn refuse(&self, em: &Emit<'_, '_>, out: &mut EventBatchBuf, p: &PointerProbe, r: &mut PointerResolution) {
        r.outcome = PointerOutcomeFlags::REFUSED;
        if let Some(hit) = p.hit {
            em.with(p.key, false).push(out, InteractionEvent::PointerCancel, hit, EventFlags::EMPTY);
        }
    }

    fn apply_down(
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf,
        p: &PointerProbe, r: &mut PointerResolution,
    ) -> bool {
        let at = [p.x, p.y];
        if p.press.is_some_and(|t| t.modal_barrier) {
            match self.interaction.pointers_mut().begin(p.key, 0, at, p.timestamp, NodeId::NULL) {
                Ok(slot) => {
                    slot.blocked = true;
                    r.outcome = PointerOutcomeFlags::MODAL_BARRIER;
                }
                Err(_) => self.refuse(em, out, p, r),
            }
            return false;
        }
        let primary = match self.interaction.pointer_down_with(p.key, at, p.timestamp, p.hit, |id| store.parent(id)) {
            Ok(primary) => primary,
            Err(_) => {
                self.refuse(em, out, p, r);
                return false;
            }
        };
        if primary {
            let click_target = p.hit.or(p.painted).unwrap_or(NodeId::NULL);
            let max_dist = if p.key.kind == PointerType::Touch {
                self.gesture.touch_slop_dp
            } else {
                self.gesture.mouse_drag_slop_px
            };
            r.click_count = self.interaction.record_primary_down(
                p.key.kind,
                click_target,
                at,
                p.timestamp,
                self.gesture.double_tap_ms.0,
                max_dist,
            );
        }
        let em = em.with(p.key, primary);
        self.emit_transitions(&em, out);
        if em.boundary_from_down_chain() {
            self.emit_down_chain(store, &em, out, p.hit.unwrap_or(NodeId::NULL), InteractionEvent::PointerEnter);
        }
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
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf,
        p: &PointerProbe, r: &mut PointerResolution,
    ) -> bool {
        let primary = self.primary_of(p.key);
        let em = em.with(p.key, primary);
        // A claim from the previous sample must settle before this move can cross slop.
        let cap = self.settle_app_capture(store, &em, out, r);
        if self.arena_move(store, &em, out, p, r) {
            return false;
        }
        if let Some(cap) = cap {
            cap.report(r);
            em.push(out, InteractionEvent::PointerMove, cap.node, cap.flags());
            return false;
        }
        let _ = self.interaction.pointer_move_with(p.key, p.hit, |id| store.parent(id));
        self.emit_transitions(&em, out);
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
        &mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf,
        p: &PointerProbe, r: &mut PointerResolution,
    ) -> bool {
        let primary = self.primary_of(p.key);
        let em = em.with(p.key, primary);
        let cap = self.settle_app_capture(store, &em, out, r);
        self.arena_up(store, p, r);
        if let Some(cap) = cap {
            cap.report(r);
            em.push(out, InteractionEvent::PointerUp, cap.node, cap.flags());
            em.push(out, InteractionEvent::LostPointerCapture, cap.node, EventFlags::EMPTY);
        } else if let Some(hit) = p.hit {
            r.outcome.insert(PointerOutcomeFlags::TARGETED);
            em.push(out, InteractionEvent::PointerUp, hit, EventFlags::EMPTY);
        }
        // Boundary events of the release (a released capture re-targets hover; a non-hovering
        // pointer leaves its down chain) follow `lostpointercapture` and precede the click (W3C).
        let leave = self.interaction.pointers().get(p.key)
            .filter(|_| em.boundary_from_down_chain())
            .map(|slot| self.press_chain_target(store, &em, slot));
        let released_on = self.released_on(store, p);
        let end = self.interaction.pointer_up_with(p.key, released_on, |id| store.parent(id));
        self.emit_transitions(&em, out);
        if let Some(target) = leave {
            self.emit_down_chain(store, &em, out, target, InteractionEvent::PointerLeave);
        }
        if let Some(clicked) = end.clicked {
            let detail = self.interaction.click_count();
            out.push_press_with_modifiers(em.surface, clicked, p.timestamp, p.x, p.y, detail, em.input_flags());
            r.clicked = Some(clicked);
            r.click_count = detail;
            r.outcome.insert(PointerOutcomeFlags::PRESSED);
        }
        true
    }

    /// What a release is on for the press. A finger or pen that stays where it went down is still on what was there then (it
    /// captures that, W3C), also when the page has moved under it: a blur has closed the keyboard, or a list has loaded above.
    fn released_on(&self, store: &NodeStore, p: &PointerProbe) -> Option<NodeId> {
        let slot = self.interaction.pointers().get(p.key).filter(|_| p.key.kind.captures_implicitly());
        slot.filter(|slot| {
            let [dx, dy] = [p.x - slot.down_xy[0], p.y - slot.down_xy[1]];
            dx.hypot(dy) <= self.gesture.touch_slop_dp
        })
        .map(|slot| slot.down_target)
        .filter(|&on| !on.is_null() && store.is_connected(on) && !self.is_hidden(store, on) && !self.is_inert_under_modal(store, on))
        .or(p.hit)
    }

    pub(super) fn apply_cancel(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf) -> bool {
        self.cancel_arenas(store, em.key, em.timestamp);
        if em.key.id == NV_POINTER_ID_ALL || self.interaction.scrub().owns(em.key) {
            self.scrub_trigger = None;
        }
        if em.key.id != NV_POINTER_ID_ALL {
            // W3C order: `pointercancel`, `lostpointercapture`, then the boundary events.
            let primary = self.interaction.pointers().get(em.key).is_none_or(|s| s.primary);
            self.emit_cancel(store, em, out);
            let _ = self.interaction.pointer_cancel(em.key);
            self.emit_transitions(&em.with(em.key, primary), out);
            return true;
        }
        let (keys, n) = self.interaction.pointers().keys();
        for &key in &keys[..n] {
            self.emit_cancel(store, &em.with(key, em.primary), out);
        }
        let _ = self.interaction.pointer_cancel_all();
        self.emit_transitions(em, out);
        true
    }

    /// The app loses `em.key`, still in the table: its pending capture is processed first, as
    /// before every pointer event (W3C), then `pointercancel` goes to its capture target (else
    /// its down target), followed by `lostpointercapture` and (non-hovering pointers) the down
    /// chain's `pointerleave`. A blocked pointer was never the app's or is already cancelled.
    pub(super) fn emit_cancel(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf) {
        let Some(slot) = self.interaction.pointers().get(em.key).copied().filter(|s| !s.blocked) else {
            return;
        };
        let em = &em.with(em.key, slot.primary);
        let target = self.press_chain_target(store, em, &slot);
        if let Some(cap) = self.settle_capture(store, em, out) {
            em.push(out, InteractionEvent::PointerCancel, cap.node, cap.flags());
            em.push(out, InteractionEvent::LostPointerCapture, cap.node, EventFlags::EMPTY);
        } else if !target.is_null() {
            em.push(out, InteractionEvent::PointerCancel, target, EventFlags::EMPTY);
        }
        if em.boundary_from_down_chain() {
            self.emit_down_chain(store, em, out, target, InteractionEvent::PointerLeave);
        }
    }

    /// The active chain belongs only to its own contact. Never route a secondary loss
    /// through the primary finger, or a removed target's loss to its replacement.
    pub(super) fn surviving_press_ancestor(&self, store: &NodeStore, key: PointerKey, exclude: NodeId) -> Option<NodeId> {
        if self.interaction.active_key() != Some(key) {
            return None;
        }
        self.interaction.active_chain().iter().copied().find(|&n| n != exclude && store.is_connected(n))
    }

    /// The tracker prunes disconnected entries from the primary press chain. Reuse its
    /// nearest surviving ancestor before hit testing a contact that has no retained chain.
    fn press_chain_target(&self, store: &NodeStore, em: &Emit<'_, '_>, slot: &PointerSlot) -> NodeId {
        if slot.down_target.is_null() || store.is_connected(slot.down_target) {
            return slot.down_target;
        }
        if let Some(node) = self.surviving_press_ancestor(store, em.key, NodeId::NULL) {
            return node;
        }
        let [x, y] = if em.ev.is_some_and(|ev| ev.pointer_id() == em.key.id) { em.at } else { slot.last_xy };
        self.hit_test_interaction(store, x, y).unwrap_or(ROOT_NODE_ID)
    }

    /// Per-pointer `PointerEnter` (top-down) or `PointerLeave` (bottom-up) over `target`'s chain,
    /// recomputed from the tree (nothing is stored per pointer).
    fn emit_down_chain(&mut self, store: &NodeStore, em: &Emit<'_, '_>, out: &mut EventBatchBuf, target: NodeId, kind: InteractionEvent) {
        if target.is_null() || !store.is_connected(target) {
            return;
        }
        let chain = self.interaction.ancestor_chain(Some(target), |id| store.parent(id));
        if kind == InteractionEvent::PointerEnter {
            for &node in chain.iter().rev() {
                em.push(out, kind, node, EventFlags::NO_BUBBLE);
            }
        } else {
            for &node in chain {
                em.push(out, kind, node, EventFlags::NO_BUBBLE);
            }
        }
    }

    /// `key`'s `isPrimary` (an inactive pointer: what it would be).
    #[inline]
    fn primary_of(&self, key: PointerKey) -> bool {
        self.interaction.pointers().would_be_primary(key)
    }

    /// Non-bubbling `PointerLeave` (bottom-up) then `PointerEnter` (top-down) for the tracker's
    /// latest hover transition.
    pub(super) fn emit_transitions(&self, em: &Emit<'_, '_>, out: &mut EventBatchBuf) {
        let tracker = &self.interaction;
        for &node in tracker.exited() {
            em.push(out, InteractionEvent::PointerLeave, node, EventFlags::NO_BUBBLE);
        }
        for &node in tracker.entered() {
            em.push(out, InteractionEvent::PointerEnter, node, EventFlags::NO_BUBBLE);
        }
    }
}
