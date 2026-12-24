//! `Room` protocol handlers: join admission, anti-entropy digest, delta validation &
//! `ServerValidated` monotone compensating CRDT emission, and reliable `PeerLeft` broadcast.

use std::collections::BTreeMap;

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextError};
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, VersionVector};

use super::security::{is_clock_ahead, validate_author};
use super::{
    is_reserved_server_peer, OutboundChannel, OutboundPacket, PeerPrincipal, PeerSession, Room,
    RoomPolicy, MAX_UNJOINED_OUTBOX,
};
use crate::doc::SyncSlotKind;
use crate::error::SyncError;
use crate::handles::{SessionId, StateKey, SyncSlotId};
use crate::presence::PresenceTickScratch;
use crate::wire::{
    AuthorityMode, PeerRole, SyncBody, SyncFrame, SyncRejectReason, MAX_REJECT_DETAIL_BYTES,
    SYNC_FLAG_AUTHORITATIVE_OVERRIDE,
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
        if peer_id == self.config.server_peer_id
            || peer_id == PeerId::SEED
            || is_reserved_server_peer(peer_id)
        {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
                SyncRejectReason::Unauthorized,
                "reserved peer_id rejected",
            )?;
            return Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized));
        }

        if !self.peers.contains_key(&session_id) && self.peers.len() >= self.config.max_peers {
            self.enqueue_unjoined_reject(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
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
                IdSpan::new(OpId::new(peer_id, 0), 1),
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
                IdSpan::new(OpId::new(peer_id, 0), 1),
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

        // Clear any stale post-`PeerLeft` tombstone for this authenticated peer so a quick reload
        // with a fresh `SyncClient` (`seq = 1`) propagates immediately without a 15s stall.
        self.presence.clear_recently_left(peer_id);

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
        // Refusals go first: the acknowledgement would tell the author that everything the room
        // has seen was accepted.
        for frame in self.repeated_refusals(peer_id, client_vv.get(peer_id))? {
            session.push_reliable_control(OutboundChannel::ReliableSync, frame);
        }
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
            .as_catch_up(client_vv.clone());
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
                IdSpan::new(OpId::new(sender, 0), 1),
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
                IdSpan::new(OpId::new(sender, 0), 1),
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
                .as_catch_up(remote_vv.clone())
                .encode_bytes()?,
            )
        };

        let refusals = self.repeated_refusals(sender, remote_vv.get(sender))?;
        if let Some(session) = self.peers.get_mut(&session_id) {
            for frame in refusals {
                session.push_reliable_control(OutboundChannel::ReliableSync, frame);
            }
            // An earlier acknowledgement may have been lost with its frame.
            session.note_ack(self.doc.version_vector().get(sender));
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
        is_catchup: bool,
        room_epoch: u32,
        delta: NvCrdtDelta,
        now_ms: u64,
        mut applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<(), SyncError> {
        let Some(principal) = self.peers.get(&session_id).map(|s| s.principal.clone()) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        let session_peer = principal.peer_id;
        if delta.sender != session_peer {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(delta.sender, 0), 1),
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
                IdSpan::new(OpId::new(session_peer, 0), 1),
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
            if let Err((reason, err)) = validate_author(session_peer, rec) {
                self.enqueue_reject_to_session(
                    session_id,
                    rec.op_ids(),
                    reason,
                    "security validation rejected record",
                )?;
                return Err(err);
            }
            batch_ops.push(rec.op_ids());
        }

        // When the peer sends a causal catch-up snapshot (`SYNC_FLAG_FULL_SNAPSHOT`), trust only
        // its own peer frontier so coalesced CRDT overwrites pass the gap-budget preflight cleanly.
        let session_cover = if is_catchup {
            let mut vv = VersionVector::new();
            let seq = delta.version_vector.get(session_peer);
            if seq > 0 {
                vv.set_max(session_peer, seq);
            }
            Some(vv)
        } else {
            None
        };

        if let Err(err) = self
            .doc
            .validate_gap_budget(&batch_ops, session_cover.as_ref())
        {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(session_peer, 0), 1),
                SyncRejectReason::RateLimited,
                "out-of-order sequence gap budget exceeded",
            )?;
            return Err(err);
        }

        // Every operation is judged once. A record that arrives again, alone or as part of a
        // coalesced catch-up record, could get another verdict than the one its author knows.
        let records: Vec<CrdtRecord> = delta
            .records
            .into_iter()
            .flat_map(|rec| self.unjudged_parts(rec))
            .collect();
        let mut forward = vec![false; records.len()];
        let mut rga_groups: BTreeMap<SyncSlotId, Vec<usize>> = BTreeMap::new();
        let mut placeholders: Vec<CrdtRecord> = Vec::new();
        let mut compensating_records = Vec::new();

        for (rec_idx, rec) in records.iter().enumerate() {
            let judged = if is_clock_ahead(rec, now_ms, self.config.max_clock_drift_ms) {
                Err((
                    SyncRejectReason::ClockDriftExceeded,
                    "clock is too far ahead",
                ))
            } else {
                self.policy.validate_record(&principal, rec)
            };
            let verdict = judged
                .map_err(|(reason, detail)| (reason, detail, true))
                .and_then(|()| match rec {
                    CrdtRecord::RgaInsert {
                        namespace, list_id, ..
                    }
                    | CrdtRecord::RgaDelete {
                        namespace, list_id, ..
                    } => {
                        let key = StateKey::scoped(*namespace, *list_id, 0);
                        let slot = self
                            .doc
                            .ensure_slot(key, SyncSlotKind::RgaList, *namespace, *list_id, 0)
                            .map_err(slot_refusal)?;
                        rga_groups.entry(slot).or_default().push(rec_idx);
                        Ok(false)
                    }
                    CrdtRecord::Text { .. } => {
                        self.accept_text(rec, now_ms, &mut placeholders)
                    }
                    _ => self
                        .doc
                        .apply_record_data(rec, now_ms)
                        .map_err(slot_refusal),
                });
            match verdict {
                Ok(changed) => forward[rec_idx] = changed,
                Err((reason, detail, by_policy)) => {
                    self.enqueue_reject_to_session(session_id, rec.op_ids(), reason, detail)?;
                    self.refuse(rec, reason, now_ms, &mut placeholders)?;
                    if by_policy
                        && self.config.authority_mode == AuthorityMode::ServerValidated
                        && let Some(comp) = self.build_compensating_record(rec, now_ms)
                    {
                        let _ = self.doc.apply_record_data(&comp, now_ms)?;
                        compensating_records.push(comp);
                    }
                }
            }
        }

        // Batch multi-record RGA bursts into one `RgaList::apply_batch` per slot (`O(N log N)`).
        for (slot, indices) in rga_groups {
            let _ = self
                .doc
                .apply_rga_batch_slot_data(slot, &records, &indices, |rec_idx| {
                    forward[rec_idx] = true;
                });
        }

        // Commit all judged ops (accepted and refused) + single-peer catch-up cover in one unified
        // pass so reverse-ordered batches and policy rejections never freeze the peer.
        self.doc
            .observe_ops_batch(&batch_ops, session_cover.as_ref());

        // The acknowledgement covers only the gapless prefix: an operation that is still missing
        // must stay with its author until it is judged.
        let acked = self.doc.version_vector().get(session_peer);
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.note_ack(acked);
        }

        // The author may have dropped the refused characters already.
        if !placeholders.is_empty() {
            let known = NvCrdtDelta::new(
                self.doc.local_peer(),
                VersionVector::new(),
                placeholders.clone(),
            );
            let frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: known,
                },
            )
            .encode_bytes()?;
            if let Some(session) = self.peers.get_mut(&session_id) {
                session.push_reliable_delta(frame, self.config.per_peer_outbox_cap);
            }
        }

        // Placeholders come first: accepted text hangs below them.
        let mut accepted_records = placeholders;
        for (rec, forward) in records.into_iter().zip(forward) {
            if forward {
                accepted_records.push(rec);
            } else {
                self.refusals.skip(rec.op_ids());
            }
        }

        let cap = self.config.per_peer_outbox_cap;
        if !accepted_records.is_empty() {
            self.refusals
                .take_skipped(session_peer, &mut accepted_records);
            if self.peers.len() > 1 || applied_out.is_some() {
                let mut fanout_vv = VersionVector::new();
                for rec in &accepted_records {
                    fanout_vv.observe(rec.op_ids().last());
                }
                let fanout = SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncDelta {
                        room_epoch: self.room_epoch,
                        delta: NvCrdtDelta::new(session_peer, fanout_vv, accepted_records),
                    },
                );
                let bytes = fanout.encode_bytes()?;
                if let Some(out) = applied_out.as_deref_mut() {
                    out.push(bytes.clone());
                }
                for (&sid, session) in &mut self.peers {
                    if sid != session_id {
                        session.push_reliable_delta(bytes.clone(), cap);
                    }
                }
            }
        }

        if !compensating_records.is_empty() {
            let mut override_vv = VersionVector::new();
            for rec in &compensating_records {
                override_vv.observe(rec.op_ids().last());
            }
            let override_frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NvCrdtDelta::new(
                        self.doc.local_peer(),
                        override_vv,
                        compensating_records,
                    ),
                },
            )
            .with_flags(SYNC_FLAG_AUTHORITATIVE_OVERRIDE);
            let bytes = override_frame.encode_bytes()?;
            if let Some(out) = applied_out {
                out.push(bytes.clone());
            }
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
                // Only emit a compensating tombstone when an RGA slot already exists at this key:
                // prevents SlotKindMismatch/SlotLimitExceeded aborts and stops unauthorized peers
                // from allocating new room slots or burning server `next_op_id()` sequences.
                let _ = self.doc.read_rga(StateKey::scoped(*namespace, *list_id, 0))?;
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
                let _ = self.doc.read_orset_u64(*namespace)?;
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
            | CrdtRecord::RgaDelete { .. }
            // Text needs none: the author takes the operation back on its own.
            | CrdtRecord::Text { .. }
            | CrdtRecord::Skipped { .. } => None,
        }
    }

    pub(crate) fn enqueue_reject_to_session(
        &mut self,
        session_id: SessionId,
        rejected: IdSpan,
        reason: SyncRejectReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncReject {
                rejected,
                reason,
                detail: nativeview_codec::truncate_utf8(detail, MAX_REJECT_DETAIL_BYTES).to_owned(),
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
        rejected: IdSpan,
        reason: SyncRejectReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncReject {
                rejected,
                reason,
                detail: nativeview_codec::truncate_utf8(detail, MAX_REJECT_DETAIL_BYTES).to_owned(),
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

/// Refusal of a record: reason, detail, and whether the policy (not the document) decided.
pub(super) type Refused = (SyncRejectReason, &'static str, bool);

/// Turns the error of a document that cannot take a record into a refusal.
pub(super) fn slot_refusal(err: SyncError) -> Refused {
    match err {
        SyncError::SlotKindMismatch { .. } => {
            (SyncRejectReason::InvalidSchema, "slot kind mismatch", false)
        }
        SyncError::SlotLimitExceeded { .. } => (
            SyncRejectReason::RateLimited,
            "room slot limit exceeded",
            false,
        ),
        SyncError::Text(TextError::TooManyWaiting) => (
            SyncRejectReason::RateLimited,
            "too much text waits for missing data",
            false,
        ),
        _ => (
            SyncRejectReason::InvalidSchema,
            "record cannot be applied",
            false,
        ),
    }
}
