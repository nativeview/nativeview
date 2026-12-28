//! Pointers over an open transient overlay (a context menu). The contact that opened it, a held
//! mouse button or a long-pressing finger, keeps scrubbing it through the core pointer stage until
//! it is released; a later touch taps it.

use nativeview_abi::{EventBatchBuf, InteractionEvent, NodeId, PointerEventInput, ScrubTarget, TimestampUs};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_layout::{PointerOutcomeFlags, PointerResolution};

use crate::session::{now_us, DesktopSession};
use crate::{DesktopApp, DesktopHostError};

pub(super) const MOUSE: PointerKey = PointerKey::new(PointerType::Mouse, 1);

/// Per-button mouse state for an open transient overlay (context menu): tracks which buttons'
/// downs were consumed by the overlay (so only matching button ups are suppressed) and which
/// specific mouse button owns an active held-scrub session.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct TransientOverlayMouseState {
    suppress_up_mask: u8,
    scrub_button: Option<u8>,
}

impl TransientOverlayMouseState {
    #[inline]
    const fn bit(button: u8) -> u8 {
        if button < 8 { 1u8 << button } else { 0 }
    }

    #[inline]
    pub(crate) fn mark_consumed_down(&mut self, button: u8) {
        self.suppress_up_mask |= Self::bit(button);
    }

    #[inline]
    pub(crate) fn mark_scrub_owner(&mut self, button: u8) {
        self.suppress_up_mask |= Self::bit(button);
        self.scrub_button = Some(button);
    }

    /// Consumes a matching `PointerUp(button)` for the transient overlay, returning
    /// `Some(is_scrub_owner)` when this button's down was owned by the overlay.
    #[inline]
    pub(crate) fn take_up(&mut self, button: u8) -> Option<bool> {
        let is_owner = self.scrub_button == Some(button);
        let mask = Self::bit(button);
        if is_owner {
            self.scrub_button = None;
            self.suppress_up_mask &= !mask;
            return Some(true);
        }
        if (self.suppress_up_mask & mask) != 0 {
            self.suppress_up_mask &= !mask;
            return Some(false);
        }
        None
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.suppress_up_mask = 0;
        self.scrub_button = None;
    }
}

impl<A: DesktopApp> DesktopSession<A> {
    fn overlay_scrub(&self) -> Option<PointerKey> {
        self.replica.backend().layout_tree().scene().host_scrub()
    }

    /// Whether the contact that opened the transient overlay is still scrubbing it.
    pub(super) fn is_scrubbing_overlay(&self) -> bool {
        self.overlay_scrub().is_some()
    }

    /// A long press fired in `events`: opens the overlay of the node it asked for a menu, which
    /// the finger, still down, then scrubs. Returns whether it opened.
    pub(crate) fn open_held_overlay(&mut self, events: &mut EventBatchBuf) -> bool {
        let Some(contact) = self.replica.backend().interaction_tracker().scrub().contact() else { return false };
        let request = events
            .as_validated()
            .iter()
            .find(|ev| ev.interaction() == Some(InteractionEvent::ContextMenu))
            .map(|ev| (ev.node(), ev.x(), ev.y()));
        let (Some((target, x, y)), Some(ov)) = (request, self.transient_overlay.as_mut()) else { return false };
        let (w, h) = (self.viewport.width, self.viewport.height);
        let opened = ov.try_open_in_backend(self.replica.backend(), self.replica.store(), target, x, y, w, h, self.surface_id, TimestampUs(now_us()), events, contact.kind == PointerType::Touch);
        if opened {
            let _ = self.scrub_overlay(events, InteractionEvent::PointerDown, contact, x, y);
        }
        opened
    }

    /// Feeds one sample of `contact` to the core scrub, over whatever the overlay shows at
    /// `(x, y)`.
    pub(super) fn scrub_overlay(
        &mut self,
        events: &mut EventBatchBuf,
        kind: InteractionEvent,
        contact: PointerKey,
        x: f32,
        y: f32,
    ) -> (Option<ScrubTarget>, PointerResolution) {
        let target = self.transient_overlay_target(x, y);
        let input = PointerEventInput {
            pointer_id: contact.id,
            pointer_type: contact.kind.as_u8(),
            ..PointerEventInput::at(self.surface_id, NodeId::NULL, TimestampUs(now_us()), kind, x, y)
        };
        let r = self.resolve_raw_sample(events, |raw| {
            raw.push_pointer_scrub(input, target);
            Ok(())
        });
        (target, r)
    }

    /// The overlay closed under a held contact (a dismissal, Escape): ends the scrub without
    /// activation. Returns whether a highlight changed.
    pub(crate) fn end_closed_overlay_scrub(&mut self, events: &mut EventBatchBuf) -> bool {
        let open = self.transient_overlay.as_ref().is_some_and(|o| o.is_open());
        !open && self.cancel_overlay_scrub(events)
    }

