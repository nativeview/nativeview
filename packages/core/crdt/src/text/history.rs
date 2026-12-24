//! Undo and redo of the local user's edits, as operations.
//!
//! Undoing a delete or a mark takes the operation back ([`TextOp::TakeBack`]); undoing an insert
//! deletes what was inserted, and redoing it takes that delete back. Nothing is inserted a second
//! time, so an undo touches only what the undone edit did: text others deleted stays deleted, what
//! others typed or formatted in the meantime stays where it was put, and two people who undo the
//! same delete get the text once.

use super::op::push_span;
use super::order::RunBody;
use super::{IdSpan, TextChange, TextError, TextInsert, TextOp, TextReference, TextSeq};
use crate::history::{History, Undoable};
use crate::hlc::OpId;
use crate::ranges::{IdSet, OpIdShift};

/// A local edit: what to send, and what reverts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// Operation to send. It is already applied locally.
    pub op: TextOp,
    /// Reverts the edit through [`TextSeq::revert`].
    pub undo: TextUndo,
}

/// What it takes to revert one local edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextUndo {
    /// Delete characters that were inserted.
    Remove(Vec<IdSpan>),
    /// Take deletes and marks back (`taken`), or let them count again.
    TakeBack {
        /// The operations.
        targets: Vec<IdSpan>,
        /// The characters the deletes removed.
        chars: Vec<IdSpan>,
        /// Whether to take back or to redo.
        taken: bool,
    },
}

impl TextInsert {
    /// Entry that reverts this insert.
    pub fn undo(&self) -> TextUndo {
        TextUndo::Remove(vec![self.span])
    }
}

impl Undoable for TextUndo {
    fn try_append(&mut self, next: &Self) -> bool {
        match (self, next) {
            (Self::Remove(spans), Self::Remove(more)) => {
                more.iter().for_each(|&span| push_span(spans, span));
                true
            }
            (
                Self::TakeBack {
                    targets,
                    chars,
                    taken,
                },
                Self::TakeBack {
                    targets: more_targets,
                    chars: more_chars,
                    taken: also,
                },
            ) if taken == also => {
                more_targets.iter().for_each(|&t| push_span(targets, t));
                // The same character can be deleted twice when it returned in between.
                let known: IdSet = chars.iter().collect();
                for span in more_chars {
                    for part in known.outside(*span) {
                        push_span(chars, part);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn renumber(&mut self, shift: &OpIdShift) {
        match self {
            Self::Remove(spans) => shift.spans(spans),
            Self::TakeBack { targets, chars, .. } => {
                shift.spans(targets);
                shift.spans(chars);
            }
        }
    }

    fn forget(&mut self, ids: IdSpan) -> bool {
        let ids: IdSet = [ids].iter().collect();
        let spans = match self {
            Self::Remove(spans) => spans,
            Self::TakeBack { targets, .. } => targets,
        };
        *spans = spans.iter().flat_map(|&span| ids.outside(span)).collect();
        !spans.is_empty()
    }
}

impl TextSeq {
    /// Applies the inverse described by `undo` as the operation `op`.
    ///
    /// The visible effect is appended to `changes`. `None` when nothing is left to revert, because
    /// the edit was refused.
    pub fn revert(
        &mut self,
        undo: &TextUndo,
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextEdit>, TextError> {
        IdSpan::new(op, 1).validate()?;
        match undo {
            TextUndo::Remove(spans) => self.delete_known(spans, op, changes),
            TextUndo::TakeBack {
                targets,
                chars,
                taken,
            } => {
                if !taken && self.is_kept_by_others(op.peer, targets, chars) {
                    // Withdrawing the own statement would not hide the text, so delete it anew.
                    return self.delete_known(chars, op, changes);
                }
                let known = targets
                    .iter()
                    .flat_map(|&t| self.known_parts(TextReference::Ops(t)))
                    .collect();
                self.take_back(known, chars.clone(), *taken, op, changes)
            }
        }
    }

    /// Deletes `spans`, also what someone else has deleted: if that returns, it stays deleted.
    fn delete_known(
        &mut self,
        spans: &[IdSpan],
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextEdit>, TextError> {
        let mut known = Vec::new();
        for span in spans {
            self.for_each_piece(*span, |piece| {
                if piece.state.body != RunBody::Refused {
                    push_span(&mut known, piece.span);
                }
            });
        }
        if known.is_empty() {
            return Ok(None);
        }
        self.delete_spans(known, op, changes).map(Some)
    }
}

impl TextEdit {
    /// This edit of the text `key`, for [`TextHistory::record`].
    pub fn entry<K>(&self, key: K) -> ((K, TextUndo), IdSpan) {
        ((key, self.undo.clone()), self.op.op_ids())
    }
}

impl<K: PartialEq> Undoable for (K, TextUndo) {
    fn try_append(&mut self, next: &Self) -> bool {
        self.0 == next.0 && self.1.try_append(&next.1)
    }

    fn forget(&mut self, ids: IdSpan) -> bool {
        self.1.forget(ids)
    }

    fn renumber(&mut self, shift: &OpIdShift) {
        self.1.renumber(shift);
    }
}

/// Undo and redo over any number of texts, each addressed by a key `K`. `revert` normally ends in
/// [`TextSeq::revert`].
pub type TextHistory<K = ()> = History<(K, TextUndo)>;
