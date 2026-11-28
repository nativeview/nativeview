//! `Room` protocol handlers: join admission, anti-entropy digest, delta validation &
//! `ServerValidated` monotone compensating CRDT emission, and reliable `PeerLeft` broadcast.

use bytes::Bytes;
use nve_interop::crdt::{CrdtRecord, NveCrdtDelta, OpId, PeerId, VersionVector};

use super::security::validate_record_security;
use super::{
    OutboundChannel, OutboundPacket, PeerPrincipal, PeerSession, Room, RoomPolicy,
    MAX_UNJOINED_OUTBOX,
};
use crate::doc::record_op_id;
use crate::error::SyncError;
use crate::handles::{SessionId, StateKey};
use crate::presence::PresenceTickScratch;
use crate::wire::{
    encode_single_presence_into, AuthorityMode, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceOp, SyncBody, SyncFrame, SyncRejectReason, MAX_REJECT_DETAIL_BYTES,
    PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN, SYNC_FLAG_AUTHORITATIVE_OVERRIDE,
    SYNC_FLAG_FULL_SNAPSHOT,
};

impl<P: RoomPolicy> Room<P> {
    pub(crate) fn handle_join(
        &mut self,
        session_id: SessionId,
        peer_id: PeerId,
        role: PeerRole,
        token: String,
        client_vv: VersionVector,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        if peer_id == self.config.server_peer_id || peer_id == PeerId::SEED {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(peer_id, 0),
                SyncRejectReason::Unauthorized,
                "reserved peer_id rejected",
            )?;
            return Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized));
        }

        if !self.peers.contains_key(&session_id) && self.peers.len() >= self.config.max_peers {
            self.enqueue_unjoined_reject(
                session_id,
                OpId::new(peer_id, 0),
                SyncRejectReason::RoomFull,
                "room capacity reached",
            )?;
            return Err(SyncError::RoomFull {
                max_peers: self.config.max_peers,
            });
        }

        if let Some(&owner) = self.peer_id_to_session.get(&peer_id)
            && owner != session_id
        {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(peer_id, 0),
                SyncRejectReason::Unauthorized,
                "peer_id already bound to another session",
            )?;
            return Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized));
        }

        if let Err(reason) =
            self.policy
                .authorize_join(self.config.room_id, peer_id, role, &token)
        {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(peer_id, 0),
                reason,
                "join rejected by room policy",
            )?;
            return Err(SyncError::Unauthorized(reason));
        }

        // If this session is re-joining under a different `peer_id`, cleanly evict the old
        // `peer_id_to_session` and presence binding so zero stale mappings leak.
        if let Some(old_session) = self.peers.remove(&session_id) {
            let old_peer = old_session.principal.peer_id;
            if old_peer != peer_id {
                if self.peer_id_to_session.get(&old_peer) == Some(&session_id) {
                    self.peer_id_to_session.remove(&old_peer);
                }
                let evicted_presence = self.presence.remove_by_session(session_id).is_some()
                    || self.presence.remove_peer_at(old_peer, now_ms);
                if evicted_presence {
                    self.broadcast_peer_left(old_peer, Some(session_id), now_ms);
                }
            }
        }

        let principal = PeerPrincipal {
            session_id,
            peer_id,
            role,
            token,
        };
        let cap = self.config.per_peer_outbox_cap;
        let mut session = PeerSession::new(principal, cap);

        let ack = SyncFrame::new(
            self.config.room_id,
            SyncBody::JoinAck {
                assigned_peer_id: peer_id,
                authority_mode: self.config.authority_mode,
                presence_hz: self.config.presence_hz,
                max_presence_bytes: self.config.max_presence_bytes,
                room_epoch: self.room_epoch,
                version_vector: self.doc.version_vector().clone(),
            },
        );
        session.push_reliable_control(OutboundChannel::ReliableSync, ack.encode_bytes()?);

        let catchup = self.doc.delta_since(&client_vv);
        if !catchup.records.is_empty() || !client_vv.dominates(self.doc.version_vector()) {
            let delta_frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: catchup,
                },
            )
            .with_flags(SYNC_FLAG_FULL_SNAPSHOT);
            session.push_reliable_delta(delta_frame.encode_bytes()?, cap);
        }

        if self.presence.active_count() > 0 {
            let mut snap_scratch = PresenceTickScratch::with_capacity(self.presence.active_count());
            let count = self.presence.encode_snapshot_frames_into(
                self.config.room_id,
                now_ms as u32,
                &mut snap_scratch,
            )?;
            for i in 0..count {
                if let Some(slice) = snap_scratch.frame_slice(i) {
                    session.push_reliable_control(
                        OutboundChannel::ReliablePresence,
                        Bytes::copy_from_slice(slice),
                    );
                }
            }
        }

        self.peer_id_to_session.insert(peer_id, session_id);
        self.peers.insert(session_id, session);
        Ok(())
    }

    pub(crate) fn handle_digest(
        &mut self,
        session_id: SessionId,
        sender: PeerId,
        room_epoch: u32,
        remote_vv: VersionVector,
    ) -> Result<(), SyncError> {
        let Some(session) = self.peers.get(&session_id) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        if session.principal.peer_id != sender {
            let session_peer = session.principal.peer_id;
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(sender, 0),
                SyncRejectReason::Unauthorized,
                "digest sender mismatch",
            )?;
            return Err(SyncError::PeerSpoofing {
                session_peer,
                record_peer: sender,
            });
        }
        if room_epoch != self.room_epoch {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(sender, 0),
                SyncRejectReason::ConflictRejected,
                "room epoch mismatch",
            )?;
            return Err(SyncError::EpochMismatch {
                expected: self.room_epoch,
                actual: room_epoch,
            });
        }

        let catchup = self.doc.delta_since(&remote_vv);
        let server_behind = self.doc.version_vector().get(sender) < remote_vv.get(sender);
        let peer_behind =
            !catchup.records.is_empty() || !remote_vv.dominates(self.doc.version_vector());
        let cap = self.config.per_peer_outbox_cap;

        let delta_bytes = if !peer_behind {
            None
        } else {
            Some(
                SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncDelta {
                        room_epoch: self.room_epoch,
                        delta: catchup,
                    },
                )
                .with_flags(SYNC_FLAG_FULL_SNAPSHOT)
                .encode_bytes()?,
            )
        };

        if let Some(session) = self.peers.get_mut(&session_id) {
            if let Some(bytes) = delta_bytes {
                session.push_reliable_delta(bytes, cap);
            }
            if server_behind {
                session.needs_digest = true;
            }
        }
        Ok(())
    }

    pub(crate) fn handle_delta(
        &mut self,
        session_id: SessionId,
        flags: u16,
        room_epoch: u32,
        delta: NveCrdtDelta,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        let Some(principal) = self.peers.get(&session_id).map(|s| s.principal.clone()) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        let session_peer = principal.peer_id;
        if delta.sender != session_peer {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(delta.sender, 0),
                SyncRejectReason::Unauthorized,
                "delta sender peer_id spoofing",
            )?;
            return Err(SyncError::PeerSpoofing {
                session_peer,
                record_peer: delta.sender,
            });
        }
        if room_epoch != self.room_epoch {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(session_peer, 0),
                SyncRejectReason::ConflictRejected,
                "room epoch mismatch",
            )?;
            return Err(SyncError::EpochMismatch {
                expected: self.room_epoch,
                actual: room_epoch,
            });
        }

        let mut batch_ops = Vec::with_capacity(delta.records.len());
        for rec in &delta.records {
            if let Err((reason, err)) = validate_record_security(
                session_peer,
                rec,
                now_ms,
                self.config.max_clock_drift_ms,
            ) {
                self.enqueue_reject_to_session(
                    session_id,
                    record_op_id(rec),
                    reason,
                    "security validation rejected record",
                )?;
                return Err(err);
            }
            batch_ops.push(record_op_id(rec));
        }

        if let Err(err) = self.doc.validate_batch_gap_budget(session_peer, &batch_ops) {
            self.enqueue_reject_to_session(
                session_id,
                OpId::new(session_peer, 0),
                SyncRejectReason::RateLimited,
                "out-of-order sequence gap budget exceeded",
            )?;
            return Err(err);
        }

        let mut accepted_records = Vec::with_capacity(delta.records.len());
        let mut compensating_records = Vec::new();
        let mut max_acked_seq = 0u64;

        for rec in delta.records {
            let op = record_op_id(&rec);
            match self.policy.validate_record(&principal, &rec) {
                Ok(()) => match self.doc.apply_record(&rec, now_ms) {
                    Ok(changed) => {
                        if op.peer == session_peer && op.seq > max_acked_seq {
                            max_acked_seq = op.seq;
                        }
                        if changed {
                            accepted_records.push(rec);
                        }
                    }
                    Err(SyncError::SlotKindMismatch { .. }) => {
                        self.doc.observe_op(op);
                        self.enqueue_reject_to_session(
                            session_id,
                            op,
                            SyncRejectReason::InvalidSchema,
                            "slot kind mismatch",
                        )?;
                    }
                    Err(SyncError::SlotLimitExceeded { .. }) => {
                        self.doc.observe_op(op);
                        self.enqueue_reject_to_session(
                            session_id,
                            op,
                            SyncRejectReason::RateLimited,
                            "room slot limit exceeded",
                        )?;
                    }
                    Err(other) => return Err(other),
                },
                Err((reason, detail)) => {
                    // Advance server causal frontier past the rejected op so subsequent valid
                    // ops from this peer are never frozen in `out_of_order_seqs`.
                    self.doc.observe_op(op);
                    self.enqueue_reject_to_session(session_id, op, reason, detail)?;
                    if self.config.authority_mode == AuthorityMode::ServerValidated
                        && let Some(comp) = self.build_compensating_record(&rec, now_ms)
                    {
                        let _ = self.doc.apply_record(&comp, now_ms)?;
                        compensating_records.push(comp);
                    }
                }
            }
        }

        if (flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
            self.doc
                .advance_causal_peer(session_peer, delta.version_vector.get(session_peer));
        }

        let cap = self.config.per_peer_outbox_cap;
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.note_ack(max_acked_seq);
        }

        if !accepted_records.is_empty() && self.peers.len() > 1 {
            let mut fanout_vv = VersionVector::new();
            for rec in &accepted_records {
                fanout_vv.observe(record_op_id(rec));
            }
            let fanout = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NveCrdtDelta::new(session_peer, fanout_vv, accepted_records),
                },
            );
            let bytes = fanout.encode_bytes()?;
            for (&sid, session) in &mut self.peers {
                if sid != session_id {
                    session.push_reliable_delta(bytes.clone(), cap);
                }
            }
        }

        if !compensating_records.is_empty() {
            let mut override_vv = VersionVector::new();
            for rec in &compensating_records {
                override_vv.observe(record_op_id(rec));
            }
            let override_frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NveCrdtDelta::new(
                        self.doc.local_peer(),
                        override_vv,
                        compensating_records,
                    ),
                },
            )
            .with_flags(SYNC_FLAG_AUTHORITATIVE_OVERRIDE);
            let bytes = override_frame.encode_bytes()?;
            for session in self.peers.values_mut() {
                session.push_reliable_control(OutboundChannel::ReliableSync, bytes.clone());
            }
        }

        Ok(())
    }

    fn build_compensating_record(
        &mut self,
        rejected: &CrdtRecord,
        now_ms: u64,
    ) -> Option<CrdtRecord> {
        match rejected {
            CrdtRecord::LwwSet {
                namespace,
                entity_id,
                field_id,
                timestamp,
                ..
            } => {
                let key = StateKey::scoped(*namespace, *entity_id, *field_id);
                // Never fabricate `CrdtValue::Unit` on an empty slot: emit a compensating LWW
                // record only when an authoritative value already exists; otherwise the client
                // rolls the slot back cleanly to empty upon receiving `SyncReject`.
                let auth_value = self.doc.read_lww_scalar(key).cloned()?;
                let server_ts = self.doc.hlc_mut().receive(now_ms, *timestamp);
                let server_op = self.doc.next_op_id();
                Some(CrdtRecord::LwwSet {
                    namespace: *namespace,
                    entity_id: *entity_id,
                    field_id: *field_id,
                    op_id: server_op,
                    timestamp: server_ts,
                    value: auth_value,
                })
            }
            CrdtRecord::RgaInsert {
                namespace,
                list_id,
                id,
                ..
            } => {
                let server_op = self.doc.next_op_id();
                Some(CrdtRecord::RgaDelete {
                    namespace: *namespace,
                    list_id: *list_id,
                    target_id: *id,
                    remove_op: server_op,
                })
            }
            CrdtRecord::OrSetAddU64 {
                namespace, op_id, ..
            }
            | CrdtRecord::OrSetAddString {
                namespace, op_id, ..
            } => {
                let server_op = self.doc.next_op_id();
                Some(CrdtRecord::OrSetRemove {
                    namespace: *namespace,
                    removed_tag: *op_id,
                    remove_op: server_op,
                })
            }
            CrdtRecord::GCounterSet { .. }
            | CrdtRecord::PnCounterSet { .. }
            | CrdtRecord::OrSetRemove { .. }
            | CrdtRecord::RgaDelete { .. } => None,
        }
    }

    pub(crate) fn broadcast_peer_left(
        &mut self,
        peer_id: PeerId,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        if self.peers.is_empty() {
            return;
        }
        let mut stack_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id,
                seq: 0,
                cursor_x_bits: nve_codec::CANONICAL_F32_NAN_BITS,
                cursor_y_bits: nve_codec::CANONICAL_F32_NAN_BITS,
                flags: PRESENCE_FLAG_LEAVING,
                meta_len: 0,
            },
            meta: &[],
        };
        let Ok(written) = encode_single_presence_into(
            self.config.room_id,
            PresenceOp::PeerLeft,
            now_ms as u32,
            entry,
            &mut stack_buf,
        ) else {
            return;
        };
        let payload = Bytes::copy_from_slice(&stack_buf[..written]);
        for (&sid, session) in &mut self.peers {
            if Some(sid) != exclude_session {
                session.push_reliable_control(OutboundChannel::ReliablePresence, payload.clone());
            }
        }
    }

    pub(crate) fn enqueue_reject_to_session(
        &mut self,
        session_id: SessionId,
        rejected_op: OpId,
        reason: SyncRejectReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncReject {
                rejected_op,
                reason,
                detail: truncate_utf8(detail, MAX_REJECT_DETAIL_BYTES).to_owned(),
            },
        );
        let payload = frame.encode_bytes()?;
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.push_reliable_control(OutboundChannel::ReliableSync, payload);
        } else {
            self.push_unjoined_packet(
                session_id,
                OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                },
            );
        }
        Ok(())
    }

    pub(crate) fn enqueue_unjoined_reject(
        &mut self,
        session_id: SessionId,
        rejected_op: OpId,
        reason: SyncRejectReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncReject {
                rejected_op,
                reason,
                detail: truncate_utf8(detail, MAX_REJECT_DETAIL_BYTES).to_owned(),
            },
        );
        let payload = frame.encode_bytes()?;
        self.push_unjoined_packet(
            session_id,
            OutboundPacket {
                channel: OutboundChannel::ReliableSync,
                payload,
            },
        );
        Ok(())
    }

    fn push_unjoined_packet(&mut self, session_id: SessionId, pkt: OutboundPacket) {
        if self.unjoined_outbox.len() >= MAX_UNJOINED_OUTBOX {
            let _ = self.unjoined_outbox.pop_front();
        }
        self.unjoined_outbox.push_back((session_id, pkt));
    }
}

#[inline]
fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
