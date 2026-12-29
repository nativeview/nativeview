//! What a client offers after the server went on from an older copy ([`SyncBody::Offer`]).

use std::collections::HashMap;

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, Unit, VersionVector};

use super::auth::{OpProof, sign_record, verify_record};
use super::handlers::Refused;
use super::security::validate_author;
use super::{PeerPrincipal, Room, RoomPolicy, is_reserved_server_peer};
use crate::doc::group;
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::wire::{PeerRole, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Merges the offered records the policy accepts, under the names of their authors, and passes
    /// them on. The offerer took them out of its document, so it gets them back like everyone else.
    pub(super) fn handle_offer(
        &mut self,
        session_id: SessionId,
        offer: NvCrdtDelta,
        proofs: Vec<OpProof>,
        now_ms: u64,
        applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<(), SyncError> {
        let Some(principal) = self.peers.get(&session_id).map(|s| s.principal.clone()) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        let work = self
            .doc
            .estimate_frame_work(&offer.records, self.config.max_frame_work_units);
        if work > self.config.max_frame_work_units {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(principal.peer_id, 0), 1),
                SyncRejectReason::RateLimited,
                "offer work budget exceeded",
            )?;
            return Err(SyncError::FrameWorkBudgetExceeded {
                work,
                budget: self.config.max_frame_work_units,
            });
        }
        if offer.records.is_empty() {
            return Ok(());
        }
        let proof_map: HashMap<IdSpan, OpProof> =
            proofs.into_iter().map(|p| (p.ops, p)).collect();
        let pre_doc = self.doc.clone_exact();
        let apply_res: Result<Option<(Bytes, Bytes)>, SyncError> = (|| {
            let mut accepted: Vec<CrdtRecord> = Vec::new();
            let mut units: Vec<Unit> = Vec::new();
            for group in group(offer.records, &offer.units) {
                // Verify proofs against each original offered record BEFORE slicing via
                // `unjudged_parts`, so partial-overlap text slices of a server-signed record keep
                // their verified cryptographic provenance.
                let mut parts: Vec<CrdtRecord> = Vec::new();
                let mut verified_flags: Vec<bool> = Vec::new();
                for rec in group.records {
                    let orig_verified = self.config.signing_key.is_some_and(|key| {
                        proof_map.get(&rec.op_ids()).is_some_and(|proof| {
                            verify_record(&key, self.config.room_id, &rec, proof).unwrap_or(false)
                        })
                    });
                    for part in self.unjudged_parts(rec) {
                        let part_verified = orig_verified
                            || self.config.signing_key.is_some_and(|key| {
                                proof_map.get(&part.op_ids()).is_some_and(|proof| {
                                    verify_record(&key, self.config.room_id, &part, proof)
                                        .unwrap_or(false)
                                })
                            });
                        parts.push(part);
                        verified_flags.push(part_verified);
                    }
                }
                if parts.is_empty() {
                    continue;
                }
                match self.judge_offered(&principal, &parts, &verified_flags) {
                    Ok(placeholders) => {
                        for placeholder in placeholders {
                            if self.doc.apply_record_data(&placeholder, now_ms)? {
                                accepted.push(placeholder);
                            }
                        }
                        if let Some(unit) = group.unit {
                            self.doc.add_unit(unit);
                            units.push(unit);
                        }
                        for part in &parts {
                            self.doc.apply_record_data(part, now_ms)?;
                            self.doc.observe_ops(part.op_ids());
                        }
                        if let Some(unit) = group.unit {
                            self.doc.observe_ops(unit.ids);
                        }
                        accepted.extend(parts);
                    }
                    Err((reason, detail, _)) => {
                        for part in parts {
                            self.enqueue_reject_to_session(
                                session_id,
                                part.op_ids(),
                                reason,
                                detail,
                            )?;
                        }
                    }
                }
            }
            if accepted.is_empty() {
                return Ok(None);
            }
            if let Some(max_doc) = self.config.max_doc_bytes {
                let mut post_buf = Vec::new();
                let post_delta = self.doc.full_delta_since(&VersionVector::new());
                let post_res = nativeview_codec::ByteWriter::with_buf(&mut post_buf, |w| {
                    post_delta.encode_into_writer_with_limit(w, max_doc)
                });
                if post_res.is_err() || post_buf.len() > max_doc {
                    for rec in &accepted {
                        self.enqueue_reject_to_session(
                            session_id,
                            rec.op_ids(),
                            SyncRejectReason::RateLimited,
                            "room size limit exceeded",
                        )?;
                    }
                    return Err(SyncError::SnapshotTooLarge {
                        bytes: post_buf.len().max(max_doc.saturating_add(1)),
                        max_bytes: max_doc,
                    });
                }
            }
            let mut version = VersionVector::new();
            for record in &accepted {
                version.observe(record.op_ids().last());
            }
            let returned = self.doc.take_returned_text();
            let outgoing = self.outgoing(&accepted, returned);
            let room_id = self.config.room_id;
            let signing_key = self.config.signing_key;
            let encode = |records: Vec<CrdtRecord>| -> Result<Bytes, SyncError> {
                let signed_proofs = if let Some(key) = signing_key {
                    let mut out = Vec::with_capacity(records.len());
                    for rec in &records {
                        out.push(sign_record(&key, room_id, rec)?);
                    }
                    out
                } else {
                    Vec::new()
                };
                let body = SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NvCrdtDelta::new(principal.peer_id, version.clone(), records)
                        .with_units(units.clone()),
                };
                SyncFrame::new(room_id, body)
                    .with_proofs(signed_proofs)
                    .encode_bytes()
            };
            let full = encode(accepted)?;
            let frame = outgoing.map_or_else(|| Ok(full.clone()), encode)?;
            Ok(Some((full, frame)))
        })();
        let (full, frame) = match apply_res {
            Ok(Some(frames)) => frames,
            Ok(None) => return Ok(()),
            Err(err) => {
                self.doc = pre_doc;
                return Err(err);
            }
        };
        let cap = self.config.per_peer_outbox_cap;
        for session in self.peers.values_mut() {
            session.push_reliable_delta(frame.clone(), cap);
        }
        if let Some(out) = applied_out {
            out.push(full);
        }
        Ok(())
    }

    /// Decides about records that belong together. Returns the placeholders they need.
    fn judge_offered(
        &self,
        principal: &PeerPrincipal,
        records: &[CrdtRecord],
        verified_flags: &[bool],
    ) -> Result<Vec<CrdtRecord>, Refused> {
        for (record, &is_verified) in records.iter().zip(verified_flags.iter()) {
            let author: PeerId = record.op_ids().id.peer;
            // Own work goes the normal way, and the server does not forget what it wrote itself.
            let is_foreign = author != principal.peer_id && !is_reserved_server_peer(author);
            let is_consistent = validate_author(author, record).is_ok();
            if !is_foreign || !is_consistent || principal.role == PeerRole::ReadOnly {
                return Err((SyncRejectReason::Unauthorized, "cannot be offered", false));
            }
            if self.retired_peers.contains(&author) {
                return Err((
                    SyncRejectReason::Unauthorized,
                    "author peer has been permanently retired",
                    false,
                ));
            }
            if self.people.of_peer(author).is_none() {
                return Err((
                    SyncRejectReason::ConflictRejected,
                    "nobody knows the author",
                    false,
                ));
            }
            if self.config.signing_key.is_some() {
                if !is_verified {
                    return Err((
                        SyncRejectReason::Unauthorized,
                        "invalid or missing operation signature",
                        true,
                    ));
                }
                self.policy
                    .accept_verified_offer(principal, record, &self.people)
                    .map_err(|(reason, detail)| (reason, detail, true))?;
            } else {
                self.policy
                    .accept_offer(principal, record, &self.people)
                    .map_err(|(reason, detail)| (reason, detail, true))?;
            }
        }
        self.check_records(records)
    }
}
