//! Text records in a [`Room`]: merging accepted ones and dealing with references to refused text.

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextOp, TextReference, TextSeq};
use nativeview_crdt::{CrdtRecord, PeerId};

use super::handlers::{Refused, slot_refusal};
use super::{Room, RoomPolicy};
use crate::doc::record_state_key;
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::wire::{SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Splits off what the room judged before. Only text records can be partly known.
    pub(super) fn unjudged_parts(&self, rec: CrdtRecord) -> Vec<CrdtRecord> {
        let ids = rec.op_ids();
        let parts = if ids.id.seq == 0 {
            return vec![rec];
        } else {
            self.doc.unobserved(ids)
        };
        if parts == [ids] {
            return vec![rec];
        }
        let CrdtRecord::Text {
            namespace,
            text_id,
            op,
        } = rec
        else {
            return Vec::new();
        };
        parts
            .into_iter()
            .map(|part| CrdtRecord::Text {
                namespace,
                text_id,
                op: op.slice((part.id.seq - ids.id.seq) as u32, part.len),
            })
            .collect()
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
            && self.doc.read_text(key).is_some_and(|t| t.waits_for(ids))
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

    /// Encodes the refusals `author` has to know about: those of operations it still counts as its
    /// own, up to `seen`.
    pub(super) fn repeated_refusals(
        &self,
        author: PeerId,
        seen: u64,
    ) -> Result<Vec<Bytes>, SyncError> {
        self.refusals
            .of(author)
            .filter(|refusal| refusal.ids.id.seq <= seen)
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
