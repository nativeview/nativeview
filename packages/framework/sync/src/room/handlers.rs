//! `Room` protocol handlers: anti-entropy digest, delta validation &
//! `ServerValidated` monotone compensating CRDT emission, and reliable `PeerLeft` broadcast.

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextError};
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, VersionVector};

use super::{MAX_UNJOINED_OUTBOX, OutboundChannel, OutboundPacket, Room, RoomPolicy};
use crate::error::SyncError;
use crate::handles::{SessionId, StateKey};
use crate::wire::{MAX_REJECT_DETAIL_BYTES, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    pub(crate) fn handle_digest(
        &mut self,
        session_id: SessionId,
        sender: PeerId,
        room_epoch: u32,
        remote_vv: VersionVector,
        people: u64,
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
        // Whoever knows nothing may wait to take over the whole state, also when that is empty.
        let peer_behind = remote_vv.is_empty()
            || !catchup.records.is_empty()
            || !remote_vv.dominates(self.doc.version_vector());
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

        let refusals = self.repeated_refusals(sender)?;
        let safe = self.safe_seq(sender);
        if let Some(session) = self.peers.get_mut(&session_id) {
            for frame in refusals {
                session.push_reliable_control(OutboundChannel::ReliableSync, frame);
            }
            // What was sent since may have been lost.
            session.people_sent = session.people_sent.min(people);
            session.role_changed |= session.principal.role != session.principal.requested;
            // An earlier acknowledgement may have been lost with its frame.
            session.note_ack(safe);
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
        applied_out: Option<&mut Vec<Bytes>>,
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
        self.judge(&principal, is_catchup, delta, now_ms, applied_out)
            .map(|_| ())
    }

    pub(super) fn build_compensating_record(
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
            | CrdtRecord::Say(_)
            | CrdtRecord::Unsay(_)
            | CrdtRecord::RgaRefused { .. }
            | CrdtRecord::Skipped { .. } => None,
        }
    }

    /// Tells the author about a refusal; a hosted session gets it as a return value.
    pub(super) fn reject_to_author(
        &mut self,
        author: Option<SessionId>,
        rejected: IdSpan,
        reason: SyncRejectReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        author.map_or(Ok(()), |sid| {
            self.enqueue_reject_to_session(sid, rejected, reason, detail)
        })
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

/// Record of a hosted session the room did not take.
#[derive(Debug, Clone, PartialEq)]
pub struct RefusedRecord {
    /// The record.
    pub record: CrdtRecord,
    /// Why.
    pub reason: SyncRejectReason,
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
