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
        takeover_adopted: bool,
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

        if self.refusals.has_overflowed(sender) {
            // Evaluate takeover confirmation by borrowing `TakeoverMarker` in place (zero
            // `VersionVector` clone) and extracting only the scalar `(peer_gen, global_gen, seq)`.
            enum DigestTakeover {
                Confirmed(u64, u64, u64),
                SnapshotDraining,
                RequireRejoin,
            }
            let decision = match self.peers.get(&session_id) {
                Some(s) if s.takeover_snapshot_pending => DigestTakeover::SnapshotDraining,
                Some(s) => match s.awaiting_takeover.as_ref() {
                    Some(m)
                        if remote_vv.get(sender) <= m.watermark_seq
                            && remote_vv.dominates(&m.snapshot_vv)
                            && (takeover_adopted || !m.orig_dominated_doc) =>
                    {
                        DigestTakeover::Confirmed(
                            m.peer_overflow_gen,
                            m.global_overflow_gen,
                            m.refusal_gen,
                        )
                    }
                    _ => DigestTakeover::RequireRejoin,
                },
                None => DigestTakeover::RequireRejoin,
            };
            match decision {
                DigestTakeover::Confirmed(peer_gen, global_gen, refusal_gen) => {
                    if let Some(s) = self.peers.get_mut(&session_id) {
                        s.awaiting_takeover = None;
                    }
                    self.refusals
                        .confirm_takeover(sender, peer_gen, global_gen, refusal_gen);
                    if self.refusals.has_overflowed(sender) {
                        self.enqueue_reject_to_session(
                            session_id,
                            IdSpan::new(OpId::new(sender, 0), 1),
                            SyncRejectReason::NotJoined,
                            "refusal history overflowed again; rejoin for full snapshot takeover",
                        )?;
                        return Ok(());
                    }
                }
                DigestTakeover::SnapshotDraining => {
                    // Takeover snapshot is still draining: ignore pre-adoption digest without
                    // acking truncated refusals or triggering a duplicate `NotJoined` loop.
                    return Ok(());
                }
                DigestTakeover::RequireRejoin => {
                    // Never acknowledge the frontier with truncated refusals: instruct the client
                    // to rejoin cleanly so `handle_join` issues a full-snapshot takeover.
                    self.enqueue_reject_to_session(
                        session_id,
                        IdSpan::new(OpId::new(sender, 0), 1),
                        SyncRejectReason::NotJoined,
                        "refusal history overflowed; rejoin for full snapshot takeover",
                    )?;
                    return Ok(());
                }
            }
        }

        self.peer_frontiers.insert(sender, remote_vv.clone());
        let catchup = self.doc.delta_since(&remote_vv);
        let server_behind = self.doc.version_vector().get(sender) < remote_vv.get(sender);
        // Whoever knows nothing may wait to take over the whole state, also when that is empty.
        let peer_behind = remote_vv.is_empty()
            || !catchup.records.is_empty()
            || !remote_vv.dominates(self.doc.version_vector());
        let cap = self.config.per_peer_outbox_cap;

        let catchup_frames = if !peer_behind {
            None
        } else {
            match self.encode_catchup_frames(catchup, remote_vv.clone()) {
                Ok(frames) => Some(frames),
                Err(SyncError::SnapshotTooLarge { .. }) => {
                    self.enqueue_reject_to_session(
                        session_id,
                        IdSpan::new(OpId::new(sender, 0), 1),
                        SyncRejectReason::RateLimited,
                        "room snapshot exceeds max_snapshot_bytes",
                    )?;
                    None
                }
                Err(err) => return Err(err),
            }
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
            if let Some((frames, is_chunked)) = catchup_frames {
                if is_chunked {
                    if !session.replace_snapshot_chunks(frames) {
                        let reject = SyncFrame::new(
                            self.config.room_id,
                            SyncBody::SyncReject {
                                rejected: IdSpan::new(OpId::new(sender, 0), 1),
                                reason: SyncRejectReason::RateLimited,
                                detail: "room snapshot exceeds per-peer chunk limit".to_owned(),
                            },
                        )
                        .encode_bytes()?;
                        session.push_reliable_control(OutboundChannel::ReliableSync, reject);
                    }
                } else {
                    for bytes in frames {
                        session.push_reliable_delta(bytes, cap);
                    }
                }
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
        // Judge the delta FIRST; confirm a pending overflow takeover ONLY when `judge` actually
        // accepts a live post-adoption write strictly past the takeover watermark (never on an
        // ordinary policy refusal), and only clear per-peer overflow up to the marker's generation.
        let (_, accepted_max_seq) =
            self.judge_with_accept(&principal, is_catchup, delta, now_ms, applied_out)?;
        if let Some(session) = self.peers.get_mut(&session_id)
            && !session.takeover_snapshot_pending
            && !is_catchup
            && let Some(marker) = session.awaiting_takeover.as_ref()
            && accepted_max_seq.is_some_and(|seq| seq > marker.watermark_seq)
            && let Some(marker) = session.awaiting_takeover.take()
        {
            self.refusals.confirm_takeover(
                session_peer,
                marker.peer_overflow_gen,
                marker.global_overflow_gen,
                marker.refusal_gen,
            );
        }
        Ok(())
    }

    pub(crate) fn handle_request_text(
        &mut self,
        session_id: SessionId,
        key: StateKey,
        spans: Vec<IdSpan>,
    ) -> Result<(), SyncError> {
        let Some(principal) = self.peers.get(&session_id).map(|s| s.principal.clone()) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        if spans.is_empty() || spans.iter().any(|s| s.validate().is_err()) {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                SyncRejectReason::InvalidSchema,
                "invalid hidden text request spans",
            )?;
            return Ok(());
        }
        if (spans.len() as u64) > self.config.max_frame_work_units {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                SyncRejectReason::RateLimited,
                "hidden text request exceeds frame work budget",
            )?;
            return Ok(());
        }
        let mut unique = nativeview_crdt::IdSet::default();
        for span in spans {
            unique.insert(span);
        }
        let spans: Vec<IdSpan> = unique.iter().collect();
        if !self.policy.may_read_hidden(&principal, &self.doc, key, &spans) {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                SyncRejectReason::Unauthorized,
                "hidden text request denied",
            )?;
            return Ok(());
        }
        let records = match self
            .doc
            .hidden_text(key, &spans, nativeview_crdt::MAX_WIRE_BYTES)
        {
            Ok(records) => records,
            Err(SyncError::PayloadTooLarge { .. }) => {
                self.enqueue_reject_to_session(
                    session_id,
                    IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                    SyncRejectReason::RateLimited,
                    "hidden text response exceeds frame limit",
                )?;
                return Ok(());
            }
            Err(err) => return Err(err),
        };
        if !records.is_empty() {
            if (records.len() as u64) > self.config.max_frame_work_units {
                self.enqueue_reject_to_session(
                    session_id,
                    IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                    SyncRejectReason::RateLimited,
                    "hidden text response exceeds frame work budget",
                )?;
                return Ok(());
            }
            let frame = match self.supplement(records) {
                Ok(frame) => frame,
                Err(
                    SyncError::PayloadTooLarge { .. }
                    | SyncError::CrdtWire(nativeview_crdt::CrdtWireError::LimitExceeded { .. }),
                ) => {
                    self.enqueue_reject_to_session(
                        session_id,
                        IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                        SyncRejectReason::RateLimited,
                        "hidden text response exceeds frame limit",
                    )?;
                    return Ok(());
                }
                Err(err) => return Err(err),
            };
            let cap = self.config.per_peer_outbox_cap;
            if let Some(session) = self.peers.get_mut(&session_id) {
                session.push_reliable_delta(frame, cap);
            }
        }
        Ok(())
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

