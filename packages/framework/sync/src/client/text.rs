//! Optimistic edits of synced texts.
//!
//! Text is not rolled back from a copy like other slots. The refused operation itself is taken
//! back ([`nativeview_crdt::TextSeq::retract`]), so typing costs no copy of the text and nothing
//! that arrived or was typed in the meantime is replayed.

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, History};

use super::SyncClient;
use crate::doc::TextCommand;
use crate::error::SyncError;
use crate::handles::StateKey;

impl SyncClient {
    /// Optimistic local edit of the text at `key`. Returns its operation, for
    /// [`nativeview_crdt::Step::add`].
    pub fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        let record = self.doc.edit_text(key, command, now_ms)?;
        self.queue_local_record(record.clone());
        self.record_orphan_if_rejected(key);
        Ok(record)
    }

    /// Deletes characters of the text at `key` by id, also those somebody else has deleted: they stay
    /// gone when the other one takes that back. Returns the operation, or `None` when the text has
    /// none of them.
    pub fn delete_text(
        &mut self,
        key: StateKey,
        chars: &[IdSpan],
    ) -> Result<Option<CrdtRecord>, SyncError> {
        let record = self.doc.delete_chars(key, chars)?;
        if let Some(record) = &record {
            self.queue_local_record(record.clone());
        }
        Ok(record)
    }

    /// Brings back deleted characters of the text at `key`, whoever deleted them. The room decides
    /// whether this peer may. Returns the statement, or `None` when none of them is deleted.
    pub fn restore_text(
        &mut self,
        key: StateKey,
        chars: &[IdSpan],
        now_ms: u64,
    ) -> Result<Option<CrdtRecord>, SyncError> {
        let Some(about) = self.doc.restoring(key, chars) else {
            return Ok(None);
        };
        self.say(false, vec![about], now_ms).map(Some)
    }

    /// Says that operations are in effect, or that they are not, and answers everything this client
    /// knows about them ([`nativeview_crdt::says`]). Returns the statement, for
    /// [`nativeview_crdt::Step::add`].
    pub fn say(
        &mut self,
        on: bool,
        about: Vec<About>,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        let known = self.doc.says.counting(&about, None);
        self.say_answering(on, about, known, now_ms)
    }

    /// Says that operations are in effect, or that they are not, answering the specific earlier
    /// statements in `answers`.
    pub fn say_answering(
        &mut self,
        on: bool,
        about: Vec<About>,
        answers: Vec<IdSpan>,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        self.unit(now_ms, |client| {
            let mut made = Vec::new();
            let said = client.doc.say(on, about, answers, &mut made);
            let record = made.first().cloned();
            made.into_iter()
                .for_each(|rec| client.queue_local_record(rec));
            said?;
            record.ok_or(SyncError::InvalidValue("a statement about nothing"))
        })
    }

    /// Asks the room for the hidden text of deleted characters `spans` in `key`.
    ///
    /// Invalid spans are ignored, duplicates/overlaps are coalesced, and large requests are
    /// chunked into [`crate::wire::frame::MAX_REQUEST_TEXT_SPANS`]-sized frames.
    /// The room decides via [`crate::RoomPolicy::may_read_hidden`] (refused by default).
    pub fn request_text(&mut self, key: StateKey, spans: Vec<IdSpan>) {
        if spans.is_empty()
            || !matches!(
                self.status,
                super::RoomStatus::Connected | super::RoomStatus::Syncing
            )
        {
            return;
        }
        let mut unique = nativeview_crdt::IdSet::default();
        for span in spans {
            if span.validate().is_ok() {
                unique.insert(span);
            }
        }
        let coalesced: Vec<IdSpan> = unique.iter().collect();
        if coalesced.is_empty() {
            return;
        }
        for chunk in coalesced.chunks(crate::wire::frame::MAX_REQUEST_TEXT_SPANS) {
            self.sync_outbox.push_back(crate::wire::SyncFrame::new(
                self.room_id,
                crate::wire::SyncBody::RequestText {
                    key,
                    spans: chunk.to_vec(),
                },
            ));
        }
    }

    /// Undoes the latest step of `history`. Returns `false` when there is none.
    ///
    /// All of it is one unit. When it fails, or the room refuses it, [`Self::take_refused`] names its
    /// operations, and the step is where it was once the history has forgotten them.
    pub fn undo(&mut self, history: &mut History, now_ms: u64) -> Result<bool, SyncError> {
        self.shift(history, now_ms, false)
    }

    /// Reverts the latest [`Self::undo`]. If somebody else has said otherwise about the step in the
    /// meantime and this client knows it, this answers them.
    pub fn redo(&mut self, history: &mut History, now_ms: u64) -> Result<bool, SyncError> {
        self.shift(history, now_ms, true)
    }

    fn shift(&mut self, history: &mut History, now_ms: u64, redo: bool) -> Result<bool, SyncError> {
        self.unit(now_ms, |client| {
            let mut made = Vec::new();
            let acted = client.doc.shift(history, redo, &mut made);
            made.into_iter()
                .for_each(|rec| client.queue_local_record(rec));
            acted
        })
    }

    /// Takes the records to send now. What was typed and deleted again before anyone saw it stays
    /// here ([`nativeview_crdt::TextSeq::seal`]).
    pub(super) fn seal_pending(&mut self) -> Vec<CrdtRecord> {
        let mut out = Vec::with_capacity(self.pending_records.len());
        for rec in core::mem::take(&mut self.pending_records) {
            let Some(sealed) = self.doc.seal_text(&rec) else {
                out.push(rec);
                continue;
            };
            let ids = rec.op_ids();
            if let Some(at) = self.unacked_records.iter().rposition(|r| r.op_ids() == ids) {
                self.unacked_records.splice(at..=at, sealed.iter().cloned());
            }
            out.extend(sealed);
        }
        out
    }

    /// Takes the ids of the operations that were refused since the last call. Whoever keeps an undo
    /// history has to drop them from it ([`nativeview_crdt::History::forget`]).
    pub fn take_refused(&mut self) -> Vec<IdSpan> {
        core::mem::take(&mut self.refused)
    }
}
