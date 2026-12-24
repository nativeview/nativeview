//! Optimistic edits of synced texts.
//!
//! Text is not rolled back from a copy like other slots. The refused operation itself is taken
//! back ([`nativeview_crdt::TextSeq::retract`]), so typing costs no copy of the text and nothing
//! that arrived or was typed in the meantime is replayed.

use nativeview_crdt::CrdtRecord;
use nativeview_crdt::text::{IdSpan, TextEdit};

use super::SyncClient;
use crate::doc::{TextCommand, record_state_key, text_record};
use crate::error::SyncError;
use crate::handles::StateKey;

impl SyncClient {
    /// Optimistic local edit of the text at `key`. Returns the operation with what reverts it, or
    /// `None` when a [`TextCommand::Revert`] or [`TextCommand::Restore`] had nothing to do.
    pub fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<Option<TextEdit>, SyncError> {
        let edit = self.doc.edit_text(key, command, now_ms)?;
        if let Some(edit) = &edit {
            self.queue_local_record(text_record(key, edit.op.clone()));
        }
        Ok(edit)
    }

    /// Takes a refused text record back.
    pub(super) fn retract_text(&mut self, record: &CrdtRecord) {
        if let (Some(key), CrdtRecord::Text { op, .. }) = (record_state_key(record), record) {
            self.doc.retract_text(key, op);
            self.refused_text.push((key, op.op_ids()));
        }
    }

    /// Takes the text operations that were refused since the last call. Whoever keeps an undo
    /// history has to drop them from it ([`nativeview_crdt::text::TextHistory::forget`]).
    pub fn take_refused_text(&mut self) -> Vec<(StateKey, IdSpan)> {
        core::mem::take(&mut self.refused_text)
    }
}