    /// Ends the scrub without activation; returns whether a highlight changed.
    pub(super) fn cancel_overlay_scrub(&mut self, events: &mut EventBatchBuf) -> bool {
        let Some(contact) = self.overlay_scrub() else { return false };
        let (x, y) = self.cursor_logical;
        let changed = self.scrub_overlay(events, InteractionEvent::PointerCancel, contact, x, y).1.changed;
        // A finger hovers only while it scrubs; a mouse still is where it was.
        let hovered = contact.kind == PointerType::Touch
            && self
                .transient_overlay
                .as_mut()
                .is_some_and(|ov| ov.is_open() && ov.handle_pointer_move(OFF_SURFACE.0, OFF_SURFACE.1).visual_changed);
        changed | hovered
    }

    /// The held contact moved: returns whether a highlight changed.
    pub(super) fn move_overlay_scrub(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let Some(contact) = self.overlay_scrub() else { return Ok(false) };
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let (target, r) = self.scrub_overlay(&mut events, InteractionEvent::PointerMove, contact, x, y);
        let mut visual_changed = r.changed;
        if contact.kind == PointerType::Touch
            && let Some(ov) = self.transient_overlay.as_mut()
        {
            // The overlay highlights its rows by hover, which a finger only has while it scrubs.
            let row = matches!(target, Some(ScrubTarget::Host(_))) && r.outcome.contains(PointerOutcomeFlags::TARGETED);
            let (hx, hy) = if row { (x, y) } else { OFF_SURFACE };
            visual_changed |= ov.handle_pointer_move(hx, hy).visual_changed;
        }
        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.event_batch_scratch = events;
        res
    }

    /// The held contact was released: activates the overlay row or scene node under it.
    pub(super) fn release_overlay_scrub(&mut self, x: f32, y: f32, button: u8) -> Result<bool, DesktopHostError> {
        let Some(contact) = self.overlay_scrub() else { return Ok(false) };
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let (target, r) = self.scrub_overlay(&mut events, InteractionEvent::PointerUp, contact, x, y);
        let mut visual_changed = r.changed;
        if r.outcome.contains(PointerOutcomeFlags::TARGETED)
            && matches!(target, Some(ScrubTarget::Host(_)))
            && let Some(ov) = self.transient_overlay.as_mut()
        {
            visual_changed |= ov
                .handle_pointer_down_in_backend(
                    self.replica.backend(),
                    self.replica.store(),
                    x,
                    y,
                    button,
                    self.surface_id,
                    TimestampUs(now_us()),
                    &mut events,
                )
                .visual_changed;
        }
        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.event_batch_scratch = events;
        res
    }

    /// Touch contact `id` while the overlay is involved (`None`: it is the scene's): the finger
    /// that opened it scrubs, a second one ends that, and any other taps the overlay on its down.
    pub(super) fn touch_overlay(
        &mut self,
        kind: InteractionEvent,
        id: u32,
        x: f32,
        y: f32,
    ) -> Option<Result<bool, DesktopHostError>> {
        let key = PointerKey::new(PointerType::Touch, id);
        if kind == InteractionEvent::PointerDown {
            if self.transient_overlay_touch == Some(id) {
                self.transient_overlay_touch = None;
            }
            if !self.transient_overlay.as_ref().is_some_and(|o| o.is_open()) {
                return None;
            }
        } else if self.overlay_scrub() != Some(key) {
            // The rest of a contact the overlay took on its down, or that outlived its scrub.
            let ends = kind != InteractionEvent::PointerMove;
            let owned = self.transient_overlay_touch == Some(id);
            if owned && ends {
                self.transient_overlay_touch = None;
            }
            return owned.then_some(Ok(false));
        }
        match kind {
            InteractionEvent::PointerMove => return Some(self.move_overlay_scrub(x, y)),
            InteractionEvent::PointerUp => return Some(self.release_overlay_scrub(x, y, 0)),
            _ => {}
        }
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let changed = if kind == InteractionEvent::PointerCancel || self.is_scrubbing_overlay() {
            self.cancel_overlay_scrub(&mut events)
        } else {
            let ts = TimestampUs(now_us());
            self.transient_overlay
                .as_mut()
                .is_some_and(|ov| {
                    ov.handle_pointer_down_in_backend(
                        self.replica.backend(),
                        self.replica.store(),
                        x,
                        y,
                        0,
                        self.surface_id,
                        ts,
                        &mut events,
                    )
                    .visual_changed
                })
        };
        if kind == InteractionEvent::PointerDown {
            self.transient_overlay_touch = Some(id);
        }
        let res = self.finalize_input_turn(&mut events, changed);
        self.event_batch_scratch = events;
        Some(res)
    }
}

/// Where no overlay row is.
const OFF_SURFACE: (f32, f32) = (-1.0, -1.0);
