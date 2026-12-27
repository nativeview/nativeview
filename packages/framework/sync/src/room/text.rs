//! Records in a [`Room`] that refer to others: what was judged before, and what hangs below something
//! refused.

use bytes::Bytes;
use nativeview_crdt::text::{IdSpan, TextOp, TextSeq};
use nativeview_crdt::{CrdtRecord, IdSet, NvCrdtDelta, PeerId, Say, VersionVector};

use super::handlers::Refused;
use super::refusals::placeholder;
use super::{Room, RoomPolicy};
use crate::doc::{record_state_key, text_part};
use crate::error::SyncError;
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
        if let CrdtRecord::Skipped { .. } = rec {
            return parts
                .into_iter()
                .map(|ids| CrdtRecord::Skipped { ids })
                .collect();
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

    /// What `rec` refers to that the document does not have.
    fn missing_in(&self, rec: &CrdtRecord) -> Vec<IdSpan> {
        match (record_state_key(rec), rec) {
            (Some(key), CrdtRecord::Text { op, .. }) => match self.doc.read_text(key) {
                Some(text) => text.missing_references(op),
                None => TextSeq::new().missing_references(op),
            },
            (
                Some(key),
                CrdtRecord::RgaInsert {
                    after_id: Some(after),
                    ..
                }
                | CrdtRecord::RgaRefused {
                    after_id: Some(after),
                    ..
                },
            ) => {
                let list = self.doc.read_rga(key);
                let is_known = list.is_some_and(|list| list.get(*after).is_some());
                let missing = (!is_known).then(|| IdSpan::new(*after, 1));
                missing.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether the room has judged any of `ids`: what it judged and does not have never arrives.
    fn is_judged(&self, ids: IdSpan) -> bool {
        self.doc.unobserved(ids) != [ids]
    }

    /// Finds the refused operations `rec` hangs below. Its author may have gone on behind something
    /// that was refused in the meantime. Its place then becomes an invisible placeholder, for this
    /// room and for everyone else.
    ///
    /// `together` are the records that arrive as one unit with `rec`. Appends the placeholders the
    /// room does not have yet to `out`, each behind those it hangs below itself.
    pub(super) fn find_placeholders(
        &self,
        rec: &CrdtRecord,
        together: &[CrdtRecord],
        out: &mut Vec<CrdtRecord>,
    ) -> Result<(), Refused> {
        let mut there: IdSet = together
            .iter()
            .chain(&*out)
            .map(CrdtRecord::op_ids)
            .collect();
        // A placeholder can itself hang below something refused, so work from the top down. Each
        // step puts one refusal in its place. So this ends after at most all remembered refusals.
        let mut path: Vec<CrdtRecord> = Vec::new();
        loop {
            let top = path.last().unwrap_or(rec);
            if let Some(next) = self.next_placeholder(top, &there)? {
                if path.contains(next) {
                    return Err((
                        SyncRejectReason::InvalidSchema,
                        "refused operations refer to each other",
                        false,
                    ));
                }
                path.push(next.clone());
                continue;
            }
            let Some(placeholder) = path.pop() else {
                return Ok(());
            };
            there.insert(placeholder.op_ids());
            out.push(placeholder);
        }
    }

    /// First refused operation `rec` refers to that has no placeholder yet and is not in `there`.
    fn next_placeholder(
        &self,
        rec: &CrdtRecord,
        there: &IdSet,
    ) -> Result<Option<&CrdtRecord>, Refused> {
        if let CrdtRecord::Say(say) = rec {
            return self.check_say(say, there).map(|()| None);
        }
        let Some(key) = record_state_key(rec) else {
            return Ok(None);
        };
        // Deleting characters that do not exist yet would decide about something another person is
        // going to do. The author's own can be missing because a frame got lost.
        let own = rec.op_ids();
        let decides = matches!(
            rec,
            CrdtRecord::Text {
                op: TextOp::Delete { .. },
                ..
            }
        );
        let early =
            |ids: IdSpan| decides && (ids.id.peer != own.id.peer || ids.last().seq >= own.id.seq);
        let is_text = matches!(rec, CrdtRecord::Text { .. });
        let missing = self.missing_in(rec).into_iter();
        for ids in missing.flat_map(|ids| there.outside(ids)) {
            if let Some(placeholder) = self.refusals.placeholder_in(key, ids) {
                return Ok(Some(placeholder));
            }
            // An entry behind one the room has forgotten comes at the end of the list.
            let gone = is_text && self.is_judged(ids);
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

    /// Refuses a statement about something the room does not have, or that answers one: it would
    /// decide about what another person is going to do or say. An own operation can be missing,
    /// because it was refused. Then there is nothing to switch, and that harms nobody.
    fn check_say(&self, say: &Say, there: &IdSet) -> Result<(), Refused> {
        let author = say.op.peer;
        let lacks = say.about.iter().any(|about| {
            let mut ops = about.ops.iter();
            ops.any(|&ops| {
                self.doc
                    .lacks(author, about.slot, ops, |ids| there.outside(ids))
            })
        });
        let foreign = say.answers.iter().filter(|ids| ids.id.peer != author);
        let is_early = foreign.clone().any(|&ids| !self.doc.says().has_all(ids));
        if lacks || is_early {
            return Err((
                SyncRejectReason::ConflictRejected,
                "a statement about something the room does not have",
                false,
            ));
        }
        Ok(())
    }

    /// Remembers where a refused record stood. Operations that arrived earlier and wait for it get
    /// their placeholder now.
    pub(super) fn keep_place(
        &mut self,
        rec: &CrdtRecord,
        now_ms: u64,
        placeholders: &mut Vec<CrdtRecord>,
    ) -> Result<(), SyncError> {
        let Some(place) = placeholder(rec) else {
            return Ok(());
        };
        self.keep_placeholder(place, now_ms, placeholders)
    }

    /// Stores a pre-built compact placeholder skeleton in `self.refusals` and unblocks any
    /// already-waiting dependent text/RGA operations in `self.doc`.
    pub(super) fn keep_placeholder(
        &mut self,
        place: CrdtRecord,
        now_ms: u64,
        placeholders: &mut Vec<CrdtRecord>,
    ) -> Result<(), SyncError> {
        let Some(key) = record_state_key(&place) else {
            return Ok(());
        };
        let ids = place.op_ids();
        let text = self.doc.read_text(key);
        let list = self.doc.read_rga(key);
        let is_awaited = text.is_some_and(|text| !text.awaited(ids).is_empty())
            || list.is_some_and(|list| list.is_awaited(ids.id));
        self.refusals.keep_place(place.clone());
        if !is_awaited {
            return Ok(());
        }
        if let Ok(mut needed) = self.check_records(core::slice::from_ref(&place)) {
            needed.push(place);
            for place in needed {
                if self.doc.apply_record_data(&place, now_ms)? {
                    placeholders.push(place);
                }
            }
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
