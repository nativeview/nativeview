//! A room that knows less than this client: its server went on from an older copy.
//!
//! What this client wrote it can send again. What others wrote it cannot: the room has no way to
//! tell whether they really did. So the client takes over the room's state, or there would be two
//! versions of the document for good, and keeps the rest aside. It can be offered to the room
//! ([`SyncClient::offer_set_aside`]), whose policy decides.
//!
//! Own work that hangs below something lost (a word typed behind it) has no place any more. It keeps
//! its ids and moves to where its left neighbor is now, so whatever refers to it stays right: the
//! text of a new list entry, a unit, a step of the undo history.

use std::collections::BTreeMap;

use nativeview_crdt::text::{DeleteSteps, IdSpan, TextAnchor, TextBody, TextOp};
use nativeview_crdt::{CrdtRecord, IdSet, NvCrdtDelta, OpId, PeerId, VersionVector};

use super::rollback::is_placeholder;
use super::{RoomStatus, SyncClient};
use crate::doc::{is_retractable, record_state_key, text_part};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::wire::{SyncBody, SyncFrame};

/// How long a client waits for a room whose server nodes may still be exchanging what they know.
const PATIENCE_MS: u64 = 5_000;
/// Time between two looks at such a room.
const LOOK_AGAIN_MS: u64 = 1_000;

/// The room knows less than this client.
#[derive(Debug, Clone)]
pub(crate) struct Behind {
    /// Last operation the room knows, for every other peer it knows less from.
    pub(crate) peers: Vec<(PeerId, u64)>,
    /// Last own operation the room knows.
    pub(crate) own: u64,
    /// The room will not learn more by itself; its whole state is on the way.
    pub(crate) is_settled: bool,
    since_ms: u64,
    look_at_ms: u64,
}

/// What becomes of an own operation.
enum Home {
    /// It goes as it is.
    Here(CrdtRecord),
    /// Text that goes behind another character, or to the start.
    Behind(StateKey, Option<OpId>, OpId, String),
}

/// The operations the room has, and those this client can still send. Counting would not do: either
/// side can know an operation without the one before it.
struct Kept(IdSet);

impl Kept {
    fn has(&self, ids: IdSpan) -> bool {
        self.0.outside(ids).is_empty()
    }

    fn has_id(&self, id: OpId) -> bool {
        self.has(IdSpan::new(id, 1))
    }

    /// Whether everything `record` refers to is there.
    fn has_references(&self, record: &CrdtRecord) -> bool {
        match record {
            CrdtRecord::Text { op, .. } => op.references().all(|ids| self.has(ids)),
            CrdtRecord::Say(say) => {
                let ops = say.about.iter().flat_map(|about| &about.ops);
                ops.chain(&say.answers).all(|&ids| self.has(ids))
            }
            CrdtRecord::Unsay(unsay) => self.has_id(unsay.say),
            CrdtRecord::RgaInsert { after_id, .. } => after_id.is_none_or(|id| self.has_id(id)),
            CrdtRecord::RgaDelete { target_id, .. } => self.has_id(*target_id),
            CrdtRecord::OrSetRemove { removed_tag, .. } => self.has_id(*removed_tag),
            _ => true,
        }
    }
}

impl SyncClient {
    /// Notes that the room knows less than this client.
    pub(super) fn begin_rewind(
        &mut self,
        peers: Vec<(PeerId, u64)>,
        own: u64,
        is_settled: bool,
        now_ms: u64,
    ) {
        let since_ms = self.behind.as_ref().map_or(now_ms, |b| b.since_ms);
        self.behind = Some(Behind {
            peers,
            own,
            is_settled,
            since_ms,
            look_at_ms: now_ms.saturating_add(LOOK_AGAIN_MS),
        });
    }

    /// Looks again whether the server nodes have caught up with each other.
    pub(super) fn look_again(&mut self, now_ms: u64) {
        let Some(behind) = &mut self.behind else {
            return;
        };
        if behind.is_settled || now_ms < behind.look_at_ms {
            return;
        }
        behind.look_at_ms = now_ms.saturating_add(LOOK_AGAIN_MS);
        let is_enough = now_ms.saturating_sub(behind.since_ms) >= PATIENCE_MS;
        self.send_join(is_enough);
    }

