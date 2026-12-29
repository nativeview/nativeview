//! Multi-node [`RoomBroker`] attachment, self-echo suppression, local-only inbound application,
//! and debounced CRDT anti-entropy resync bridge for [`RoomRegistry`].

mod resync;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use nativeview_crdt::PeerId;
use nativeview_sync::{
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PersonId, RoomId, RoomPolicy,
};

use super::encode::{current_epoch_ms, encode_peer_left_into_stack};
use super::{BrokerAttachment, RegistryShared, RoomRegistry, WireOutboundHook};
use crate::SyncServerError;
use crate::broker::{
    RoomBroker, RoomBrokerBridgeGuard, RoomBrokerKind, RoomBrokerNotification,
    next_broker_node_id, with_encoded_room_packet,
};
use resync::{
    apply_remote_presence_packet, apply_remote_sync_packet, emit_all_rooms_resync,
    respond_to_resync_request,
};

/// RAII guard unregistering a [`crate::SyncWireServer`] outbound flush hook from [`RoomRegistry`].
pub(crate) struct WireOutboundHookGuard {
    detach: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl Drop for WireOutboundHookGuard {
    fn drop(&mut self) {
        if let Some(detach) = self.detach.take() {
            detach();
        }
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Attaches a horizontal multi-node [`RoomBroker`] using a process-unique non-zero node ID.
    ///
    /// Dropping the returned [`RoomBrokerBridgeGuard`] cleanly detaches both the outbound publish
    /// hook and the inbound broker subscription without forming any reference cycle.
    pub fn attach_broker(&self, broker: Arc<dyn RoomBroker>) -> RoomBrokerBridgeGuard {
        let node_id = next_broker_node_id().max(1);
        self.attach_broker_nonzero(node_id, broker)
    }

    /// Attaches a horizontal multi-node [`RoomBroker`] using an explicit non-zero `node_id` for
    /// self-echo suppression.
    pub fn attach_broker_with_node_id(
        &self,
        node_id: u64,
        broker: Arc<dyn RoomBroker>,
    ) -> Result<RoomBrokerBridgeGuard, SyncServerError> {
        if node_id == 0 {
            return Err(SyncServerError::InvalidConfig(
                "room broker node_id must be non-zero",
            ));
        }
        Ok(self.attach_broker_nonzero(node_id, broker))
    }

    fn attach_broker_nonzero(
        &self,
        node_id: u64,
        broker: Arc<dyn RoomBroker>,
    ) -> RoomBrokerBridgeGuard {
        let attachment_id = self
            .shared
            .next_attachment_id
            .fetch_add(1, Ordering::Relaxed);
        {
            let mut guard = self.shared.broker.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(BrokerAttachment {
                attachment_id,
                node_id,
                broker: Arc::clone(&broker),
            });
            self.shared.broker_attached.store(true, Ordering::Release);
        }

        let weak_cb = Arc::downgrade(&self.shared);
        let subscription = broker.subscribe(Arc::new(move |notification| {
            handle_broker_notification(&weak_cb, attachment_id, node_id, notification);
        }));

        let weak_detach = Arc::downgrade(&self.shared);
        RoomBrokerBridgeGuard::new(node_id, subscription, move || {
            if let Some(shared) = weak_detach.upgrade() {
                let mut guard = shared.broker.lock().unwrap_or_else(|e| e.into_inner());
                if guard
                    .as_ref()
                    .is_some_and(|a| a.attachment_id == attachment_id)
                {
                    *guard = None;
                    shared.broker_attached.store(false, Ordering::Release);
                }
            }
        })
    }

    /// Returns `true` if a [`RoomBroker`] is currently attached to this registry.
    #[inline]
    pub fn has_broker(&self) -> bool {
        self.shared.broker_attached.load(Ordering::Acquire)
    }

    /// Triggers an immediate anti-entropy state exchange (`StateSnapshot`, local presence
    /// snapshot, and `ResyncRequest`) for all registered rooms over the attached [`RoomBroker`].
    pub fn request_broker_resync(&self) {
        if !self.has_broker() {
            return;
        }
        emit_all_rooms_resync(&self.shared);
    }

    pub(crate) fn install_wire_outbound_hook(
        &self,
        hook: WireOutboundHook,
    ) -> WireOutboundHookGuard {
        let hook_id = self
            .shared
            .next_attachment_id
            .fetch_add(1, Ordering::Relaxed);
        {
            let mut guard = self
                .shared
                .wire_outbound_hook
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = Some((hook_id, hook));
        }
        let weak = Arc::downgrade(&self.shared);
        WireOutboundHookGuard {
            detach: Some(Box::new(move || {
                if let Some(shared) = weak.upgrade() {
                    let mut guard = shared
                        .wire_outbound_hook
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.as_ref().is_some_and(|(id, _)| *id == hook_id) {
                        *guard = None;
                    }
                }
            })),
        }
    }

    #[inline]
    pub(crate) fn publish_broker_packet(
        &self,
        kind: RoomBrokerKind,
        room_id: RoomId,
        payload: &[u8],
    ) {
        publish_packet_for_shared(&self.shared, kind, room_id, payload);
    }

    #[inline]
    pub(crate) fn publish_broker_peer_left(&self, room_id: RoomId, peer_id: PeerId, now_ms: u64) {
        if !self.shared.broker_attached.load(Ordering::Acquire) {
            return;
        }
        let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        if let Some(written) = encode_peer_left_into_stack(room_id, peer_id, now_ms, &mut stack) {
            publish_packet_for_shared(
                &self.shared,
                RoomBrokerKind::PresenceLeave,
                room_id,
                &stack[..written],
            );
        }
    }
}

#[inline]
pub(super) fn try_publish_packet_for_shared<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    kind: RoomBrokerKind,
    room_id: RoomId,
    payload: &[u8],
) -> bool {
    if !shared.broker_attached.load(Ordering::Acquire) {
        return true;
    }
    let target = {
        let guard = shared.broker.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|a| (a.node_id, Arc::clone(&a.broker)))
    };
    if let Some((node_id, broker)) = target {
        return with_encoded_room_packet(kind, node_id, room_id, payload, |frame| {
            broker.try_publish_packet(frame)
        })
        .unwrap_or(true);
    }
    true
}

