//! `Room` protocol handlers: join admission, anti-entropy digest, delta validation &
//! `ServerValidated` monotone compensating CRDT emission, and reliable `PeerLeft` broadcast.

use bytes::Bytes;
use nve_interop::crdt::{CrdtRecord, CrdtValue, NveCrdtDelta, OpId, PeerId, VersionVector};

use super::security::{record_op_id, validate_record_security};
use super::{OutboundChannel, OutboundPacket, PeerPrincipal, PeerSession, Room, RoomPolicy};
use crate::error::SyncError;
use crate::handles::{SessionId, StateKey};
use crate::presence::PresenceTickScratch;
use crate::wire::{
    encode_single_presence_into, AuthorityMode, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceOp, SyncBody, SyncFrame, SyncRejectReason, PRESENCE_FLAG_LEAVING,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, SYNC_FLAG_AUTHORITATIVE_OVERRIDE, SYNC_FLAG_FULL_SNAPSHOT,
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
            self.enqueue_unjoined_reject(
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
            self.enqueue_unjoined_reject(
                session_id,
                OpId::new(peer_id, 0),
                reason,
                "join rejected by room policy",
            )?;
            return Err(SyncError::Unauthorized(reason));
        }

        let principal = PeerPrincipal {
            session_id,
            peer_id,
            role,
            token,
        };
        let cap = self.config.per_peer_outbox_cap;
        let mut session = PeerSession::new(principal, cap);
        session.known_vv = client_vv.clone();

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
        session.push_reliable_control(OutboundChannel::ReliableSync, ack.encode_bytes()?, cap);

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
                        cap,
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
        let reply_digest_bytes = if server_behind {
            Some(
                SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncDigest {
                        sender: self.doc.local_peer(),
                        room_epoch: self.room_epoch,
                        version_vector: self.doc.version_vector().clone(),
                    },
                )
                .encode_bytes()?,
            )
        } else {
            None
        };

        if let Some(session) = self.peers.get_mut(&session_id) {
            session.known_vv.merge(&remote_vv);
            if let Some(bytes) = delta_bytes {
                session.push_reliable_delta(bytes, cap);
            }
            if let Some(bytes) = reply_digest_bytes {
                session.push_reliable_control(OutboundChannel::ReliableSync, bytes, cap);
            }
        }
        Ok(())
    }

    pub(crate) fn handle_delta(
        &mut self,
        session_id: SessionId,
        flags: u16,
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
        }

        let mut accepted_records = Vec::with_capacity(delta.records.len());
        let mut compensating_records = Vec::new();
        let mut max_acked_seq = 0u64;
        let mut any_rejected = false;

        for rec in delta.records {
            match self.policy.validate_record(&principal, &rec) {
                Ok(()) => {
                    let op = record_op_id(&rec);
                    if op.peer == session_peer && op.seq > max_acked_seq {
                        max_acked_seq = op.seq;
                    }
                    let changed = self.doc.apply_record(&rec, now_ms)?;
                    if changed {
                        accepted_records.push(rec);
                    }
                }
                Err((reason, detail)) => {
                    any_rejected = true;
                    self.enqueue_reject_to_session(
                        session_id,
                        record_op_id(&rec),
                        reason,
                        detail,
                    )?;
                    if self.config.authority_mode == AuthorityMode::ServerValidated
                        && let Some(comp) = self.build_compensating_record(&rec, now_ms)
                    {
                        let _ = self.doc.apply_record(&comp, now_ms)?;
                        compensating_records.push(comp);
                    }
                }
            }
        }

        if (flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 && !any_rejected {
            self.doc
                .advance_causal_peer(session_peer, delta.version_vector.get(session_peer));
        }

        let cap = self.config.per_peer_outbox_cap;
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.known_vv.merge(&delta.version_vector);
            if max_acked_seq > 0 {
                let ack = SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncAck {
                        peer_id: session_peer,
                        acked_seq: max_acked_seq,
                    },
                );
                session.push_reliable_control(
                    OutboundChannel::ReliableSync,
                    ack.encode_bytes()?,
                    cap,
                );
            }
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
                session.push_reliable_control(OutboundChannel::ReliableSync, bytes.clone(), cap);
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
                let auth_value = self
                    .doc
                    .read_lww_scalar(key)
                    .cloned()
                    .unwrap_or(CrdtValue::Unit);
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
        let cap = self.config.per_peer_outbox_cap;
        for (&sid, session) in &mut self.peers {
            if Some(sid) != exclude_session {
                session.push_reliable_control(
                    OutboundChannel::ReliablePresence,
                    payload.clone(),
                    cap,
                );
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
                detail: detail.to_owned(),
            },
        );
        let payload = frame.encode_bytes()?;
        let cap = self.config.per_peer_outbox_cap;
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.push_reliable_control(OutboundChannel::ReliableSync, payload, cap);
        } else {
            self.unjoined_outbox.push((
                session_id,
                OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                },
            ));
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
                detail: detail.to_owned(),
            },
        );
        let payload = frame.encode_bytes()?;
        self.unjoined_outbox.push((
            session_id,
            OutboundPacket {
                channel: OutboundChannel::ReliableSync,
                payload,
            },
        ));
        Ok(())
    }
}
