//! Optimistic edits of synced texts.
//!
//! Text is not rolled back from a copy like other slots. The refused operation itself is taken
//! back ([`nativeview_crdt::TextSeq::retract`]), so typing costs no copy of the text and nothing
//! that arrived or was typed in the meantime is replayed.

use std::collections::BTreeMap;

use nativeview_crdt::text::{IdSpan, RestoredText, TextBody, TextOp, TextStep, TextUndo};
use nativeview_crdt::{CrdtRecord, OpId, SeqRanges};

use super::SyncClient;
use crate::doc::{TextCommand, record_state_key, text_record};
use crate::error::SyncError;
use crate::handles::StateKey;

impl SyncClient {
    /// Optimistic local edit of the text at `key`. Returns its operations with what reverts them.
    pub fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<Vec<TextStep>, SyncError> {
        let steps = self.doc.edit_text(key, command, now_ms)?;
        for step in &steps {
            if let (TextOp::Delete { op, .. }, Some(undo)) = (&step.op, &step.undo) {
                self.deleted_text.insert(op.seq, undo.clone());
            }
            self.queue_local_record(text_record(key, step.op.clone()));
        }
        Ok(steps)
    }

    /// Decides how a catch-up delta describes own characters whose delete the room has not judged.
    ///
    /// If the room refuses the delete, author and room must agree on what returns. A character that
    /// was sent before may be there already, so it travels with its text again and returns. One
    /// that never left this client stays private: it travels as deleted, now and later, and does
    /// not return.
    pub(super) fn describe_deleted_text(&mut self, records: &mut Vec<CrdtRecord>) {
        if self.deleted_text.is_empty() {
            return;
        }
        let mut known: BTreeMap<u64, &RestoredText> = BTreeMap::new();
        for undo in self.deleted_text.values() {
            if let TextUndo::Restore(texts) = undo {
                let own = texts.iter().filter(|t| t.span.id.peer == self.peer_id);
                known.extend(own.map(|t| (t.span.id.seq, t)));
            }
        }
        for record in core::mem::take(records) {
            let CrdtRecord::Text {
                namespace,
                text_id,
                op:
                    op @ TextOp::Insert {
                        body: TextBody::Deleted(_),
                        ..
                    },
            } = &record
            else {
                records.push(record);
                continue;
            };
            let ids = op.op_ids();
            let end = ids.last().seq + 1;
            let mut at = ids.id.seq;
            while at < end {
                let sent = at <= self.sent_through && !self.unsent_text.contains(at);
                let text = known
                    .range(..=at)
                    .next_back()
                    .map(|(&start, text)| (start, *text))
                    .filter(|(start, text)| at - start < u64::from(text.span.len));
                // One piece has one answer: up to the next text, sent border, or private range.
                let mut stop = match text {
                    Some((start, text)) => end.min(start + u64::from(text.span.len)),
                    None => known
                        .range(at..)
                        .next()
                        .map_or(end, |(&next, _)| end.min(next)),
                };
                if at <= self.sent_through {
                    stop = stop.min(self.sent_through + 1);
                }
                if let Some((from, to)) = self.unsent_text.range_at_or_after(at) {
                    stop = stop.min(if from <= at { to } else { from });
                }
                let (skip, take) = ((at - ids.id.seq) as u32, (stop - at) as u32);
                let mut piece = op.slice(skip, take);
                if let TextOp::Insert { body, .. } = &mut piece
                    && let Some((start, text)) = text
                {
                    if sent {
                        let chars = text.text.chars().skip((at - start) as usize);
                        *body = TextBody::Text(chars.take(take as usize).collect());
                    } else {
                        self.unsent_text.insert(at, stop);
                    }
                }
                records.push(CrdtRecord::Text {
                    namespace: *namespace,
                    text_id: *text_id,
                    op: piece,
                });
                at = stop;
            }
        }
    }

    /// Appends the parts of `text` that the room has as well.
    fn push_sent_parts(&self, text: &RestoredText, out: &mut Vec<RestoredText>) {
        let start = text.span.id.seq;
        let mut sent = SeqRanges::new();
        sent.insert(start, start + u64::from(text.span.len));
        if text.span.id.peer == self.peer_id {
            for (from, to) in self.unsent_text.iter() {
                sent.remove(from, to);
            }
        }
        for (from, to) in sent.iter() {
            let len = (to - from) as usize;
            let chars = text.text.chars().skip((from - start) as usize).take(len);
            out.push(RestoredText {
                span: IdSpan::new(OpId::new(text.span.id.peer, from), len as u32),
                text: chars.collect(),
                // The marks on these characters were never removed.
                formats: Vec::new(),
            });
        }
    }

    /// Takes a refused text record back.
    pub(super) fn retract_text(&mut self, record: &CrdtRecord) {
        let (Some(key), CrdtRecord::Text { op, .. }) = (record_state_key(record), record) else {
            return;
        };
        let ids = op.op_ids();
        let mut texts = Vec::new();
        // The text returns, so it is no longer deleted text that waits for a verdict.
        let mut undone = self.deleted_text.split_off(&ids.id.seq);
        self.deleted_text
            .append(&mut undone.split_off(&(ids.last().seq + 1)));
        for undo in undone.into_values() {
            if let TextUndo::Restore(restored) = undo {
                for text in &restored {
                    self.push_sent_parts(text, &mut texts);
                }
            }
        }
        self.doc
            .retract_text(key, op, Some(&TextUndo::Restore(texts)));
    }
}