#[inline]
pub(super) fn publish_packet_for_shared<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    kind: RoomBrokerKind,
    room_id: RoomId,
    payload: &[u8],
) {
    if !try_publish_packet_for_shared(shared, kind, room_id, payload)
        && let Some(room) = shared.get_room(room_id)
    {
        room.lock()
            .unwrap_or_else(|e| e.into_inner())
            .needs_broker_resync = true;
    }
}

#[inline]
fn is_current_attachment<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    attachment_id: u64,
) -> bool {
    if !shared.broker_attached.load(Ordering::Acquire) {
        return false;
    }
    let guard = shared.broker.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .is_some_and(|a| a.attachment_id == attachment_id)
}

pub(super) fn clone_wire_hook<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
) -> Option<WireOutboundHook> {
    shared
        .wire_outbound_hook
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, hook)| Arc::clone(hook))
}

fn handle_broker_notification<P: RoomPolicy + Send + 'static>(
    weak: &Weak<RegistryShared<P>>,
    attachment_id: u64,
    my_node_id: u64,
    notification: RoomBrokerNotification<'_>,
) {
    let Some(shared) = weak.upgrade() else {
        return;
    };
    if !is_current_attachment(&shared, attachment_id) {
        return;
    }
    match notification {
        RoomBrokerNotification::Packet(view) => {
            if view.origin_node_id == my_node_id {
                return;
            }
            match view.kind {
                RoomBrokerKind::CrdtDelta | RoomBrokerKind::StateSnapshot => {
                    apply_remote_sync_packet(&shared, view);
                }
                RoomBrokerKind::PresenceUpdate | RoomBrokerKind::PresenceLeave => {
                    apply_remote_presence_packet(&shared, view);
                }
                RoomBrokerKind::ResyncRequest => {
                    respond_to_resync_request(&shared, view.room_id);
                    // The other node may have been cut off when access changed.
                    recheck_access(&shared, None, Some(view.room_id));
                }
                RoomBrokerKind::RecheckAccess => {
                    let person = match core::str::from_utf8(view.payload) {
                        Ok("") => None,
                        // Rather ask about too many than about nobody.
                        id => id.ok().and_then(|id| PersonId::new(id).ok()),
                    };
                    let room = (view.room_id.raw() != 0).then_some(view.room_id);
                    recheck_access(&shared, person.as_ref(), room);
                }
            }
        }
        RoomBrokerNotification::ResyncRequired => {
            emit_all_rooms_resync(&shared);
            recheck_access(&shared, None, None);
        }
    }
}

/// Asks the policy of this node again, and sends what follows from it.
fn recheck_access<P: RoomPolicy + Send + 'static>(
    shared: &Arc<RegistryShared<P>>,
    person: Option<&PersonId>,
    room: Option<RoomId>,
) {
    let registry = RoomRegistry {
        shared: Arc::clone(shared),
    };
    let now_ms = current_epoch_ms();
    let wire_hook = clone_wire_hook(shared);
    let mut outbound = Vec::new();
    let drained = wire_hook.is_some().then_some(&mut outbound);
    for (room_id, peer) in registry.recheck_local(person, room, now_ms, drained) {
        registry.publish_broker_peer_left(room_id, peer, now_ms);
    }
    if !outbound.is_empty()
        && let Some(hook) = wire_hook
    {
        hook(&mut outbound);
    }
}
