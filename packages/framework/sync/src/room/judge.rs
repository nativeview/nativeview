//! What a [`Room`] does with the operations of a peer: one verdict for each unit, then merging the
//! accepted ones and passing them on.

use std::collections::BTreeMap;

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextOp};
use nativeview_crdt::{CrdtRecord, IdSet, NvCrdtDelta, OpId, Unit, VersionVector};

use super::handlers::{Refused, slot_refusal};
use super::security::{is_clock_ahead, validate_author};
use super::{OutboundChannel, PeerPrincipal, RefusedRecord, Room, RoomPolicy};
use crate::doc::{Group, SyncSlotKind, group, record_state_key};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};
use crate::wire::{
    AuthorityMode, PeerRole, SYNC_FLAG_AUTHORITATIVE_OVERRIDE, SyncBody, SyncFrame,
    SyncRejectReason,
};

/// What one delta did to a room.
#[derive(Default)]
struct Outcome {
    refused: Vec<RefusedRecord>,
    /// Records of accepted units, and whether others need them.
    accepted: Vec<(CrdtRecord, bool)>,
    units: Vec<Unit>,
    placeholders: Vec<CrdtRecord>,
    /// List operations, applied together at the end: indices into `accepted`.
    lists: BTreeMap<SyncSlotId, Vec<usize>>,
    compensating: Vec<CrdtRecord>,
}

impl<P: RoomPolicy> Room<P> {
    /// Judges the records of a peer or of a session the server hosts, merges the accepted ones, and
    /// passes them on. Returns the refused ones.
    pub(super) fn judge(
        &mut self,
        principal: &PeerPrincipal,
        is_catchup: bool,
        delta: NvCrdtDelta,
        now_ms: u64,
        applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<Vec<RefusedRecord>, SyncError> {
        let author = principal.session_id;
        let peer = principal.peer_id;
        let mut batch_ops = Vec::with_capacity(delta.records.len() + delta.units.len());
        for rec in &delta.records {
            if let Err((reason, err)) = validate_author(peer, rec) {
                self.reject_to_author(
                    author,
                    rec.op_ids(),
                    reason,
                    "security validation rejected record",
                )?;
                return Err(err);
            }
            batch_ops.push(rec.op_ids());
        }
        let count = batch_ops.len();
        for unit in &delta.units {
            if unit.ids.id.peer != peer {
                return Err(SyncError::PeerSpoofing {
                    session_peer: peer,
                    record_peer: unit.ids.id.peer,
                });
            }
            batch_ops.push(unit.ids);
        }

        // When the peer sends a causal catch-up snapshot (`SYNC_FLAG_FULL_SNAPSHOT`), trust only
        // its own peer frontier so coalesced CRDT overwrites pass the gap-budget preflight cleanly.
        let session_cover = is_catchup.then(|| {
            let mut vv = VersionVector::new();
            vv.set_max(peer, delta.version_vector.get(peer));
            vv
        });
        if let Err(err) = self
            .doc
            .validate_gap_budget(&batch_ops, session_cover.as_ref())
        {
            self.reject_to_author(
                author,
                IdSpan::new(OpId::new(peer, 0), 1),
                SyncRejectReason::RateLimited,
                "out-of-order sequence gap budget exceeded",
            )?;
            return Err(err);
        }

        let mut outcome = Outcome::default();
        for group in group(delta.records, &delta.units) {
            self.judge_group(principal, group, now_ms, &mut outcome)?;
        }

        // What a unit counts but does not bring was replaced before anyone saw it.
        let brought: IdSet = batch_ops[..count].iter().collect();
        for unit in &delta.units {
            for hole in brought.outside(unit.ids) {
                for ids in self.doc.unobserved(hole) {
                    self.refusals.skip(ids);
                }
            }
        }

        // Batch multi-record RGA bursts into one `RgaList::apply_batch` per slot (`O(N log N)`).
        for (slot, indices) in core::mem::take(&mut outcome.lists) {
            let records: Vec<&CrdtRecord> = outcome.accepted.iter().map(|(rec, _)| rec).collect();
            let mut changed = Vec::new();
            self.doc
                .apply_rga_batch_slot_data(slot, &records, &indices, |ix| changed.push(ix));
            for ix in changed {
                outcome.accepted[ix].1 = true;
            }
        }

        // Commit all judged ops (accepted and refused) + single-peer catch-up cover in one unified
        // pass so reverse-ordered batches and policy rejections never freeze the peer.
        self.doc
            .observe_ops_batch(&batch_ops, session_cover.as_ref());

        // The acknowledgement covers only the gapless prefix: an operation that is still missing
        // must stay with its author until it is judged.
        let acked = self.safe_seq(peer);
        if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
            session.note_ack(acked);
        }
        self.pass_on(principal, outcome, applied_out)
    }

