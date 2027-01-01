//! App-facing W3C pointer capture (`setPointerCapture` / `releasePointerCapture` /
//! `hasPointerCapture`) on [`EventCx`]: listeners queue requests the runtime applies as the
//! pointer's pending capture before its next sample (`GotPointerCapture` / `LostPointerCapture`
//! follow from the core pointer-resolution stage).
//!
//! `hasPointerCapture` answers from [`CaptureMirror`]: the pending capture target of every pointer
//! as the app last learnt it, from the routing of the events it receives (a captured sample
//! carries `CAPTURE`, only an explicit claim adds `NO_BUBBLE`. A capturing `PointerDown` names its
//! hit, `Got/LostPointerCapture` name their node) and from its own requests,
//! so it holds inside an implicitly captured touch `pointerdown` and inside `GotPointerCapture`.
//! A request stands until the host applies it: the rest of the sample was resolved before it.

use nativeview_abi::{
    InteractionEvent, NV_POINTER_ID_ALL, ValidatedEvent, is_pointer_kind,
};
use nativeview_engine::ext::input::capture_owner;
use nativeview_engine::tracker::{
    MAX_ACTIVE_POINTERS, PointerCaptureRequest, PointerCaptureRequests, PointerKey, PointerType,
};
use nativeview_store::{NodeId, NodeStore};

use super::{EventCx, EventRegistry};

/// The pointer of pointer event `ev` (`None` for non-pointer events).
fn pointer_key_of(ev: &ValidatedEvent<'_>) -> Option<PointerKey> {
    ev.interaction()
        .filter(|&k| is_pointer_kind(k))
        .and_then(|_| PointerType::try_from_u8(ev.pointer_type()))
        .map(|kind| PointerKey::new(kind, ev.pointer_id()))
}

#[derive(Debug, Clone, Copy, Default)]
struct Capture {
    key: PointerKey,
    /// `NULL`: the app asked to release the pointer.
    node: NodeId,
    explicit: bool,
    /// The app asked for this and the host has not applied it yet.
    requested: bool,
}

/// The pending target of each pointer, bounded by the core pointer table.
/// Evict the oldest entry when a surface receives more than it can track.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CaptureMirror {
    entries: [Capture; MAX_ACTIVE_POINTERS],
    len: u8,
}

impl CaptureMirror {
    fn slice(&self) -> &[Capture] {
        &self.entries[..self.len as usize]
    }

    fn get(&self, key: PointerKey) -> Option<Capture> {
        self.slice().iter().find(|c| c.key == key).copied()
    }

    fn set(&mut self, next: Capture) {
        let len = self.len as usize;
        if let Some(entry) = self.entries[..len].iter_mut().find(|c| c.key == next.key) {
            *entry = next;
            return;
        }
        if len == MAX_ACTIVE_POINTERS {
            self.entries.copy_within(1.., 0);
        } else {
            self.len += 1;
        }
        self.entries[self.len as usize - 1] = next;
    }

    fn clear(&mut self, key: PointerKey) {
        if let Some(i) = self.slice().iter().position(|c| c.key == key) {
            self.entries.copy_within(i + 1..self.len as usize, i);
            self.len -= 1;
        }
    }

    /// The down event names the hit. A declarative owner may be an ancestor.
    fn begin(&mut self, store: &NodeStore, key: PointerKey, hit: NodeId) {
        let owner = capture_owner(store, hit);
        self.set(Capture {
            key,
            node: owner.unwrap_or(hit),
            explicit: owner.is_some() || !key.kind.captures_implicitly(),
            requested: false,
        });
    }

    fn confirm(&mut self, store: &NodeStore, key: PointerKey, node: NodeId) {
        // The original Got event may arrive after an explicit claim on the same hit.
        if self.get(key).is_none_or(|c| c.node != node) {
            self.set(Capture {
                key,
                node,
                explicit: !key.kind.captures_implicitly() || capture_owner(store, node).is_some(),
                requested: false,
            });
        }
    }

