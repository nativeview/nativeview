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
use crate::hlc::OpId;
use crate::ranges::{IdSet, OpIdShift};

/// Undo groups kept by a [`TextHistory`].
const MAX_GROUPS: usize = 1_000;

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

impl TextUndo {
    /// Joins `next`, a later edit that is always undone together with this one. Returns `false`
    /// and changes nothing when both are of different kinds.
    pub fn try_append(&mut self, next: &Self) -> bool {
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

    /// Drops everything about the refused operations `ids`. Returns `false` when nothing is left to
    /// undo.
    pub fn forget(&mut self, ids: IdSpan) -> bool {
        self.forget_all(&[ids].iter().collect())
    }

    /// Follows operations that got other ids before anyone else saw them.
    pub fn renumber(&mut self, shift: &OpIdShift) {
        match self {
            Self::Remove(spans) => shift.spans(spans),
            Self::TakeBack { targets, chars, .. } => {
                shift.spans(targets);
                shift.spans(chars);
            }
        }
    }

    fn forget_all(&mut self, ids: &IdSet) -> bool {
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
            TextUndo::Remove(spans) => {
                // Also what someone else has deleted: if that returns, this insert is still undone.
                let mut inserted = Vec::new();
                for span in spans {
                    self.for_each_piece(*span, |piece| {
                        if piece.state.body != RunBody::Refused {
                            push_span(&mut inserted, piece.span);
                        }
                    });
                }
                if inserted.is_empty() {
                    return Ok(None);
                }
                self.delete_spans(inserted, op, changes).map(Some)
            }
            TextUndo::TakeBack {
                targets,
                chars,
                taken,
            } => {
                let known = targets
                    .iter()
                    .flat_map(|&t| self.known_parts(TextReference::Ops(t)))
                    .collect();
                self.take_back(known, chars.clone(), *taken, op, changes)
            }
        }
    }
}

type Group<K> = Vec<(K, TextUndo)>;

/// Undo and redo stacks over any number of texts, each addressed by a key `K`.
#[derive(Debug, Clone)]
pub struct TextHistory<K = ()> {
    undo: Vec<Group<K>>,
    redo: Vec<Group<K>>,
}

impl<K> Default for TextHistory<K> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl<K: Clone + PartialEq> TextHistory<K> {
    /// Creates an empty history.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a local edit. With `join`, one undo reverts it together with the previous edit.
    pub fn record(&mut self, key: K, undo: TextUndo, join: bool) {
        self.redo.clear();
        if let (true, Some(group)) = (join, self.undo.last_mut()) {
            // Typing on: keep one entry per run instead of one per keystroke.
            if let Some((k, last)) = group.last_mut()
                && *k == key
                && last.try_append(&undo)
            {
                return;
            }
            group.push((key, undo));
            return;
        }
        if self.undo.len() == MAX_GROUPS {
            self.undo.remove(0);
        }
        self.undo.push(vec![(key, undo)]);
    }

    /// Returns `true` when there is something to undo.
    #[inline]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Returns `true` when there is something to redo.
    #[inline]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Drops the operations `ids` of the text `key`: the room refused them, so there is nothing to
    /// undo.
    pub fn forget(&mut self, key: &K, ids: IdSpan) {
        let ids: IdSet = [ids].iter().collect();
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain_mut(|group| {
                group.retain_mut(|(k, entry)| k != key || entry.forget_all(&ids));
                !group.is_empty()
            });
        }
    }

    /// Follows operations that got other ids before anyone else saw them.
    pub fn renumber(&mut self, shift: &OpIdShift) {
        for (_, entry) in self.undo.iter_mut().chain(&mut self.redo).flatten() {
            entry.renumber(shift);
        }
    }

    /// Reverts the latest group. `revert` applies one entry to the text of its key, normally
    /// through [`TextSeq::revert`].
    ///
    /// One call is one step, also when nothing visible comes of it (someone else may have deleted
    /// the text as well): going on to an older edit would undo something the user did not mean.
    /// Returns `false` when there was nothing to undo.
    pub fn undo<E>(
        &mut self,
        revert: impl FnMut(&K, &TextUndo) -> Result<Option<TextEdit>, E>,
    ) -> Result<bool, E> {
        Self::shift(&mut self.undo, &mut self.redo, revert)
    }

    /// Reverts the latest undo. See [`Self::undo`].
    pub fn redo<E>(
        &mut self,
        revert: impl FnMut(&K, &TextUndo) -> Result<Option<TextEdit>, E>,
    ) -> Result<bool, E> {
        Self::shift(&mut self.redo, &mut self.undo, revert)
    }

    fn shift<E>(
        from: &mut Vec<Group<K>>,
        to: &mut Vec<Group<K>>,
        mut revert: impl FnMut(&K, &TextUndo) -> Result<Option<TextEdit>, E>,
    ) -> Result<bool, E> {
        let Some(group) = from.pop() else {
            return Ok(false);
        };
        let mut inverse: Group<K> = Vec::with_capacity(group.len());
        for (key, entry) in group.into_iter().rev() {
            if let Some(edit) = revert(&key, &entry)? {
                inverse.push((key, edit.undo));
            }
        }
        if !inverse.is_empty() {
            to.push(inverse);
        }
        Ok(true)
    }
}