/// Coalesces overlapping or adjacent [`IdSpan`]s into minimal contiguous spans so oversized batch
/// rejections never flood the 256-entry per-peer control queue.
pub(super) fn coalesce_spans(spans: &[IdSpan]) -> Vec<IdSpan> {
    if spans.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<IdSpan> = spans.to_vec();
    sorted.sort_unstable_by_key(|s| (s.id.peer.0, s.id.seq));
    let mut out: Vec<IdSpan> = Vec::with_capacity(sorted.len().min(16));
    for span in sorted {
        if let Some(last) = out.last_mut()
            && last.id.peer == span.id.peer
        {
            let last_end = last.id.seq.saturating_add(u64::from(last.len));
            let span_end = span.id.seq.saturating_add(u64::from(span.len));
            if span.id.seq <= last_end {
                let merged_end = last_end.max(span_end);
                if let Ok(merged_len) = u32::try_from(merged_end - last.id.seq) {
                    last.len = merged_len;
                    continue;
                }
            }
        }
        out.push(span);
    }
    out
}

pub(super) fn push_coalesced_reject(
    rejects: &mut Vec<(IdSpan, SyncRejectReason, &'static str)>,
    part: IdSpan,
    reason: SyncRejectReason,
    detail: &'static str,
) {
    if let Some(last) = rejects.last_mut()
        && last.1 == reason
        && last.2 == detail
        && last.0.id.peer == part.id.peer
        && last.0.id.seq.saturating_add(u64::from(last.0.len)) == part.id.seq
        && let Some(len) = last.0.len.checked_add(part.len)
    {
        last.0.len = len;
        return;
    }
    rejects.push((part, reason, detail));
}

/// Builds a partial causal cover strictly below `first_unjudged` (clamped to `session_cover`) so
/// deferred/partial admission closes coalesced holes in the judged prefix without observing tail.
pub(super) fn prefix_cover(
    peer: PeerId,
    session_cover: Option<&VersionVector>,
    first_unjudged: Option<u64>,
) -> Option<VersionVector> {
    let cover = session_cover?;
    let cutoff = first_unjudged?.saturating_sub(1).min(cover.get(peer));
    let mut vv = VersionVector::new();
    vv.set_max(peer, cutoff);
    Some(vv)
}
