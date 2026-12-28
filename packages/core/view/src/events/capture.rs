//! App-facing W3C pointer capture (`setPointerCapture` / `releasePointerCapture` /
//! `hasPointerCapture`) on [`EventCx`]: listeners queue requests the runtime applies as the
//! pointer's pending capture before its next sample (`GotPointerCapture` / `LostPointerCapture`
//! follow from the core pointer-resolution stage).
//!
//! `hasPointerCapture` answers from [`CaptureMirror`]: the pending capture target of every pointer
//! as the app last learnt it, from the routing of the events it receives (a captured sample
//! carries `CAPTURE | NO_BUBBLE`, a capturing `PointerDown` carries `CAPTURE` and captures to its
//! target's capture owner, `Got/LostPointerCapture` name their node) and from its own requests,
//! so it holds inside an implicitly captured touch `pointerdown` and inside `GotPointerCapture`.

use nativeview_abi::{EventFlags, InteractionEvent, ValidatedEvent, is_pointer_kind};
use nativeview_engine::ext::input::pointer_norm_owner;
use nativeview_engine::tracker::{
    MAX_ACTIVE_POINTERS, PointerCaptureRequest, PointerCaptureRequests, PointerKey, PointerType,
};
use nativeview_store::{NodeId, NodeStore};

use super::{EventCx, EventRegistry};

const CAPTURED: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

/// The pointer of pointer event `ev` (`None` for non-pointer events).
fn pointer_key_of(ev: &ValidatedEvent<'_>) -> Option<PointerKey> {
    ev.interaction()
        .filter(|&k| is_pointer_kind(k))
        .and_then(|_| PointerType::try_from_u8(ev.pointer_type()))
        .map(|kind| PointerKey::new(kind, ev.pointer_id()))
}

/// The app-side view of each pointer's pending capture target (see the module docs). Inline,
/// bounded by [`MAX_ACTIVE_POINTERS`] (the oldest entry goes when an 11th pointer is captured).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CaptureMirror {
    entries: [(PointerKey, NodeId); MAX_ACTIVE_POINTERS],
    len: u8,
}

impl CaptureMirror {
    #[inline]
    fn slice(&self) -> &[(PointerKey, NodeId)] {
        &self.entries[..self.len as usize]
    }

    /// `key`'s pending capture target.
    pub(crate) fn get(&self, key: PointerKey) -> Option<NodeId> {
        self.slice()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|&(_, n)| n)
    }

    /// Records `key`'s pending capture target (`None`: not captured).
    pub(crate) fn set(&mut self, key: PointerKey, node: Option<NodeId>) {
        let len = self.len as usize;
        let at = self.slice().iter().position(|(k, _)| *k == key);
        let len = match at {
            Some(i) => {
                self.entries.copy_within(i + 1..len, i);
                len - 1
            }
            None if node.is_some() && len == MAX_ACTIVE_POINTERS => {
                self.entries.copy_within(1..len, 0);
                len - 1
            }
            None => len,
        };
        if let Some(node) = node {
            self.entries[len] = (key, node);
            self.len = (len + 1) as u8;
        } else {
            self.len = len as u8;
        }
    }

    /// Learns from pointer event `ev` before its listeners run.
    pub(crate) fn observe(&mut self, store: &NodeStore, ev: &ValidatedEvent<'_>) {
        let (Some(kind), Some(key)) = (ev.interaction(), pointer_key_of(ev)) else {
            return;
        };
        let target = ev.node();
        let flags = ev.flags();
        match kind {
            InteractionEvent::GotPointerCapture => self.set(key, Some(target)),
            InteractionEvent::LostPointerCapture => {
                if self.get(key) == Some(target) {
                    self.set(key, None);
                }
            }
            _ if flags.contains(CAPTURED) => self.set(key, Some(target)),
            InteractionEvent::PointerDown if flags.contains(EventFlags::CAPTURE) => {
                self.set(key, Some(pointer_norm_owner(store, target)));
            }
            InteractionEvent::PointerDown
            | InteractionEvent::PointerMove
            | InteractionEvent::PointerUp => {
                self.set(key, None);
            }
            _ => {}
        }
    }

    /// Forgets the pointer of `ev` once its release / cancel was dispatched (W3C: it no longer
    /// has a capture).
    pub(crate) fn observe_end(&mut self, ev: &ValidatedEvent<'_>) {
        if matches!(
            ev.interaction(),
            Some(InteractionEvent::PointerUp | InteractionEvent::PointerCancel)
        ) && ev.pointer_button() == 0
            && let Some(key) = pointer_key_of(ev)
        {
            self.set(key, None);
        }
    }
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
    let pending = captures.get(key);
    let next = if capture {
        Some(node)
    } else if pending == Some(node) {
        None
    } else {
        // W3C: releasing a node that does not hold the capture changes nothing.
        return true;
    };
    captures.set(key, next);
    let node = next.unwrap_or(NodeId::NULL);
    capture_requests.push(PointerCaptureRequest {
        key,
        node,
        capture: next.is_some(),
    });
    true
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
                .is_some_and(|key| self.captures.get(key) == Some(node))
    }
}

impl EventRegistry {
    /// Drains the capture requests of the last dispatch into `sink`.
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.capture_requests.drain(sink);
    }
}
