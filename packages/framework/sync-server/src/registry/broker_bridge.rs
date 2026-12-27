//! Multi-node [`RoomBroker`] attachment, self-echo suppression, local-only inbound application,
//! and debounced CRDT anti-entropy resync bridge for [`RoomRegistry`].

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use bytes::Bytes;
use nativeview_crdt::{MAX_WIRE_BYTES, PeerId, VersionVector};
use nativeview_sync::{
    OutboundPacket, PRESENCE_SINGLE_UPDATE_BUF_LEN, PeopleUpdate, PersonId, RoomId, RoomPolicy,
    SessionId, SyncBody, SyncError, SyncFrame,
};

use super::access::encode_people;
use super::encode::{
    current_epoch_ms, encode_local_presence_snapshot_bytes, encode_peer_left_into_stack,
    notify_ui_presence_if_interested, notify_ui_sync,
};
use super::{BrokerAttachment, RegistryShared, RoomRegistry, WireOutboundHook};
use crate::SyncServerError;
use crate::broker::{
    RoomBroker, RoomBrokerBridgeGuard, RoomBrokerKind, RoomBrokerNotification,
    RoomBrokerPacketView, next_broker_node_id, with_encoded_room_packet,
};

/// Debounce window suppressing duplicate identical `StateSnapshot` broadcasts when multiple peer
/// nodes reconnect and send `ResyncRequest` simultaneously (`250 ms`).
const RESYNC_SNAPSHOT_DEBOUNCE_MS: u64 = 250;

/// Minimum cooldown between recovery `ResyncRequest` packets emitted after a remote delta error.
const RESYNC_REQUEST_COOLDOWN_MS: u64 = 250;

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
fn try_publish_packet_for_shared<P: RoomPolicy + Send + 'static>(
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
fn publish_packet_for_shared<P: RoomPolicy + Send + 'static>(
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

fn clone_wire_hook<P: RoomPolicy + Send + 'static>(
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

fn apply_remote_sync_packet<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    view: RoomBrokerPacketView<'_>,
) {
    let Ok(frame) = SyncFrame::decode(view.payload, MAX_WIRE_BYTES) else {
        return;
    };
    if frame.room_id != view.room_id {
        return;
    }
    if let SyncBody::People(update) = &frame.body {
        apply_remote_people(shared, view.room_id, update);
        return;
    }
    let now_ms = current_epoch_ms();
    let wire_hook = clone_wire_hook(shared);
    let mut outbound: Vec<(SessionId, OutboundPacket)> = Vec::new();
    let mut request_resync = false;
    let Some(room) = shared.get_room(view.room_id) else {
        return;
    };
    {
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        match entry
            .room
            .apply_remote_sync_frame(frame, view.payload, now_ms)
        {
            Ok(Some(bytes)) => {
                let _ = entry.announce_people(view.room_id, false);
                if !entry.ui_subs.is_empty() {
                    notify_ui_sync(&mut entry.ui_subs, bytes, None);
                }
                if wire_hook.is_some() && entry.room.has_pending_outbound() {
                    let _ = entry.room.drain_all_outbound(&mut outbound);
                }
            }
            Ok(None) => {}
            Err(SyncError::OutOfOrderGapLimitExceeded { .. }) => {
                let allow = entry
                    .last_resync_request_ms
                    .is_none_or(|prev| now_ms.saturating_sub(prev) >= RESYNC_REQUEST_COOLDOWN_MS);
                if allow {
                    entry.last_resync_request_ms = Some(now_ms);
                    request_resync = true;
                }
            }
            Err(_) => {}
        }
    }
    if !outbound.is_empty()
        && let Some(hook) = wire_hook
    {
        hook(&mut outbound);
    }
    if request_resync {
        publish_packet_for_shared(shared, RoomBrokerKind::ResyncRequest, view.room_id, &[]);
    }
}

fn apply_remote_people<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    room_id: RoomId,
    update: &PeopleUpdate,
) {
    let now_ms = current_epoch_ms();
    let wire_hook = clone_wire_hook(shared);
    let mut outbound = Vec::new();
    for record in &update.persons {
        shared.refresh_connections(&record.person, record.as_of_ms);
    }
    let Some(room) = shared.get_room(room_id) else {
        return;
    };
    let gone = {
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        let gone = entry.room.merge_people(update, now_ms);
        let _ = entry.announce_people(room_id, false);
        if wire_hook.is_some() {
            entry.room.drain_all_outbound(&mut outbound);
        }
        for &(sid, peer) in &gone {
            entry.member_epochs.remove(&sid);
            entry.notify_ui_left(room_id, peer, now_ms);
        }
        shared.drop_session_routes_locked(room_id, entry.room_gen, &gone);
        gone
    };
    for (_, peer) in gone {
        let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        if let Some(len) = encode_peer_left_into_stack(room_id, peer, now_ms, &mut stack) {
            let kind = RoomBrokerKind::PresenceLeave;
            publish_packet_for_shared(shared, kind, room_id, &stack[..len]);
        }
    }
    if !outbound.is_empty()
        && let Some(hook) = wire_hook
    {
        hook(&mut outbound);
    }
}

fn apply_remote_presence_packet<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    view: RoomBrokerPacketView<'_>,
) {
    let now_ms = current_epoch_ms();
    let wire_hook = clone_wire_hook(shared);
    let mut outbound: Vec<(SessionId, OutboundPacket)> = Vec::new();
    let Some(room) = shared.get_room(view.room_id) else {
        return;
    };
    {
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(accepted) = entry.room.apply_remote_presence_bytes(view.payload, now_ms) else {
            return;
        };
        let _ = entry.announce_people(view.room_id, false);
        let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
        if accepted > 0 {
            notify_ui_presence_if_interested(
                &mut entry.ui_subs,
                view.payload,
                meta_dirty,
                cursor_dirty,
            );
        }
        if wire_hook.is_some() && entry.room.has_pending_outbound() {
            let _ = entry.room.drain_all_outbound(&mut outbound);
        }
    }
    if !outbound.is_empty()
        && let Some(hook) = wire_hook
    {
        hook(&mut outbound);
    }
}