    /// Takes over the whole state of a room that knows less.
    pub(super) fn adopt_room_state(
        &mut self,
        state: &NvCrdtDelta,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        let Some(behind) = self.behind.take() else {
            return Ok(());
        };
        self.seal_unsent();
        // `kept` tracks only records actually materialized in `state` slots (for `find_home`
        // reference resolution), while `judged` also includes `CrdtRecord::Skipped` above-gap
        // ranges so already-judged refused above-gap ops never survive an overflow takeover.
        let mut kept = Kept(
            state
                .records
                .iter()
                .filter(|r| !matches!(r, CrdtRecord::Skipped { .. }))
                .map(CrdtRecord::op_ids)
                .collect(),
        );
        let judged: IdSet = state.records.iter().map(CrdtRecord::op_ids).collect();
        let room: BTreeMap<PeerId, u64> = behind.peers.iter().copied().collect();
        let mut known = VersionVector::new();
        for (peer, seq) in self.doc.version_vector().iter() {
            known.set_max(peer, room.get(&peer).map_or(seq, |&room| seq.min(room)));
        }
        known.forget(self.peer_id);
        known.set_max(self.peer_id, behind.own);

        let mut own = Vec::new();
        let missing = self.doc.full_delta_since(&known);
        let missing_units = missing.units;
        for record in missing
            .records
            .into_iter()
            .filter(|rec| !is_placeholder(rec))
        {
            if record.op_ids().id.peer == self.peer_id {
                let ids = record.op_ids();
                let unseen = judged.outside(ids);
                if unseen.is_empty() {
                    continue;
                }
                if unseen == [ids] {
                    own.push(record);
                } else {
                    let first = ids.id.seq;
                    for part in unseen {
                        own.push(text_part(&record, (part.id.seq - first) as u32, part.len));
                    }
                }
            } else {
                let missing = kept.0.outside(record.op_ids());
                let first = record.op_ids().id.seq;
                let parts = missing.into_iter();
                let parts =
                    parts.map(|ids| text_part(&record, (ids.id.seq - first) as u32, ids.len));
                self.set_aside.extend(parts);
            }
        }
        self.set_aside_units = missing_units
            .into_iter()
            .filter(|unit| unit.ids.id.peer != self.peer_id)
            .collect();
        let units = self.doc.units.among(&own);
        // Own operations refer to earlier ones only.
        own.sort_by_key(|rec| rec.op_ids().id.seq);
        let mut homes = Vec::with_capacity(own.len());
        for record in own {
            // Every operation of a held-down delete key deletes one character of its own.
            let parts = match &record {
                CrdtRecord::Text {
                    op:
                        TextOp::Delete {
                            steps: DeleteSteps::Forward | DeleteSteps::Backward,
                            ..
                        },
                    ..
                } if !kept.has_references(&record) => {
                    let count = record.op_ids().len;
                    (0..count).map(|at| text_part(&record, at, 1)).collect()
                }
                _ => vec![record],
            };
            for part in parts {
                let ids = part.op_ids();
                if let Some(home) = self.find_home(&kept, part) {
                    kept.0.insert(ids);
                    homes.push(home);
                } else {
                    self.refused.push(ids);
                }
            }
        }

        // Before resetting local state for takeover, surface any watched optimistic block whose
        // creation op was skipped/refused in the takeover snapshot (`judged` but not `kept`) and
        // has non-empty text in its slot so the author never loses words silently across takeover.
        let takeover_orphans: Vec<(OpId, StateKey, String)> = self
            .watched_block_texts
            .iter()
            .filter(|&(&op, _)| judged.outside(IdSpan::new(op, 1)).is_empty() && !kept.has_id(op))
            .map(|(&op, &key)| {
                let text = self
                    .doc
                    .read_text(key)
                    .map_or_else(String::new, |t| t.as_str().to_owned());
                (op, key, text)
            })
            .collect();
        for (block_op, text_key, text) in takeover_orphans {
            self.watched_block_texts.remove(&block_op);
            self.note_rejected_block_text(
                block_op,
                text_key,
                text,
                crate::wire::SyncRejectReason::ConflictRejected,
            );
        }

        self.doc.reset_all_slots_keep_clock();
        self.optimistic_backups.clear();
        self.pending_records.clear();
        self.doc.apply_delta_with_frontier(state, now_ms, true)?;
        let adopted_vv = self.doc.version_vector().clone();
        self.unacked_records.clear();
        for home in homes {
            let record = match home {
                Home::Here(record) => record,
                Home::Behind(key, after, id, text) => {
                    let record = self.doc.insert_text_behind(key, after, id, &text)?;
                    self.unacked_records.push(record);
                    continue;
                }
            };
            if let Some(key) = record_state_key(&record)
                && !is_retractable(&record)
            {
                self.snapshot_confirmed_slot_if_needed(key);
            }
            self.doc.apply_record(&record, now_ms)?;
            self.unacked_records.push(record);
        }
        for unit in units {
            self.doc.units.insert(unit);
        }
        self.doc.close_own_gaps();
        self.state_epoch = self.room_epoch;
        self.status = RoomStatus::Connected;
        self.enqueue_takeover_adopted_digest(adopted_vv);
        self.push_own_since(behind.own);
        Ok(())
    }

