//! Text records in a [`Room`]: merging accepted ones and dealing with references to refused text.

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextBody, TextOp, TextReference, TextSeq, TextSide};
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, PeerId, VersionVector};

use super::handlers::{Refused, slot_refusal};
use super::{Room, RoomPolicy};
use crate::doc::{record_state_key, text_part, text_record};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::wire::{SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Splits off what the room judged before. Only text records can be partly known.
    ///
    /// Text for characters the room has the text of is dropped as well: it is not looked at, so no
    /// rule could judge it.
    pub(super) fn unjudged_parts(&self, mut rec: CrdtRecord) -> Vec<CrdtRecord> {
        let key = record_state_key(&rec);
        if let CrdtRecord::Text { op, .. } = &mut rec
            && let Some(text) = key.and_then(|key| self.doc.read_text(key))
        {
            text.drop_known_fill(op);
        }
        let ids = rec.op_ids();
        let parts = if ids.id.seq == 0 {
            return vec![rec];
        } else {
            self.doc.unobserved(ids)
        };
        if parts == [ids] {
            return vec![rec];
        }
        if !matches!(rec, CrdtRecord::Text { .. }) {
            return Vec::new();
        }
        parts
            .into_iter()
            .map(|part| text_part(&rec, (part.id.seq - ids.id.seq) as u32, part.len))
            .collect()
    }

    /// Applied records as participants get them, with text that `returned` through them, or `None`
    /// when they travel as they are.
    pub(super) fn outgoing(
        &self,
        records: &[CrdtRecord],
        returned: Vec<CrdtRecord>,
    ) -> Option<Vec<CrdtRecord>> {
        let forms: Vec<Option<Vec<CrdtRecord>>> = records
            .iter()
            .map(|rec| self.doc.outgoing_text(rec))
            .collect();
        if returned.is_empty() && forms.iter().all(Option::is_none) {
            return None;
        }
        let pairs = records.iter().zip(forms);
        Some(
            pairs
                .flat_map(|(rec, form)| form.unwrap_or_else(|| vec![rec.clone()]))
                .chain(returned)
                .collect(),
        )
    }

    /// Encodes records that tell nothing about versions: what they carry was counted before.
    pub(super) fn supplement(&self, records: Vec<CrdtRecord>) -> Result<Bytes, SyncError> {
        SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta: NvCrdtDelta::new(self.doc.local_peer(), VersionVector::new(), records),
            },
        )
        .encode_bytes()
    }

    fn missing_in(&self, key: StateKey, op: &TextOp) -> Vec<TextReference> {
        match self.doc.read_text(key) {
            Some(text) => text.missing_references(op),
            None => TextSeq::new().missing_references(op),
        }
    }

    /// Whether the room has judged any of `ids`: what it judged and does not have never arrives.
    fn is_judged(&self, ids: IdSpan) -> bool {
        self.doc.unobserved(ids) != [ids]
    }

    /// Merges an accepted text record. Returns whether other peers need it.
    ///
    /// Its author may have typed on after text that was refused in the meantime. The refused
    /// characters then become invisible placeholders, for this room and for everyone else.
    pub(super) fn accept_text(
        &mut self,
        rec: &CrdtRecord,
        now_ms: u64,
        placeholders: &mut Vec<CrdtRecord>,
    ) -> Result<bool, Refused> {
        let CrdtRecord::Text {
            namespace,
            text_id,
            op,
        } = rec
        else {
            return Ok(false);
        };
        let key = StateKey::scoped(*namespace, *text_id, 0);
        // A placeholder can itself hang below refused text, so work from the top down. Each step
        // puts one refusal in its place, where it is not missing any more even if it has to wait
        // for text that is still on its way. So this ends after at most all remembered refusals.
        let mut path: Vec<TextOp> = Vec::new();
        loop {
            if let Some(next) = self.next_placeholder(key, path.last().unwrap_or(op))? {
                if path.contains(&next) {
                    return Err((
                        SyncRejectReason::InvalidSchema,
                        "refused text refers to itself",
                        false,
                    ));
                }
                path.push(next);
                continue;
            }
            let Some(op) = path.pop() else {
                break;
            };
            let placeholder = CrdtRecord::Text {
                namespace: *namespace,
                text_id: *text_id,
                op,
            };
            if self
                .doc
                .apply_record_data(&placeholder, now_ms)
                .map_err(slot_refusal)?
            {
                placeholders.push(placeholder);
            }
        }
        self.doc
            .apply_record_data(rec, now_ms)
            .map_err(slot_refusal)
    }

    /// First refused text `op` refers to that has no placeholder yet.
    fn next_placeholder(&self, key: StateKey, op: &TextOp) -> Result<Option<TextOp>, Refused> {
        // Deleting characters that do not exist yet, or taking back a delete that has not been made,
        // would decide about something another person is going to do. The author's own can be
        // missing because a frame got lost.
        let own = op.op_ids();
        let early = |ids: IdSpan| {
            matches!(op, TextOp::Delete { .. } | TextOp::TakeBack { .. })
                && (ids.id.peer != own.id.peer || ids.last().seq >= own.id.seq)
        };
        for reference in self.missing_in(key, op) {
            let ids = reference.ids();
            let gone = match reference {
                TextReference::Chars(_) => {
                    if let Some(placeholder) = self.refusals.placeholder_in(key, ids) {
                        return Ok(Some(placeholder));
                    }
                    self.is_judged(ids)
                }
                // A statement about an own delete that was refused has no effect and harms nobody.
                TextReference::Ops(_) => false,
            };
            if gone || early(ids) {
                return Err((
                    SyncRejectReason::ConflictRejected,
                    "refers to text the room does not have",
                    false,
                ));
            }
        }
        Ok(None)
    }

    /// Remembers a refused record. Operations that arrived earlier and wait for refused text get
    /// their placeholder now.
    pub(super) fn refuse(
        &mut self,
        rec: &CrdtRecord,
        reason: SyncRejectReason,
        now_ms: u64,
        placeholders: &mut Vec<CrdtRecord>,
    ) -> Result<(), SyncError> {
        let Some(key) = record_state_key(rec) else {
            return Ok(());
        };
        self.refusals.refuse(rec, key, reason);
        let ids = rec.op_ids();
        if let CrdtRecord::Text {
            namespace,
            text_id,
            op: TextOp::Insert { .. },
        } = rec
            && self
                .doc
                .read_text(key)
                .is_some_and(|t| !t.awaited(ids).is_empty())
            && let Some(op) = self.refusals.placeholder_in(key, ids)
        {
            let placeholder = CrdtRecord::Text {
                namespace: *namespace,
                text_id: *text_id,
                op,
            };
            if let Ok(true) = self.accept_text(&placeholder, now_ms, placeholders) {
                placeholders.push(placeholder);
            }
        }
        Ok(())
    }

    /// Closes the gaps in the operations of `peer`, who lost its local state and cannot send them
    /// any more. Its next ones are numbered behind everything known.
    ///
    /// Text that hangs below a lost character is not lost with it: the character gets a placeholder
    /// at the end of the document, because nobody knows where it was.
    pub(super) fn abandon_lost_operations(
        &mut self,
        peer: PeerId,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        let mut records = Vec::new();
        for gap in self.doc.gaps_of(peer) {
            for (key, awaited) in self.doc.awaited_text(gap) {
                for span in awaited {
                    records.push(text_record(
                        key,
                        TextOp::Insert {
                            id: span.id,
                            parent: None,
                            side: TextSide::Right,
                            body: TextBody::Refused(span.len),
                        },
                    ));
                }
            }
            self.refusals.skip(gap);
            self.doc.observe_ops(gap);
        }
        for record in &records {
            self.doc.apply_record_data(record, now_ms)?;
        }
        records.extend(self.doc.take_returned_text());
        self.refusals.take_skipped(peer, &mut records);
        if records.is_empty() {
            return Ok(());
        }
        let mut seen = VersionVector::new();
        for record in &records {
            seen.observe(record.op_ids().last());
        }
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta: NvCrdtDelta::new(peer, seen, records),
            },
        )
        .encode_bytes()?;
        let cap = self.config.per_peer_outbox_cap;
        for session in self.peers.values_mut() {
            session.push_reliable_delta(frame.clone(), cap);
        }
        Ok(())
    }

    /// Encodes the refusals of `author`'s operations. It ignores those it handled before and those
    /// from before it lost its local state.
    pub(super) fn repeated_refusals(&self, author: PeerId) -> Result<Vec<Bytes>, SyncError> {
        self.refusals
            .of(author)
            .map(|refusal| {
                SyncFrame::new(
                    self.config.room_id,
                    SyncBody::SyncReject {
                        rejected: refusal.ids,
                        reason: refusal.reason,
                        detail: String::new(),
                    },
                )
                .encode_bytes()
            })
            .collect()
    }
}
