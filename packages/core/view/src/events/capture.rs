//! App-facing W3C pointer capture (`setPointerCapture` / `releasePointerCapture` /
//! `hasPointerCapture`) on [`EventCx`]: listeners queue requests the runtime applies as the
//! pointer's pending capture before its next sample (`GotPointerCapture` / `LostPointerCapture`
//! follow from the core pointer-resolution stage).

use nativeview_abi::{EventFlags, ValidatedEvent, is_pointer_kind};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType, MAX_ACTIVE_POINTERS};
use nativeview_store::NodeId;
use smallvec::SmallVec;

use super::{EventCx, EventRegistry};

/// Undrained requests, the latest per pointer (inline, bounded by the active-pointer capacity).
pub(crate) type CaptureRequests = SmallVec<[PointerCaptureRequest; MAX_ACTIVE_POINTERS]>;

impl EventCx<'_, ValidatedEvent<'_>> {
    /// The pointer of the current event (`None` for non-pointer events).
    pub fn pointer_key(&self) -> Option<PointerKey> {
        self.event
            .interaction()
            .filter(|&k| is_pointer_kind(k))
            .and_then(|_| PointerType::try_from_u8(self.event.pointer_type()))
            .map(|kind| PointerKey::new(kind, self.event.pointer_id()))
    }

    fn request_capture(&mut self, node: NodeId, capture: bool) -> bool {
        let Some(key) = self.pointer_key() else {
            return false;
        };
        self.capture_requests.retain(|r| r.key != key);
        if self.capture_requests.len() == MAX_ACTIVE_POINTERS {
            // Undrained requests (no runtime) stay bounded: the oldest pointer's request goes.
            let _ = self.capture_requests.remove(0);
        }
        self.capture_requests.push(PointerCaptureRequest { key, node, capture });
        true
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

    /// W3C `hasPointerCapture`: `node` holds (or was just asked to hold) the current event's
    /// pointer — the latest request of this dispatch, else the event was delivered captured to
    /// `node`.
    pub fn has_pointer_capture(&self, node: NodeId) -> bool {
        let Some(key) = self.pointer_key() else {
            return false;
        };
        if let Some(r) = self.capture_requests.iter().rfind(|r| r.key == key) {
            return r.capture && r.node == node;
        }
        self.event.flags().contains(EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE)) && self.target == node
    }
}

impl EventRegistry {
    /// Drains the capture requests of the last dispatch into `sink`.
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        for r in self.capture_requests.drain(..) {
            sink(r);
        }
    }
}