    /// Finds the place of an own operation among what the room has and what was kept before. `None`
    /// when nothing is left of it.
    fn find_home(&self, kept: &Kept, mut record: CrdtRecord) -> Option<Home> {
        if kept.has_references(&record) {
            return Some(Home::Here(record));
        }
        let key = record_state_key(&record);
        let first = record.op_ids().id;
        // What is there when this operation is applied.
        let is_there = |id: OpId| kept.has_id(id) && (id.peer != first.peer || id.seq < first.seq);
        let left = |spans: &mut Vec<IdSpan>| {
            let ids = spans.iter().flat_map(|span| {
                (0..span.len).map(|at| OpId::new(span.id.peer, span.id.seq + u64::from(at)))
            });
            let there: IdSet = ids
                .filter(|&id| is_there(id))
                .map(|id| IdSpan::new(id, 1))
                .collect();
            *spans = spans
                .iter()
                .flat_map(|&span| there.within(span).collect::<Vec<_>>())
                .collect();
            !spans.is_empty()
        };
        match &mut record {
            CrdtRecord::Text { op, .. } => match op {
                TextOp::Insert {
                    body: TextBody::Text(words),
                    ..
                } => {
                    let text = self.doc.read_text(key?)?;
                    let at = text.resolve(&TextAnchor::before(first))?.offset;
                    let before = text
                        .authored_ranges()
                        .take_while(|(range, _)| range.start < at);
                    let after = before
                        .flat_map(|(range, ids)| {
                            let words = &text.as_str()[range.start..range.end.min(at)];
                            let count = words.chars().count() as u64;
                            (0..count).map(move |n| OpId::new(ids.id.peer, ids.id.seq + n))
                        })
                        .filter(|&id| is_there(id))
                        .last();
                    let words = core::mem::take(words);
                    Some(Home::Behind(key?, after, first, words))
                }
                TextOp::Delete { spans, .. } => left(spans).then_some(Home::Here(record)),
                TextOp::Fill { parts, .. } => {
                    parts.retain(|part| kept.has(part.span));
                    (!parts.is_empty()).then_some(Home::Here(record))
                }
                _ => None,
            },
            CrdtRecord::RgaInsert { after_id, .. } => {
                let list = self.doc.read_rga(key?)?;
                let at = list.all_ids().iter().position(|&id| id == first)?;
                let before = list.all_ids()[..at].iter().rev();
                *after_id = before
                    .copied()
                    .find(|&id| !list.is_deleted(id) && is_there(id));
                Some(Home::Here(record))
            }
            CrdtRecord::Say(say) => {
                // Limited to characters that are gone, it is about nothing, and not about all.
                say.about.retain_mut(|about| {
                    left(&mut about.ops) && (about.chars.is_empty() || left(&mut about.chars))
                });
                left(&mut say.answers);
                (!say.about.is_empty()).then_some(Home::Here(record))
            }
            _ => None,
        }
    }

    /// What others wrote and the room does not have any more, because its server went on from an
    /// older copy. It is not part of the document.
    #[inline]
    pub fn set_aside(&self) -> &[CrdtRecord] {
        &self.set_aside
    }

    /// The texts in [`Self::set_aside`], as `(text, author, words)`, to show them to the user.
    pub fn set_aside_texts(&self) -> Vec<(StateKey, PeerId, String)> {
        let mut out: Vec<(StateKey, PeerId, String)> = Vec::new();
        for record in &self.set_aside {
            if let (
                Some(key),
                CrdtRecord::Text {
                    op:
                        TextOp::Insert {
                            id,
                            body: TextBody::Text(text),
                            ..
                        },
                    ..
                },
            ) = (record_state_key(record), record)
            {
                out.push((key, id.peer, text.clone()));
            }
        }
        out
    }

    /// Forgets [`Self::set_aside`] and returns it.
    pub fn take_set_aside(&mut self) -> Vec<CrdtRecord> {
        core::mem::take(&mut self.set_aside)
    }