    /// The node that has the pointer of `ev`, or gets it with its next sample.
    pub(crate) fn owner(&self, ev: &ValidatedEvent<'_>) -> Option<NodeId> {
        self.get(pointer_key_of(ev)?).map(|c| c.node).filter(|node| !node.is_null())
    }

    /// The node that claimed the pointer `key`. None while it is free, or only kept at its hit.
    fn claimant(&self, key: PointerKey) -> Option<NodeId> {
        self.get(key).filter(|c| c.explicit && !c.node.is_null()).map(|c| c.node)
    }

    /// The node that does not hear of `ev`: when a node takes the pointer from one inside it, the loss of that one
    /// bubbles up to it (W3C), but it has lost nothing. All others around it have to know.
    pub(crate) fn keeper(&self, ev: &ValidatedEvent<'_>) -> Option<NodeId> {
        if ev.interaction() != Some(InteractionEvent::LostPointerCapture) {
            return None;
        }
        self.owner(ev).filter(|owner| *owner != ev.node())
    }

    /// Learns from pointer event `ev` before its listeners run.
    pub(crate) fn observe(&mut self, store: &NodeStore, ev: &ValidatedEvent<'_>) {
        let (Some(kind), Some(key)) = (ev.interaction(), pointer_key_of(ev)) else {
            return;
        };
        let known = self.get(key);
        if known.is_some_and(|c| c.requested) {
            return;
        }
        let target = ev.node();
        match kind {
            InteractionEvent::LostPointerCapture => {
                if known.is_some_and(|c| c.node == target) {
                    self.clear(key);
                }
            }
            InteractionEvent::PointerDown if ev.pointer_button() == 0 && ev.is_capture() => {
                self.begin(store, key, target);
            }
            InteractionEvent::GotPointerCapture => self.confirm(store, key, target),
            _ if ev.is_capture() => self.set(Capture {
                key,
                node: target,
                explicit: !ev.bubbles(),
                requested: false,
            }),
            InteractionEvent::PointerDown
            | InteractionEvent::PointerMove
            | InteractionEvent::PointerUp => self.clear(key),
            _ => {}
        }
    }

    /// The host takes the requests over: from here on the samples tell where a pointer goes.
    fn requests_drained(&mut self) {
        let mut kept = 0;
        for i in 0..self.len as usize {
            let entry = self.entries[i];
            if !entry.node.is_null() {
                self.entries[kept] = Capture {
                    requested: false,
                    ..entry
                };
                kept += 1;
            }
        }
        self.len = kept as u8;
    }

    /// A chorded mouse up does not release the primary pointer. Cancellation always does.
    pub(crate) fn observe_end(&mut self, ev: &ValidatedEvent<'_>) {
        let cancelled = ev.interaction() == Some(InteractionEvent::PointerCancel);
        if cancelled && ev.pointer_id() == NV_POINTER_ID_ALL {
            self.len = 0;
        } else if (cancelled
            || (ev.interaction() == Some(InteractionEvent::PointerUp) && ev.pointer_button() == 0))
            && let Some(key) = pointer_key_of(ev)
        {
            self.clear(key);
        }
    }
}

/// Gives the pointer of `ev` to `node`, whose recognizer took it. Says no if it is claimed already.
pub(crate) fn claim_for(
    captures: &mut CaptureMirror,
    capture_requests: &mut PointerCaptureRequests,
    ev: &ValidatedEvent<'_>,
    node: NodeId,
) -> bool {
    pointer_key_of(ev).is_some_and(|key| captures.claimant(key).is_none())
        && request_capture_for(captures, capture_requests, ev, node, true)
}

/// Shared W3C sequential pointer-capture request helper for both [`EventCx`] and [`super::ViewInputCtx`].
pub(crate) fn request_capture_for(
    captures: &mut CaptureMirror,
    capture_requests: &mut PointerCaptureRequests,
    ev: &ValidatedEvent<'_>,
    node: NodeId,
    capture: bool,
) -> bool {
    let Some(key) = pointer_key_of(ev) else {
        return false;
    };
    let after_down = ev.interaction() != Some(InteractionEvent::PointerDown);
    request(captures, capture_requests, key, node, capture, after_down)
}

