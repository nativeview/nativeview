//! What a [`Room`] does with the operations of a peer: one verdict for each unit, then merging the
//! accepted ones and passing them on.

mod fanout;

use std::collections::BTreeMap;

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextOp};
use nativeview_crdt::{CrdtRecord, IdSet, NvCrdtDelta, OpId, Unit, VersionVector};

use super::handlers::{Refused, prefix_cover, push_coalesced_reject, slot_refusal};
use super::security::{is_clock_ahead, validate_author};
use super::{PeerPrincipal, RefusedRecord, Room, RoomPolicy};
use crate::doc::{Group, SyncSlotKind, group, record_state_key};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};
use crate::wire::{AuthorityMode, PeerRole, SyncRejectReason};

/// What one delta did to a room.
#[derive(Default)]
pub(super) struct Outcome {
    pub(super) refused: Vec<RefusedRecord>,
    pub(super) accepted: Vec<(CrdtRecord, bool)>,
    pub(super) units: Vec<Unit>,
    pub(super) placeholders: Vec<CrdtRecord>,
    pub(super) lists: BTreeMap<SyncSlotId, Vec<usize>>,
    pub(super) compensating: Vec<CrdtRecord>,
    pub(super) author_rejects: Vec<(IdSpan, SyncRejectReason, &'static str)>,
    pub(super) deferred_policy_tail: bool,
    pub(super) deferred_gap_rollback: bool,
    pub(super) deferred_min_seq: Option<u64>,
    pub(super) judged_ops: Vec<IdSpan>,
    pub(super) unjudged_spans: Vec<IdSpan>,
    pub(super) unjudged_places: Vec<CrdtRecord>,
}

impl Outcome {
    fn note_unjudged(&mut self, records: &[CrdtRecord]) {
        for rec in records {
            self.unjudged_spans.push(rec.op_ids());
            if let Some(p) = super::refusals::placeholder(rec) {
                self.unjudged_places.push(p);
            }
        }
    }
}

impl<P: RoomPolicy> Room<P> {
    /// Judges the records of a peer or of a session the server hosts, merges the accepted ones, and
    /// passes them on. Returns the refused ones.
    pub(in crate::room) fn judge(
        &mut self,
        principal: &PeerPrincipal,
        is_catchup: bool,
        delta: NvCrdtDelta,
        now_ms: u64,
        applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<Vec<RefusedRecord>, SyncError> {
        Ok(self
            .judge_with_accept(principal, is_catchup, delta, now_ms, applied_out)?
            .0)
    }

    /// Same as [`Self::judge`], also returning the highest op sequence genuinely accepted in this
    /// batch (so policy-only refusal batches never falsely confirm a pending overflow takeover).
    pub(in crate::room) fn judge_with_accept(
        &mut self,
        principal: &PeerPrincipal,
        is_catchup: bool,
        delta: NvCrdtDelta,
        now_ms: u64,
        mut applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<(Vec<RefusedRecord>, Option<u64>), SyncError> {
        let author = principal.session_id;
        let peer = principal.peer_id;
        if self.retired_peers.contains(&peer) {
            self.reject_to_author(
                author,
                IdSpan::new(OpId::new(peer, 0), 1),
                SyncRejectReason::Unauthorized,
                "peer has been permanently retired",
            )?;
            return Err(SyncError::PeerRetired(peer));
        }
        let work = self
            .doc
            .estimate_frame_work(&delta.records, self.config.max_frame_work_units);
        if work > self.config.max_frame_work_units {
            self.reject_to_author(
                author,
                IdSpan::new(OpId::new(peer, 0), 1),
                SyncRejectReason::RateLimited,
                "frame work budget exceeded",
            )?;
            return Err(SyncError::FrameWorkBudgetExceeded {
                work,
                budget: self.config.max_frame_work_units,
            });
        }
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

        let avail_control = author.and_then(|sid| self.peers.get(&sid)).map_or(usize::MAX, |s| {
            super::config::MAX_PER_PEER_CONTROL_QUEUE
                .saturating_sub(s.control_outbox.len())
                .saturating_sub(1)
        });
        let refusal_budget = avail_control.min(super::refusals::MAX_REFUSALS_PER_PEER);
        // Arm rollback whenever `max_doc_bytes` is set OR the peer already has ahead-of-gap
        // ranges (even a single coalesced text record can expand via `unjudged_parts` into many
        // disjoint spans and defer mid-batch), keeping doc/refusals/gap tracking atomic.
        let rollback_guard = (self.config.max_doc_bytes.is_some()
            || (author.is_some() && self.doc.has_ahead_gaps(peer)))
        .then(|| (self.config.max_doc_bytes, self.doc.clone_exact(), self.refusals.clone()));

        let mut outcome = Outcome::default();
        let mut groups = group(delta.records, &delta.units);
        groups.sort_by_key(|g| {
            g.unit.map_or_else(
                || g.records.iter().map(|r| r.op_ids().id.seq).min().unwrap_or(0),
                |u| u.ids.id.seq,
            )
        });
        let judge_res: Result<(), SyncError> = (|| {
            for group in groups {
                if let Some(def_min) = self.judge_group(principal, group, now_ms, refusal_budget, &mut outcome)? {
                    outcome.deferred_min_seq = Some(def_min);
                    outcome.deferred_policy_tail = true;
                    break;
                }
            }

            if !outcome.deferred_policy_tail {
                let brought: IdSet = batch_ops[..count].iter().collect();
                for unit in &delta.units {
                    for hole in brought.outside(unit.ids) {
                        for ids in self.doc.unobserved(hole) {
                            self.refusals.skip(ids);
                        }
                    }
                }
            }

            if !outcome.lists.is_empty() {
                let mut all_changed = Vec::new();
                {
                    let records: Vec<&CrdtRecord> = outcome.accepted.iter().map(|(rec, _)| rec).collect();
                    for (slot, indices) in core::mem::take(&mut outcome.lists) {
                        self.doc.apply_rga_batch_slot_data(slot, &records, &indices, |ix| all_changed.push(ix));
                    }
                }
                for ix in all_changed {
                    outcome.accepted[ix].1 = true;
                }
            }

            if outcome.deferred_policy_tail {
                let pcover = prefix_cover(peer, session_cover.as_ref(), outcome.deferred_min_seq);
                if self.doc.validate_gap_budget(&outcome.judged_ops, pcover.as_ref()).is_err() {
                    outcome.deferred_gap_rollback = true;
                    return Ok(());
                }
                self.doc.observe_ops_batch(&outcome.judged_ops, pcover.as_ref());
            } else {
                self.doc.observe_ops_batch(&batch_ops, session_cover.as_ref());
            }
            Ok(())
        })();

        if let Err(err) = judge_res {
            if let Some((_, pre_doc, pre_refusals)) = rollback_guard {
                self.doc = pre_doc;
                self.refusals = pre_refusals;
            }
            return Err(err);
        }

        if outcome.deferred_gap_rollback {
            if let Some((_, pre_doc, pre_refusals)) = rollback_guard {
                self.doc = pre_doc;
                self.refusals = pre_refusals;
            }
            if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
                session.needs_digest = true;
            }
            return Ok((Vec::new(), None));
        }

        if let Some((Some(max_doc), pre_doc, pre_refusals)) = rollback_guard {
            self.enforce_max_doc_bytes(
                principal,
                max_doc,
                pre_doc,
                pre_refusals,
                &mut outcome,
                session_cover.as_ref(),
                avail_control,
                refusal_budget,
                now_ms,
                applied_out.as_deref_mut(),
            )?;
        }

        for (part, reason, detail) in core::mem::take(&mut outcome.author_rejects) {
            self.reject_to_author(author, part, reason, detail)?;
        }

        let accepted_max_seq = outcome
            .accepted
            .iter()
            .map(|(rec, _)| rec.op_ids().last().seq)
            .max();
        let acked = self.safe_seq(peer);
        if let Some(session) = author.and_then(|sid| self.peers.get_mut(&sid)) {
            session.note_ack(acked);
            if outcome.deferred_policy_tail {
                session.needs_digest = true;
            }
        }
        Ok((self.pass_on(principal, outcome, applied_out)?, accepted_max_seq))
    }

    /// Decides about one unit, or one record that stands for itself, and merges it or remembers the
    /// refusal. Returns `Ok(None)` when the entire group was judged, or `Ok(Some(deferred_min_seq))`
    /// when `refusal_budget` deferred either a whole atomic unit or remaining non-unit slices.
    fn judge_group(
        &mut self,
        principal: &PeerPrincipal,
        group: Group,
        now_ms: u64,
        refusal_budget: usize,
        out: &mut Outcome,
    ) -> Result<Option<u64>, SyncError> {
        let author = principal.session_id;
        let ids = match group.unit {
            Some(unit) => unit.ids,
            None => group.records[0].op_ids(),
        };
        let records: Vec<CrdtRecord> = group
            .records
            .into_iter()
            .flat_map(|rec| self.unjudged_parts(rec))
            .collect();
        if records.is_empty() {
            return Ok(None);
        }
        let is_whole = group.unit.is_none() || self.doc.unobserved(ids) == [ids];
        let verdict = if is_whole {
            self.examine(principal, &records, now_ms)
        } else {
            Err((SyncRejectReason::ConflictRejected, "part of this unit was judged before", false))
        };
        let (reason, detail, by_policy) = match verdict {
            Ok(placeholders) => {
                if self.config.max_doc_bytes.is_some() {
                    out.note_unjudged(&records);
                }
                for placeholder in placeholders {
                    if self.doc.apply_record_data(&placeholder, now_ms)? {
                        out.placeholders.push(placeholder);
                    }
                }
                match group.unit {
                    Some(unit) => out.judged_ops.push(unit.ids),
                    None => out.judged_ops.extend(records.iter().map(CrdtRecord::op_ids)),
                }
                self.merge(records, now_ms, out)?;
                if let Some(unit) = group.unit {
                    self.doc.units.insert(unit);
                    out.units.push(unit);
                }
                return Ok(None);
            }
            Err(refused) => refused,
        };
        let atomic_unit = group.unit.is_some() && is_whole;
        let mut admit_count = records.len();
        if author.is_some() {
            let mut probe = out.author_rejects.len();
            let mut prev = out.author_rejects.last().copied();
            if atomic_unit {
                let coalesces = prev.as_mut().is_some_and(|(ls, lr, ld)| {
                    *lr == reason
                        && *ld == detail
                        && ls.id.peer == ids.id.peer
                        && ls.id.seq.saturating_add(u64::from(ls.len)) == ids.id.seq
                        && ls.len.checked_add(ids.len).is_some()
                });
                if !coalesces && probe + 1 > refusal_budget {
                    return Ok(Some(ids.id.seq));
                }
            } else {
                admit_count = 0;
                for rec in &records {
                    let part = rec.op_ids();
                    if let Some((ls, lr, ld)) = prev.as_mut()
                        && *lr == reason
                        && *ld == detail
                        && ls.id.peer == part.id.peer
                        && ls.id.seq.saturating_add(u64::from(ls.len)) == part.id.seq
                        && let Some(merged) = ls.len.checked_add(part.len)
                    {
                        ls.len = merged;
                    } else if probe + 1 > refusal_budget {
                        break;
                    } else {
                        probe += 1;
                        prev = Some((part, reason, detail));
                    }
                    admit_count += 1;
                }
                if admit_count == 0 {
                    return Ok(Some(records[0].op_ids().id.seq));
                }
            }
        }
        let deferred_min = (admit_count < records.len()).then(|| records[admit_count].op_ids().id.seq);
        let admitted = &records[..admit_count];
        if self.config.max_doc_bytes.is_some() {
            out.note_unjudged(admitted);
        }
        if atomic_unit {
            push_coalesced_reject(&mut out.author_rejects, ids, reason, detail);
            self.refusals.refuse(ids, reason);
            self.refusals.skip(ids);
            out.judged_ops.push(ids);
        } else {
            for rec in admitted {
                let part = rec.op_ids();
                push_coalesced_reject(&mut out.author_rejects, part, reason, detail);
                self.refusals.refuse(part, reason);
                self.refusals.skip(part);
                out.judged_ops.push(part);
            }
        }
        for rec in admitted {
            self.keep_place(rec, now_ms, &mut out.placeholders)?;
            if by_policy
                && self.config.authority_mode == AuthorityMode::ServerValidated
                && let Some(comp) = self.build_compensating_record(rec, now_ms)
            {
                let _ = self.doc.apply_record_data(&comp, now_ms)?;
                out.compensating.push(comp);
            }
        }
        if author.is_none() {
            let refused = records.into_iter().take(admit_count).map(|record| RefusedRecord { record, reason });
            out.refused.extend(refused);
        }
        Ok(deferred_min)
    }

    fn examine(
        &self,
        principal: &PeerPrincipal,
        records: &[CrdtRecord],
        now_ms: u64,
    ) -> Result<Vec<CrdtRecord>, Refused> {
        if let [CrdtRecord::Skipped { .. }] = records {
            return Ok(Vec::new());
        }
        let max_drift = self.config.max_clock_drift_ms;
        if principal.session_id.is_some()
            && records.iter().any(|rec| is_clock_ahead(rec, now_ms, max_drift))
        {
            return Err((SyncRejectReason::ClockDriftExceeded, "clock is too far ahead", true));
        }
        if principal.role == PeerRole::ReadOnly {
            return Err((SyncRejectReason::Unauthorized, "read-only peer cannot mutate room", true));
        }
        self.policy
            .validate_unit(principal, &self.doc, records, &self.people)
            .map_err(|(reason, detail)| (reason, detail, true))?;
        self.check_records(records)
    }

    /// Whether the document can take all of `records`, as [`Self::examine`] says.
    pub(in crate::room) fn check_records(&self, records: &[CrdtRecord]) -> Result<Vec<CrdtRecord>, Refused> {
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

    fn merge(
        &mut self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        out: &mut Outcome,
    ) -> Result<(), SyncError> {
        for rec in records {
            let forward = match &rec {
                CrdtRecord::RgaInsert { namespace, list_id, .. }
                | CrdtRecord::RgaDelete { namespace, list_id, .. } => {
                    let key = StateKey::scoped(*namespace, *list_id, 0);
                    let slot = self.doc.ensure_slot(key, SyncSlotKind::RgaList, *namespace, *list_id, 0)?;
                    out.lists.entry(slot).or_default().push(out.accepted.len());
                    false
                }
                _ => self.doc.apply_record_data(&rec, now_ms)?,
            };
            out.accepted.push((rec, forward));
        }
        Ok(())
    }
}