    /// Decides about one unit, or one record that stands for itself, and merges it or remembers the
    /// refusal. Nothing of a refused unit reaches the document.
    fn judge_group(
        &mut self,
        principal: &PeerPrincipal,
        group: Group,
        now_ms: u64,
        out: &mut Outcome,
    ) -> Result<(), SyncError> {
        let author = principal.session_id;
        let ids = match group.unit {
            Some(unit) => unit.ids,
            None => group.records[0].op_ids(),
        };
        // Every operation is judged once. A record that arrives again, alone or as part of a
        // coalesced catch-up record, could get another verdict than the one its author knows.
        let records: Vec<CrdtRecord> = group
            .records
            .into_iter()
            .flat_map(|rec| self.unjudged_parts(rec))
            .collect();
        if records.is_empty() {
            return Ok(());
        }
        let is_whole = group.unit.is_none() || self.doc.unobserved(ids) == [ids];
        let verdict = if is_whole {
            self.examine(principal, &records, now_ms)
        } else {
            Err((
                SyncRejectReason::ConflictRejected,
                "part of this unit was judged before",
                false,
            ))
        };
        let (reason, detail, by_policy) = match verdict {
            Ok(placeholders) => {
                for placeholder in placeholders {
                    if self.doc.apply_record_data(&placeholder, now_ms)? {
                        out.placeholders.push(placeholder);
                    }
                }
                self.merge(records, now_ms, out)?;
                if let Some(unit) = group.unit {
                    self.doc.units.insert(unit);
                    out.units.push(unit);
                }
                return Ok(());
            }
            Err(refused) => refused,
        };
        let parts = match group.unit {
            Some(_) if is_whole => vec![ids],
            _ => records.iter().map(CrdtRecord::op_ids).collect(),
        };
        for part in parts {
            self.reject_to_author(author, part, reason, detail)?;
            self.refusals.refuse(part, reason);
        }
        for rec in &records {
            self.keep_place(rec, now_ms, &mut out.placeholders)?;
            if by_policy
                && self.config.authority_mode == AuthorityMode::ServerValidated
                && let Some(comp) = self.build_compensating_record(rec, now_ms)
            {
                let _ = self.doc.apply_record_data(&comp, now_ms)?;
                out.compensating.push(comp);
            }
        }
        self.refusals.skip(ids);
        if author.is_none() {
            let refused = records
                .into_iter()
                .map(|record| RefusedRecord { record, reason });
            out.refused.extend(refused);
        }
        Ok(())
    }

    /// Asks everything that could speak against `records`, and changes nothing. Returns the
    /// placeholders of refused operations they refer to, in the order in which they are needed.
    fn examine(
        &self,
        principal: &PeerPrincipal,
        records: &[CrdtRecord],
        now_ms: u64,
    ) -> Result<Vec<CrdtRecord>, Refused> {
        if let [CrdtRecord::Skipped { .. }] = records {
            return Ok(Vec::new());
        }
        // A hosted session runs on the clock of the server.
        let max_drift = self.config.max_clock_drift_ms;
        if principal.session_id.is_some()
            && records
                .iter()
                .any(|rec| is_clock_ahead(rec, now_ms, max_drift))
        {
            return Err((
                SyncRejectReason::ClockDriftExceeded,
                "clock is too far ahead",
                true,
            ));
        }
        if principal.role == PeerRole::ReadOnly {
            return Err((
                SyncRejectReason::Unauthorized,
                "read-only peer cannot mutate room",
                true,
            ));
        }
        self.policy
            .validate_unit(principal, &self.doc, records, &self.people)
            .map_err(|(reason, detail)| (reason, detail, true))?;
        self.check_records(records)
    }

    /// Whether the document can take all of `records`, as [`Self::examine`] says.
    pub(super) fn check_records(&self, records: &[CrdtRecord]) -> Result<Vec<CrdtRecord>, Refused> {
        self.doc
            .validate_delta_slots_preflight(records)
            .map_err(slot_refusal)?;
        let mut placeholders = Vec::new();
        for rec in records {
            self.find_placeholders(rec, records, &mut placeholders)?;
        }
        let mut texts: BTreeMap<StateKey, Vec<&TextOp>> = BTreeMap::new();
        for rec in records.iter().chain(&placeholders) {
            if let (Some(key), CrdtRecord::Text { op, .. }) = (record_state_key(rec), rec) {
                texts.entry(key).or_default().push(op);
            }
        }
        for (key, ops) in texts {
            self.doc.check_text(key, &ops).map_err(slot_refusal)?;
        }
        Ok(placeholders)
    }

    /// Merges records that [`Self::check_records`] found nothing against.
    fn merge(
        &mut self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        out: &mut Outcome,
    ) -> Result<(), SyncError> {
        for rec in records {
            let forward = match &rec {
                CrdtRecord::RgaInsert {
                    namespace, list_id, ..
                }
                | CrdtRecord::RgaDelete {
                    namespace, list_id, ..
                } => {
                    let key = StateKey::scoped(*namespace, *list_id, 0);
                    let slot = self.doc.ensure_slot(
                        key,
                        SyncSlotKind::RgaList,
                        *namespace,
                        *list_id,
                        0,
                    )?;
                    let at = out.accepted.len();
                    out.lists.entry(slot).or_default().push(at);
                    false
                }
                _ => self.doc.apply_record_data(&rec, now_ms)?,
            };
            out.accepted.push((rec, forward));
        }
        Ok(())
    }

    /// Sends everyone what they need of `outcome`.
    fn pass_on(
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
                let delta = NvCrdtDelta::new(peer, fanout_vv, accepted).with_units(units);
                let mut fanout = SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncDelta {
                        room_epoch: self.room_epoch,
                        delta,
                    },
                );
                let mut bytes = fanout.encode_bytes()?;
                if let Some(out) = applied_out.as_deref_mut() {
                    out.push(bytes.clone());
                }
                if let (Some(records), SyncBody::SyncDelta { delta, .. }) =
                    (outgoing, &mut fanout.body)
                {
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
