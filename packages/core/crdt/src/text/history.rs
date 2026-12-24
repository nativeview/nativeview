//! Undo and redo of the local user's edits, as inverse operations.
//!
//! An inverse is an ordinary operation with new ids, so it merges, is authorized, and is undone
//! like any other. It touches only what the undone edit did: characters typed by others stay, text
//! others deleted stays deleted, and formatting others changed later keeps their value.
//!
//! Restored text returns between its own tombstones, so text others typed into the deleted passage
//! keeps its place and anchors around the passage enclose it again. It gets the formatting it had,
//! or the one others gave the passage in the meantime.

use super::order::RunState;
use super::{
    IdSpan, SavedFormat, TextAnchor, TextChange, TextError, TextInsert, TextOp, TextSeq, id_add,
};
use crate::hlc::{HlcTimestamp, OpId, PeerId};
use crate::records::CrdtValue;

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

/// Deleted characters with everything a tombstone no longer knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredText {
    /// Their ids.
    pub span: IdSpan,
    /// Their text.
    pub text: String,
    /// Their formatting.
    pub formats: Vec<SavedFormat>,
}

/// What it takes to revert one local edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextUndo {
    /// Delete characters that were inserted.
    Remove(Vec<IdSpan>),
    /// Bring back characters that were deleted.
    Restore(Vec<RestoredText>),
    /// Give a range back the formatting it had.
    Reformat {
        /// Kind of formatting.
        kind: u16,
        /// Start of the range.
        start: TextAnchor,
        /// End of the range.
        end: TextAnchor,
        /// First operation to revert. Marks others made later stay.
        since: (HlcTimestamp, OpId),
        /// Values before that operation.
        before: Vec<(IdSpan, Option<CrdtValue>)>,
    },
}

/// One operation produced by [`TextSeq::revert`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextStep {
    /// Operation to send. It is already applied locally.
    pub op: TextOp,
    /// Reverts this step again (redo). `None` for formatting that belongs to restored text.
    pub undo: Option<TextUndo>,
    /// Characters that came back under new ids. Older undo entries must follow them.
    pub moved: Option<(IdSpan, OpId)>,
}

impl TextInsert {
    /// Entry that reverts this insert.
    pub fn undo(&self) -> TextUndo {
        TextUndo::Remove(vec![self.span])
    }
}

impl TextUndo {
    fn follow(&mut self, from: IdSpan, to: OpId) {
        match self {
            Self::Remove(spans) => {
                *spans = spans
                    .drain(..)
                    .flat_map(|span| span.follow(from, to))
                    .collect();
            }
            Self::Reformat {
                start, end, before, ..
            } => {
                for anchor in [start, end] {
                    if from.contains(anchor.id) {
                        anchor.id = id_add(to, (anchor.id.seq - from.id.seq) as u32);
                    }
                }
                *before = before
                    .drain(..)
                    .flat_map(|(span, value)| {
                        span.follow(from, to).map(move |s| (s, value.clone()))
                    })
                    .collect();
            }
            Self::Restore(_) => {}
        }
    }
}

impl IdSpan {
    /// This span after the characters `from` got the ids `to..`: up to three parts.
    fn follow(self, from: Self, to: OpId) -> impl Iterator<Item = Self> {
        let (start, end) = (self.id.seq, self.id.seq + u64::from(self.len));
        let (mut lo, mut hi) = (end, end);
        if self.id.peer == from.id.peer {
            lo = from.id.seq.clamp(start, end);
            hi = (from.id.seq + u64::from(from.len)).clamp(lo, end);
        }
        let part = |id: OpId, a: u64, b: u64| (a < b).then(|| Self::new(id, (b - a) as u32));
        let at = |seq| OpId::new(self.id.peer, seq);
        [
            part(self.id, start, lo),
            // Only read for `lo < hi`, where `lo` lies inside `from`.
            part(id_add(to, lo.saturating_sub(from.id.seq) as u32), lo, hi),
            part(at(hi), hi, end),
        ]
        .into_iter()
        .flatten()
    }
}