    /// Offers [`Self::set_aside`] to the room under the names of its authors. The room only takes it
    /// if its policy trusts this user with that ([`crate::RoomPolicy::accept_offer`]); what it
    /// refuses is reported in [`Self::rejections`]. Returns `false` when there is nothing to offer
    /// or no connection.
    pub fn offer_set_aside(&mut self) -> bool {
        if self.status != RoomStatus::Connected || self.set_aside.is_empty() {
            return false;
        }
        let raw_records = self.take_set_aside();
        let units = core::mem::take(&mut self.set_aside_units);
        let mut records = Vec::with_capacity(raw_records.len());
        let mut proofs = Vec::new();
        for rec in raw_records {
            let ops = rec.op_ids();
            if let Some(&proof) = self.op_proofs.get(&ops) {
                records.push(rec);
                proofs.push(proof);
                continue;
            }
            // Iterative predecessor DP over sorted candidate spans (`sub_seq < next`) finds an
            // exact contiguous non-overlapping partition of `start_seq..end_excl` without
            // recursion so long histories cannot overflow the thread stack.
            let peer = ops.id.peer.0;
            let start_seq = ops.id.seq;
            let end_excl = ops.last().seq.saturating_add(1);
            let candidates: Vec<(u64, u64, &(CrdtRecord, crate::room::OpProof))> = self
                .signed_records
                .range((peer, start_seq, 0)..)
                .take_while(|(k, _)| k.0 == peer && k.1 < end_excl)
                .filter_map(|(k, val)| {
                    let next = k.1.checked_add(u64::from(k.2))?;
                    (next <= end_excl).then_some((k.1, next, val))
                })
                .collect();
            let mut prev_edge: std::collections::BTreeMap<u64, (u64, usize)> =
                std::collections::BTreeMap::new();
            let mut reachable: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
            reachable.insert(start_seq);
            for (idx, &(sub_seq, next, _)) in candidates.iter().enumerate() {
                if reachable.contains(&sub_seq) && !reachable.contains(&next) {
                    reachable.insert(next);
                    prev_edge.insert(next, (sub_seq, idx));
                    if next == end_excl {
                        break;
                    }
                }
            }
            if reachable.contains(&end_excl) {
                let mut chosen = Vec::new();
                let mut cur = end_excl;
                while cur != start_seq {
                    let Some(&(prev, idx)) = prev_edge.get(&cur) else {
                        break;
                    };
                    chosen.push(idx);
                    cur = prev;
                }
                chosen.reverse();
                for idx in chosen {
                    let (sub_rec, sub_proof) = candidates[idx].2;
                    records.push(sub_rec.clone());
                    proofs.push(*sub_proof);
                }
            } else {
                // Fallback for partial-overlap sliced records (e.g. backup already had `1..=2` of
                // a server-signed `1..=5` text insert, so `set_aside` holds `3..=5`): find one or
                // more original server-signed records covering `start_seq..end_excl` and send them
                // intact with their proofs; `Room::handle_offer` verifies the original HMAC before
                // slicing via `unjudged_parts`.
                let mut covering: Vec<&(CrdtRecord, crate::room::OpProof)> = Vec::new();
                let mut covered_until = start_seq;
                if let Some((k, val)) = self
                    .signed_records
                    .range(..=(peer, start_seq, u32::MAX))
                    .next_back()
                    && k.0 == peer
                    && let Some(end) = k.1.checked_add(u64::from(k.2))
                    && end > start_seq
                {
                    covering.push(val);
                    covered_until = end;
                }
                if covered_until < end_excl {
                    for (k, val) in self
                        .signed_records
                        .range((peer, start_seq.saturating_add(1), 0)..)
                        .take_while(|(k, _)| k.0 == peer && k.1 < end_excl)
                    {
                        if k.1 <= covered_until
                            && let Some(end) = k.1.checked_add(u64::from(k.2))
                            && end > covered_until
                        {
                            covering.push(val);
                            covered_until = end;
                            if covered_until >= end_excl {
                                break;
                            }
                        }
                    }
                }
                if covered_until >= end_excl && !covering.is_empty() {
                    for (orig_rec, orig_proof) in covering {
                        records.push(orig_rec.clone());
                        proofs.push(*orig_proof);
                    }
                } else {
                    records.push(rec);
                }
            }
        }
        let offer = NvCrdtDelta::new(self.peer_id, VersionVector::new(), records).with_units(units);
        let frame = SyncFrame::new(self.room_id, SyncBody::Offer(offer)).with_proofs(proofs);
        self.sync_outbox.push_back(frame);
        true
    }
}
