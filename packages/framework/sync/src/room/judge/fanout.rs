//! Document size-limit rollback enforcement and peer fanout for judged room deltas.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{NvCrdtDelta, OpId, VersionVector};

use super::Outcome;
use crate::doc::SyncDoc;
use crate::error::SyncError;
use crate::room::auth;
use crate::room::handlers::{coalesce_spans, prefix_cover};
use crate::room::refusals::Refusals;
use crate::room::{OutboundChannel, PeerPrincipal, RefusedRecord, Room, RoomPolicy};
use crate::wire::{SYNC_FLAG_AUTHORITATIVE_OVERRIDE, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn enforce_max_doc_bytes(
        &mut self,
        principal: &PeerPrincipal,
        max_doc: usize,
        pre_doc: SyncDoc,
        pre_refusals: Refusals,
        outcome: &mut Outcome,
        session_cover: Option<&VersionVector>,
        avail_control: usize,
        refusal_budget: usize,
        now_ms: u64,
        applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<(), SyncError> {
        let author = principal.session_id;
        let peer = principal.peer_id;
        let mut post_buf = Vec::new();
        let post_delta = self.doc.full_delta_since(&VersionVector::new());
        let post_res = nativeview_codec::ByteWriter::with_buf(&mut post_buf, |w| {
            post_delta.encode_into_writer_with_limit(w, max_doc)
        });
        if post_res.is_ok() && post_buf.len() <= max_doc {
            return Ok(());
        }

        self.doc = pre_doc;
        self.refusals = pre_refusals;
        let coalesced = coalesce_spans(&outcome.unjudged_spans);
        let budget = refusal_budget;
        if coalesced.is_empty() {
            if avail_control > 0 {
                self.reject_to_author(
                    author,
                    IdSpan::new(OpId::new(peer, 0), 1),
                    SyncRejectReason::RateLimited,
                    "room size limit exceeded",
                )?;
            }
            if outcome.deferred_policy_tail
                && let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid))
            {
                session.needs_digest = true;
            }
        } else if budget > 0 {
            let mut admit_len = coalesced.len().min(budget);
            let mut partial = admit_len < coalesced.len() || outcome.deferred_policy_tail;
            let mut pcover = None;
            if partial {
                while admit_len > 0 {
                    let next_unjudged = match (
                        coalesced.get(admit_len).map(|s| s.id.seq),
                        outcome.deferred_min_seq,
                    ) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    let cand = prefix_cover(peer, session_cover, next_unjudged);
                    if self
                        .doc
                        .validate_gap_budget(&coalesced[..admit_len], cand.as_ref())
                        .is_ok()
                    {
                        pcover = cand;
                        break;
                    }
                    admit_len -= 1;
                    partial = true;
                }
            }
            let any_unadmitted = admit_len < coalesced.len();
            let admitted = &coalesced[..admit_len];
            let cutoff_seq = admitted.last().map_or(0, |s| s.last().seq);
            for &span in admitted {
                self.refusals.refuse(span, SyncRejectReason::RateLimited);
                self.refusals.skip(span);
                self.reject_to_author(
                    author,
                    span,
                    SyncRejectReason::RateLimited,
                    "room size limit exceeded",
                )?;
            }
            let mut unblocked_placeholders = Vec::new();
            for place in core::mem::take(&mut outcome.unjudged_places) {
                if admit_len > 0 && (!any_unadmitted || place.op_ids().last().seq <= cutoff_seq) {
                    self.keep_placeholder(place, now_ms, &mut unblocked_placeholders)?;
                }
            }
            if !unblocked_placeholders.is_empty() {
                let ph_outcome = Outcome {
                    placeholders: unblocked_placeholders,
                    ..Outcome::default()
                };
                let _ = self.pass_on(principal, ph_outcome, applied_out)?;
            }
            if partial {
                if !admitted.is_empty() {
                    self.doc.observe_ops_batch(admitted, pcover.as_ref());
                }
            } else {
                self.doc
                    .observe_ops_batch(&outcome.unjudged_spans, session_cover);
            }
            let acked = self.safe_seq(peer);
            if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
                session.note_ack(acked);
                if partial {
                    session.needs_digest = true;
                }
            }
        } else if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
            session.needs_digest = true;
        }
        Err(SyncError::SnapshotTooLarge {
            bytes: post_buf.len().max(max_doc.saturating_add(1)),
            max_bytes: max_doc,
        })
    }

    /// Sends everyone what they need of `outcome`.
    pub(super) fn pass_on(
        &mut self,
        principal: &PeerPrincipal,
        outcome: Outcome,
        mut applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<Vec<RefusedRecord>, SyncError> {
        let author = principal.session_id;
        let peer = principal.peer_id;
        let cap = self.config.per_peer_outbox_cap;
        // The author may have dropped the refused characters already, and may have got returning
        // ones without their text.
        let returned = self.doc.take_returned_text();
        if !outcome.placeholders.is_empty() || !returned.is_empty() {
            let records = outcome.placeholders.iter().chain(&returned);
            let frame = self.supplement(records.cloned().collect())?;
            if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
                session.push_reliable_delta(frame, cap);
            }
        }

        // Placeholders come first: accepted operations hang below them.
        let mut accepted = outcome.placeholders;
        for (rec, forward) in outcome.accepted {
            if forward {
                accepted.push(rec);
            } else {
                self.refusals.skip(rec.op_ids());
            }
        }
        if !accepted.is_empty() {
            self.refusals.take_skipped(peer, &mut accepted);
            let others = self.peers.len() - usize::from(author.is_some());
            if others > 0 || applied_out.is_some() {
                let outgoing = self.outgoing(&accepted, returned);
                let mut fanout_vv = VersionVector::new();
                for rec in &accepted {
                    fanout_vv.observe(rec.op_ids().last());
                }
                let mut units = outcome.units;
                units.sort_unstable_by_key(|unit| unit.ids.id.seq);
                let proofs = match self.config.signing_key {
                    Some(key) => accepted
                        .iter()
                        .map(|r| auth::sign_record(&key, self.config.room_id, r))
                        .collect::<Result<Vec<_>, _>>()?,
                    None => Vec::new(),
                };
                let delta = NvCrdtDelta::new(peer, fanout_vv, accepted).with_units(units);
                let mut fanout = SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncDelta {
                        room_epoch: self.room_epoch,
                        delta,
                    },
                )
                .with_proofs(proofs);
                let mut bytes = fanout.encode_bytes()?;
                if let Some(out) = applied_out.as_deref_mut() {
                    out.push(bytes.clone());
                }
                if let (Some(records), SyncBody::SyncDelta { delta, .. }) =
                    (outgoing, &mut fanout.body)
                {
                    if let Some(key) = self.config.signing_key {
                        fanout.proofs = records
                            .iter()
                            .map(|r| auth::sign_record(&key, self.config.room_id, r))
                            .collect::<Result<Vec<_>, _>>()?;
                    }
                    delta.records = records;
                    bytes = fanout.encode_bytes()?;
                }
                for (&sid, session) in &mut self.peers {
                    if Some(sid) != author {
                        session.push_reliable_delta(bytes.clone(), cap);
                    }
                }
            }
        }

        if !outcome.compensating.is_empty() {
            let mut override_vv = VersionVector::new();
            for rec in &outcome.compensating {
                override_vv.observe(rec.op_ids().last());
            }
            let delta = NvCrdtDelta::new(self.doc.local_peer(), override_vv, outcome.compensating);
            let body = SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta,
            };
            let bytes = SyncFrame::new(self.config.room_id, body)
                .with_flags(SYNC_FLAG_AUTHORITATIVE_OVERRIDE)
                .encode_bytes()?;
            if let Some(out) = applied_out {
                out.push(bytes.clone());
            }
            for session in self.peers.values_mut() {
                session.push_reliable_control(OutboundChannel::ReliableSync, bytes.clone());
            }
        }
        Ok(outcome.refused)
    }
}