fn request(
    captures: &mut CaptureMirror,
    capture_requests: &mut PointerCaptureRequests,
    key: PointerKey,
    node: NodeId,
    capture: bool,
    after_down: bool,
) -> bool {
    if !capture && captures.get(key).is_none_or(|c| c.node != node) {
        return true;
    }
    // Forward even a same-target claim so the host marks its slot claimed too.
    let node = if capture { node } else { NodeId::NULL };
    captures.set(Capture {
        key,
        node,
        explicit: capture,
        requested: true,
    });
    capture_requests.push(PointerCaptureRequest { key, node, capture, after_down: capture && after_down });
    true
}

impl crate::MountCx<'_> {
    /// Gives `node` a pointer that the host only keeps at its hit, when a recognizer activates between samples.
    /// A released contact or an explicit owner always takes precedence.
    pub fn claim_implicit_pointer(&mut self, key: PointerKey, node: NodeId) -> bool {
        let events = &mut self.events;
        let captures = &mut events.pointer_captures;
        if captures.get(key).is_none_or(|c| c.explicit || c.node.is_null()) {
            return false;
        }
        request(captures, &mut events.capture_requests, key, node, true, true);
        events.post_dispatch.mark_claims(&events.capture_requests);
        true
    }
}

impl EventCx<'_, ValidatedEvent<'_>> {
    /// The pointer of the current event (`None` for non-pointer events).
    pub fn pointer_key(&self) -> Option<PointerKey> {
        pointer_key_of(&self.event)
    }

    /// Applies a request to the mirror (W3C sequential semantics against the pending target) and
    /// queues the pointer's resulting pending capture for the core.
    fn request_capture(&mut self, node: NodeId, capture: bool) -> bool {
        request_capture_for(
            self.captures,
            self.capture_requests,
            &self.event,
            node,
            capture,
        )
    }

    /// W3C `setPointerCapture`: routes the current event's pointer to `node` from its next
    /// sample on (`false` when the current event is not a pointer event). The core refuses a
    /// pointer that is no longer active or a disabled / disconnected `node`.
    pub fn set_pointer_capture(&mut self, node: NodeId) -> bool {
        self.request_capture(node, true)
    }

    /// W3C `releasePointerCapture`: releases the current event's pointer from `node`.
    pub fn release_pointer_capture(&mut self, node: NodeId) -> bool {
        self.request_capture(node, false)
    }

    /// W3C `hasPointerCapture`: `node` is the current event's pointer's pending capture target
    /// (see the module docs).
    pub fn has_pointer_capture(&self, node: NodeId) -> bool {
        !node.is_null()
            && self
                .pointer_key()
                .is_some_and(|key| self.captures.get(key).is_some_and(|c| c.node == node))
    }

    /// The node that claimed the current event's pointer, through a declared capture mode or
    /// `set_pointer_capture` (a listener that ran earlier in this dispatch included). `None` while
    /// the pointer is free or a touch or pen only captured its hit implicitly: that leaves an
    /// ancestor free to recognize a swipe.
    pub fn explicit_pointer_capture_target(&self) -> Option<NodeId> {
        self.captures.claimant(self.pointer_key()?)
    }

    /// Gives `node` the touches and pens that went down in it and that nobody claimed. For an event that names no
    /// pointer, as when the host tells that a gesture of `node` is active.
    pub fn claim_implicit_pointers(&mut self, node: NodeId) {
        for at in 0..self.captures.slice().len() {
            let Capture { key, node: hit, explicit, .. } = self.captures.entries[at];
            let mut around = std::iter::successors(Some(hit), |&at| self.store.parent(at));
            if !explicit && !hit.is_null() && around.any(|at| at == node) {
                request(self.captures, self.capture_requests, key, node, true, true);
            }
        }
    }
}

impl EventRegistry {
    /// Drains the capture requests of the last dispatch into `sink`.
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.pointer_captures.requests_drained();
        self.capture_requests.drain(sink);
    }
}

#[cfg(test)]
mod tests;
