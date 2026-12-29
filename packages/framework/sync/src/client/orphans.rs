//! Optimistic block-text orphan tracking and provenance proof inspection for [`SyncClient`].

use std::collections::HashMap;

use nativeview_crdt::OpId;
use nativeview_crdt::text::IdSpan;

use super::SyncClient;
use crate::handles::StateKey;
use crate::room::OpProof;
use crate::wire::SyncRejectReason;

/// Text typed into an optimistically created block whose creation was later refused by room
/// policy, leaving the text accepted in a slot that no block references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedText {
    /// Operation id of the refused block creation entry.
    pub block_op: OpId,
    /// Text slot key where the author's words landed.
    pub text_key: StateKey,
    /// The words that would otherwise be invisible / lost to the author.
    pub text: String,
    /// Machine-readable reason the block creation was rejected.
    pub reason: SyncRejectReason,
}

/// Maximum optimistic block-text watches / rejected block records retained per [`SyncClient`].
const MAX_WATCHED_BLOCK_TEXTS: usize = 1_024;

impl SyncClient {
    /// Registers an optimistic block-creation operation (`block_op`) with the text slot key
    /// (`text_key`) where text for that block is written. If the room later refuses `block_op`,
    /// any text typed into `text_key` is surfaced via [`Self::orphaned_texts`] instead of being
    /// silently lost.
    pub fn watch_block_text(&mut self, block_op: OpId, text_key: StateKey) {
        if !self.watched_block_texts.contains_key(&block_op)
            && self.watched_block_texts.len() >= MAX_WATCHED_BLOCK_TEXTS
            && let Some(&oldest) = self
                .watched_block_texts
                .keys()
                .min_by_key(|op| (op.seq, op.peer.0))
        {
            self.watched_block_texts.remove(&oldest);
        }
        self.watched_block_texts.insert(block_op, text_key);
    }

    /// Records a rejected block's text key (bounded) and emits an [`OrphanedText`] notification
    /// when `text` is non-empty, updating any existing entry for `(block_op, text_key)`.
    pub(crate) fn note_rejected_block_text(
        &mut self,
        block_op: OpId,
        text_key: StateKey,
        text: String,
        reason: SyncRejectReason,
    ) {
        if !self.rejected_block_texts.contains_key(&text_key)
            && self.rejected_block_texts.len() >= MAX_WATCHED_BLOCK_TEXTS
            && let Some(&oldest_key) = self
                .rejected_block_texts
                .iter()
                .min_by_key(|(_, (op, _))| (op.seq, op.peer.0))
                .map(|(k, _)| k)
        {
            self.rejected_block_texts.remove(&oldest_key);
        }
        self.rejected_block_texts
            .insert(text_key, (block_op, reason));
        if text.is_empty() {
            return;
        }
        self.push_orphaned_text(block_op, text_key, text, reason);
    }

    fn push_orphaned_text(
        &mut self,
        block_op: OpId,
        text_key: StateKey,
        text: String,
        reason: SyncRejectReason,
    ) {
        if let Some(existing) = self
            .orphaned_texts
            .iter_mut()
            .find(|o| o.block_op == block_op && o.text_key == text_key)
        {
            existing.text = text;
            existing.reason = reason;
            return;
        }
        if self.orphaned_texts.len() >= MAX_WATCHED_BLOCK_TEXTS {
            self.orphaned_texts.remove(0);
        }
        self.orphaned_texts.push(OrphanedText {
            block_op,
            text_key,
            text,
            reason,
        });
    }

    /// Explicit notifications for text orphaned when an optimistic block creation was refused.
    #[inline]
    pub fn orphaned_texts(&self) -> &[OrphanedText] {
        &self.orphaned_texts
    }

    /// Drains and returns all pending [`OrphanedText`] notifications.
    pub fn take_orphaned_texts(&mut self) -> Vec<OrphanedText> {
        core::mem::take(&mut self.orphaned_texts)
    }

    /// Returns stored server-signed provenance proofs for remote operations.
    #[inline]
    pub fn op_proof_count(&self) -> usize {
        self.op_proofs.len()
    }

    /// Returns tracked retained bytes across stored provenance proofs and signed record copies.
    #[inline]
    pub fn op_proof_bytes(&self) -> usize {
        self.op_proof_bytes
    }

    /// Mutably accesses stored server provenance proofs (e.g. for adversarial tamper testing).
    #[doc(hidden)]
    pub fn op_proofs_mut(&mut self) -> &mut HashMap<IdSpan, OpProof> {
        &mut self.op_proofs
    }

    /// Checks whether `text_key` belongs to a previously rejected block and records an
    /// [`OrphanedText`] notification if the slot holds non-empty text.
    pub(crate) fn record_orphan_if_rejected(&mut self, text_key: StateKey) {
        let Some(&(block_op, reason)) = self.rejected_block_texts.get(&text_key) else {
            return;
        };
        let Some(text) = self.doc.read_text(text_key).map(|t| t.as_str().to_owned()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.push_orphaned_text(block_op, text_key, text, reason);
    }
}