fn build_room_snapshot_bytes<P: RoomPolicy>(
    room_id: RoomId,
    room: &nativeview_sync::Room<P>,
    now_ms: u64,
) -> Result<(Vec<Bytes>, Vec<Bytes>), SyncError> {
    let people = encode_people(room_id, room.people().update_since(0, |_| true));
    let mut sync_frames: Vec<Bytes> = people.into_iter().collect();
    if !room.doc().version_vector().is_empty() {
        let cfg = room.config();
        let delta = room.doc().full_delta_since(&VersionVector::new());
        let proofs = if let Some(key) = cfg.signing_key {
            let mut out = Vec::with_capacity(delta.records.len());
            for rec in &delta.records {
                out.push(nativeview_sync::room::auth::sign_record(&key, room_id, rec)?);
            }
            out
        } else {
            Vec::new()
        };
        let mut frame = SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta,
            },
        )
        .as_catch_up(VersionVector::new());
        if !proofs.is_empty() {
            frame = frame.with_proofs(proofs);
        }
        let encoded = frame.encode_snapshot(cfg.max_snapshot_bytes)?;
        let max_payload =
            MAX_WIRE_BYTES.saturating_sub(nativeview_sync::wire::frame::SNAPSHOT_CHUNK_HEADER_OVERHEAD);
        let chunk_limit = cfg.snapshot_chunk_bytes.min(max_payload).max(256);
        if encoded.len() <= chunk_limit {
            sync_frames.push(Bytes::from(encoded));
        } else {
            let chunks = SyncFrame::chunk_snapshot_bytes(
                room_id,
                room.room_epoch(),
                now_ms.max(1),
                &encoded,
                chunk_limit,
                cfg.max_snapshot_bytes,
            )?;
            sync_frames.extend(chunks);
        }
    }
    let presence_snaps =
        encode_local_presence_snapshot_bytes(room_id, room.presence(), now_ms).unwrap_or_default();
    Ok((sync_frames, presence_snaps))
}

fn respond_to_resync_request<P: RoomPolicy + Send + 'static>(
    shared: &RegistryShared<P>,
    room_id: RoomId,
) {
    let now_ms = current_epoch_ms();
    let Some(room) = shared.get_room(room_id) else {
        return;
    };
    let snapshots = {
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        let vv_digest = entry.room.revision();
        if let Some((last_ms, last_digest)) = entry.last_resync_snapshot
            && last_digest == vv_digest
            && now_ms.saturating_sub(last_ms) < RESYNC_SNAPSHOT_DEBOUNCE_MS
        {
            None
        } else {
            entry.last_resync_snapshot = Some((now_ms, vv_digest));
            match build_room_snapshot_bytes(room_id, &entry.room, now_ms) {
                Ok(snaps) => Some(snaps),
                Err(_) => {
                    entry.needs_broker_resync = true;
                    None
                }
            }
        }
    };
    if let Some((sync_snap, presence_snaps)) = snapshots {
        for bytes in sync_snap {
            publish_packet_for_shared(shared, RoomBrokerKind::StateSnapshot, room_id, &bytes);
        }
        for pbytes in presence_snaps {
            publish_packet_for_shared(shared, RoomBrokerKind::PresenceUpdate, room_id, &pbytes);
        }
    }
}

fn emit_all_rooms_resync<P: RoomPolicy + Send + 'static>(shared: &RegistryShared<P>) {
    let now_ms = current_epoch_ms();
    let room_list = shared.snapshot_rooms();
    let any_dirty = room_list
        .iter()
        .any(|(_, r)| r.lock().unwrap_or_else(|e| e.into_inner()).needs_broker_resync);
    let mut per_room: Vec<(RoomId, Vec<Bytes>, Vec<Bytes>)> = Vec::new();
    for (room_id, room_arc) in &room_list {
        let mut entry = room_arc.lock().unwrap_or_else(|e| e.into_inner());
        if !any_dirty {
            entry.needs_broker_resync = true;
        }
        if entry.needs_broker_resync {
            if let Ok((sync_snap, presence_snaps)) =
                build_room_snapshot_bytes(*room_id, &entry.room, now_ms)
            {
                per_room.push((*room_id, sync_snap, presence_snaps));
            }
        }
    }

    let mut completed: Vec<RoomId> = Vec::with_capacity(per_room.len());
    'rooms: for (room_id, sync_snap, presence_snaps) in per_room {
        for bytes in sync_snap {
            let kind = RoomBrokerKind::StateSnapshot;
            if !try_publish_packet_for_shared(shared, kind, room_id, &bytes) {
                break 'rooms;
            }
        }
        for pbytes in presence_snaps {
            if !try_publish_packet_for_shared(
                shared,
                RoomBrokerKind::PresenceUpdate,
                room_id,
                &pbytes,
            ) {
                break 'rooms;
            }
        }
        if !try_publish_packet_for_shared(shared, RoomBrokerKind::ResyncRequest, room_id, &[]) {
            break 'rooms;
        }
        completed.push(room_id);
    }

    for room_id in completed {
        if let Some(room_arc) = shared.get_room(room_id) {
            room_arc
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .needs_broker_resync = false;
        }
    }
}
