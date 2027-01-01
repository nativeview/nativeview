//! What the surface tells a gesture engine about a contact that is down ([`ContactNotice`]). Recognizers see a contact
//! before the listeners of the app do, so without it a row would begin to swipe under a finger that went down at the edge
//! of the screen, where the navigator around it has the first say.

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, SurfaceId, ValidatedEvent};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::{NodeId, NodeStore};

use super::{EventCx, EventRegistry, capture::pointer_key_of};

/// What a node says about a contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactNotice {
    /// The node has the first say and still decides, as a navigator does about a press at its edge. Drags of other nodes
    /// wait for it. Taps and holds do not.
    Deciding,
    /// The node does not want the contact. Whoever waited goes on.
    Declined,
    /// The node dragged first. The contact is out for every recognizer.
    Taken,
    /// The node claimed the contact as it went down, as a slider does. It is out for the gestures around the node.
    Grabbed,
}

/// Hears of the notices of a surface: the contact, and the node that says it.
pub type ContactWatcher = Rc<dyn Fn(&NodeStore, SurfaceId, PointerKey, NodeId, ContactNotice)>;

impl EventCx<'_, ValidatedEvent<'_>> {
    /// Tells the gesture engine what the current node decided about the contact of this event.
    pub(super) fn notify_contact(&self, notice: ContactNotice) {
        if let Some(key) = self.pointer_key() {
            for (_, watcher) in self.contact_watchers {
                watcher(self.store, self.event.surface(), key, self.current_target, notice);
            }
        }
    }
}

impl EventRegistry {
    /// Calls `watcher` with every [`ContactNotice`] of this surface. Once per `key`.
    pub(crate) fn ensure_contact_watcher(&mut self, key: u64, watcher: impl FnOnce() -> ContactWatcher) {
        if self.contact_watchers.iter().all(|(known, _)| *known != key) {
            self.contact_watchers.push((key, watcher()));
        }
    }

    /// Tells of a claim that the press `ev` itself made, whoever asked for it: a declared capture mode, a listener or an
    /// interceptor.
    pub(super) fn notify_grab(&self, store: &NodeStore, ev: &ValidatedEvent<'_>) {
        if self.contact_watchers.is_empty() || ev.interaction() != Some(InteractionEvent::PointerDown) {
            return;
        }
        if let Some(key) = pointer_key_of(ev)
            && let Some(owner) = self.pointer_captures.claimant(key)
        {
            for (_, watcher) in &self.contact_watchers {
                watcher(store, ev.surface(), key, owner, ContactNotice::Grabbed);
            }
        }
    }
}