/// Takes consecutive operation ids.
pub(super) struct Ids(OpId);

impl Ids {
    pub(super) fn next_peer(&self) -> PeerId {
        self.0.peer
    }

    pub(super) fn take(&mut self, n: u32) -> OpId {
        let id = self.0;
        self.0 = id_add(id, n);
        id
    }
}

impl TextSeq {
    /// Applies the inverse described by `undo`. The produced operations take the ids `first`,
    /// `first + 1`, … in order; `timestamp` must be later than every mark known here.
    ///
    /// The visible effect is appended to `changes`. Returns nothing when the edit no longer has an
    /// effect to revert.
    pub fn revert(
        &mut self,
        undo: &TextUndo,
        first: OpId,
        timestamp: HlcTimestamp,
        changes: &mut Vec<TextChange>,
    ) -> Result<Vec<TextStep>, TextError> {
        IdSpan::new(first, 1).validate()?;
        let mut ids = Ids(first);
        match undo {
            TextUndo::Remove(spans) => {
                let mut visible = Vec::new();
                for span in spans {
                    self.for_each_piece(*span, |piece| {
                        if piece.state == RunState::Visible {
                            visible.push(piece.span);
                        }
                    });
                }
                if visible.is_empty() {
                    return Ok(Vec::new());
                }
                let edit = self.delete_spans(visible, ids.take(1), changes)?;
                Ok(vec![TextStep {
                    op: edit.op,
                    undo: Some(edit.undo),
                    moved: None,
                }])
            }
            TextUndo::Restore(texts) => {
                let mut steps = Vec::new();
                for text in texts {
                    self.restore(text, &mut ids, timestamp, &mut steps, changes)?;
                }
                Ok(steps)
            }
            TextUndo::Reformat {
                kind,
                start,
                end,
                since,
                before,
            } => {
                let range = (*start, *end);
                self.reformat(*kind, range, *since, before, &mut ids, timestamp, changes)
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
            if let Some((k, TextUndo::Remove(last))) = group.last_mut()
                && *k == key
                && let TextUndo::Remove(next) = &undo
                && let ([.., a], [b]) = (last.as_mut_slice(), next.as_slice())
                && a.id.peer == b.id.peer
                && a.id.seq + u64::from(a.len) == b.id.seq
                && let Some(len) = a.len.checked_add(b.len)
            {
                a.len = len;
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

    /// Reverts the latest group that still has an effect. `revert` applies one entry to the text
    /// of its key, normally through [`TextSeq::revert`]. Returns `false` when nothing was left.
    pub fn undo<E>(
        &mut self,
        revert: impl FnMut(&K, &TextUndo) -> Result<Vec<TextStep>, E>,
    ) -> Result<bool, E> {
        Self::shift(&mut self.undo, &mut self.redo, revert)
    }

    /// Reverts the latest undo. See [`Self::undo`].
    pub fn redo<E>(
        &mut self,
        revert: impl FnMut(&K, &TextUndo) -> Result<Vec<TextStep>, E>,
    ) -> Result<bool, E> {
        Self::shift(&mut self.redo, &mut self.undo, revert)
    }

    fn shift<E>(
        from: &mut Vec<Group<K>>,
        to: &mut Vec<Group<K>>,
        mut revert: impl FnMut(&K, &TextUndo) -> Result<Vec<TextStep>, E>,
    ) -> Result<bool, E> {
        while let Some(mut group) = from.pop() {
            let mut inverse: Group<K> = Vec::new();
            let mut acted = false;
            while let Some((key, entry)) = group.pop() {
                for step in revert(&key, &entry)? {
                    acted = true;
                    if let Some((old, new)) = step.moved {
                        let stacks = from.iter_mut().chain(to.iter_mut());
                        for (k, entry) in stacks.flatten().chain(&mut group).chain(&mut inverse) {
                            if *k == key {
                                entry.follow(old, new);
                            }
                        }
                    }
                    if let Some(undo) = step.undo {
                        inverse.push((key.clone(), undo));
                    }
                }
            }
            if !inverse.is_empty() {
                to.push(inverse);
            }
            if acted {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
