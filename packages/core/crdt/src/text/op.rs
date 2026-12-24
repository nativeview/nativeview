//! Operations of a [`super::TextSeq`] as they travel between replicas.

use nativeview_codec::NvCodec;

use super::anchor::{AnchorBias, TextAnchor};
use super::votes::Votes;
use super::{TextError, id_add};
use crate::hlc::{HlcTimestamp, OpId};
use crate::ranges::OpIdShift;
use crate::records::CrdtValue;

/// Side on which a run hangs below its Fugue parent character.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
pub enum TextSide {
    /// In front of the parent.
    Left = 0,
    /// Behind the parent.
    Right = 1,
}

/// `len` consecutive ids of one peer, starting at `id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IdSpan {
    /// First id.
    pub id: OpId,
    /// Number of ids (`>= 1`).
    pub len: u32,
}

impl IdSpan {
    /// Creates a span.
    #[inline]
    pub const fn new(id: OpId, len: u32) -> Self {
        Self { id, len }
    }

    /// Last id.
    #[inline]
    pub const fn last(&self) -> OpId {
        OpId::new(self.id.peer, self.id.seq + self.len as u64 - 1)
    }

    /// Returns `true` when `id` lies inside this span.
    #[inline]
    pub const fn contains(&self, id: OpId) -> bool {
        self.id.peer.0 == id.peer.0
            && id.seq >= self.id.seq
            && id.seq - self.id.seq < self.len as u64
    }

    pub(crate) fn validate(&self) -> Result<(), TextError> {
        if self.id.seq == 0
            || self.len == 0
            || self.id.seq.checked_add(u64::from(self.len)).is_none()
        {
            return Err(TextError::InvalidOp("text id span is empty or overflows"));
        }
        Ok(())
    }
}

/// Characters carried by [`TextOp::Insert`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextBody {
    /// Text; every `char` takes one id.
    Text(String),
    /// Characters their author deleted again before anyone else saw them. Only the ids travel; the
    /// text follows in a [`TextOp::TakeBack`] if the author wants it back.
    Withheld(u32),
    /// Characters whose insert was refused. Their ids are kept because accepted operations refer
    /// to them.
    Refused(u32),
}

impl TextBody {
    /// Number of ids this body takes, or `None` when it exceeds `u32`.
    pub fn char_len(&self) -> Option<u32> {
        match self {
            Self::Text(text) => u32::try_from(text.chars().count()).ok(),
            Self::Withheld(len) | Self::Refused(len) => Some(*len),
        }
    }
}

/// How a [`TextOp::Delete`] maps operation ids to deleted characters.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
pub enum DeleteSteps {
    /// One operation deletes all spans.
    Once = 0,
    /// One operation per character, first to last (Delete key held down).
    Forward = 1,
    /// One operation per character, last to first (Backspace held down).
    Backward = 2,
}

/// One operation (or a run of consecutive operations) on a [`super::TextSeq`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextOp {
    /// Inserts characters. Character `i` has the id `id + i`; the first one hangs below `parent`,
    /// every further one is the right child of its predecessor.
    Insert {
        /// Id of the first character.
        id: OpId,
        /// Fugue parent (`None` = start of the text, always with [`TextSide::Right`]).
        parent: Option<OpId>,
        /// Side below `parent`.
        side: TextSide,
        /// The characters.
        body: TextBody,
    },
    /// Deletes characters by id.
    Delete {
        /// First operation id.
        op: OpId,
        /// Mapping of operation ids to characters. Anything but [`DeleteSteps::Once`] has exactly
        /// one span.
        steps: DeleteSteps,
        /// Deleted characters.
        spans: Vec<IdSpan>,
    },
    /// Sets or clears one kind of formatting on a range.
    Mark {
        /// Operation id.
        op: OpId,
        /// Orders concurrent marks of the same kind; the later one wins.
        timestamp: HlcTimestamp,
        /// Application-defined kind (bold, link, comment, …).
        kind: u16,
        /// Value, or `None` to clear the kind.
        value: Option<CrdtValue>,
        /// Start of the range.
        start: TextAnchor,
        /// End of the range.
        end: TextAnchor,
    },
    /// Takes earlier deletes and marks back, or lets them count again. Undo, redo, and bringing
    /// back what someone else deleted are all this operation.
    ///
    /// Everyone has one say per operation, the latest one counts, and an operation that somebody
    /// has taken back has no effect. Characters therefore return as what they were: same ids, same
    /// author, same place, with every anchor and mark on them.
    TakeBack {
        /// Operation id.
        op: OpId,
        /// `true` takes the targets back, `false` withdraws an earlier statement of this author.
        taken: bool,
        /// Ids of delete and mark operations.
        targets: Vec<IdSpan>,
        /// Characters this is about, for deletes. What a target deleted besides stays deleted.
        chars: Vec<IdSpan>,
        /// Text of returning characters that were sent as [`TextBody::Withheld`].
        fill: Vec<TextFill>,
    },
}

/// Text of characters whose insert was sent without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFill {
    /// The characters.
    pub span: IdSpan,
    /// Their text.
    pub text: String,
}

/// What one id in an operation refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextReference {
    /// Characters.
    Chars(IdSpan),
    /// Delete or mark operations.
    Ops(IdSpan),
}

impl TextReference {
    /// The ids.
    #[inline]
    pub const fn ids(self) -> IdSpan {
        match self {
            Self::Chars(span) | Self::Ops(span) => span,
        }
    }
}

impl TextOp {
    /// Ids this operation takes from its author's sequence.
    pub fn op_ids(&self) -> IdSpan {
        match self {
            Self::Insert { id, body, .. } => IdSpan::new(*id, body.char_len().unwrap_or(u32::MAX)),
            Self::Delete { op, steps, spans } => match (steps, spans.as_slice()) {
                (DeleteSteps::Once, _) | (_, []) => IdSpan::new(*op, 1),
                (_, [span, ..]) => IdSpan::new(*op, span.len),
            },
            Self::Mark { op, .. } | Self::TakeBack { op, .. } => IdSpan::new(*op, 1),
        }
    }

    /// The part of this operation that takes the ids `skip..skip + take` of [`Self::op_ids`].
    ///
    /// `skip` must be smaller than their number.
    pub fn slice(&self, skip: u32, take: u32) -> Self {
        match self {
            Self::Insert {
                id,
                parent,
                side,
                body,
            } => {
                let (parent, side) = match skip {
                    0 => (*parent, *side),
                    _ => (Some(id_add(*id, skip - 1)), TextSide::Right),
                };
                let cut = |len: u32| len.saturating_sub(skip).min(take);
                Self::Insert {
                    id: id_add(*id, skip),
                    parent,
                    side,
                    body: match body {
                        TextBody::Text(text) => TextBody::Text(
                            text.chars()
                                .skip(skip as usize)
                                .take(take as usize)
                                .collect(),
                        ),
                        TextBody::Withheld(len) => TextBody::Withheld(cut(*len)),
                        TextBody::Refused(len) => TextBody::Refused(cut(*len)),
                    },
                }
            }
            Self::Delete { op, steps, spans } => {
                let entry = DeleteEntry::new(*steps, spans.clone()).slice(skip, take);
                Self::Delete {
                    op: id_add(*op, skip),
                    steps: entry.steps,
                    spans: entry.spans,
                }
            }
            Self::Mark { .. } | Self::TakeBack { .. } => self.clone(),
        }
    }

    /// Joins `next` into this operation when it directly continues it: more characters typed at
    /// the end, or another step of a held-down delete key. Returns `false` and changes nothing
    /// otherwise.
    pub fn try_append(&mut self, next: &Self) -> bool {
        let ids = self.op_ids();
        let more = next.op_ids();
        if more.id.peer != ids.id.peer
            || more.id.seq != ids.id.seq + u64::from(ids.len)
            || ids.len.checked_add(more.len).is_none()
        {
            return false;
        }
        match (self, next) {
            (
                Self::Insert {
                    body: TextBody::Text(text),
                    ..
                },
                Self::Insert {
                    parent: Some(parent),
                    side: TextSide::Right,
                    body: TextBody::Text(tail),
                    ..
                },
            ) if *parent == ids.last() => {
                text.push_str(tail);
                true
            }
            (
                Self::Delete { steps, spans, .. },
                Self::Delete {
                    steps: next_steps,
                    spans: next_spans,
                    ..
                },
            ) => {
                let mut entry = DeleteEntry::new(*steps, core::mem::take(spans));
                let joined = entry.try_append(&DeleteEntry::new(*next_steps, next_spans.clone()));
                *steps = entry.steps;
                *spans = entry.spans;
                joined
            }
            _ => false,
        }
    }

    /// Moves every id in this operation, for renumbering operations nobody else has seen.
    pub fn renumber(&mut self, shift: &OpIdShift) {
        match self {
            Self::Insert { id, parent, .. } => {
                shift.id(id);
                parent.iter_mut().for_each(|id| shift.id(id));
            }
            Self::Delete { op, spans, .. } => {
                shift.id(op);
                shift.spans(spans);
            }
            Self::Mark { op, start, end, .. } => {
                for id in [op, &mut start.id, &mut end.id] {
                    shift.id(id);
                }
            }
            Self::TakeBack {
                op,
                targets,
                chars,
                fill,
                ..
            } => {
                shift.id(op);
                shift.spans(targets);
                shift.spans(chars);
                fill.iter_mut().for_each(|f| shift.id(&mut f.span.id));
            }
        }
    }

    /// Every id this operation refers to but does not create. It waits for the characters among
    /// them; a statement about a delete that has not arrived counts once it does.
    pub fn references(&self) -> impl Iterator<Item = TextReference> + '_ {
        let (single, chars, ops, fill): ([Option<OpId>; 2], &[IdSpan], &[IdSpan], &[TextFill]) =
            match self {
                Self::Insert { parent, .. } => ([*parent, None], &[], &[], &[]),
                Self::Delete { spans, .. } => ([None, None], spans, &[], &[]),
                Self::Mark { start, end, .. } => (
                    [start, end].map(|a| (!a.is_edge()).then_some(a.id)),
                    &[],
                    &[],
                    &[],
                ),
                Self::TakeBack { targets, fill, .. } => ([None, None], &[], targets, fill),
            };
        let single = single.into_iter().flatten();
        single
            .map(|id| TextReference::Chars(IdSpan::new(id, 1)))
            .chain(ops.iter().map(|&span| TextReference::Ops(span)))
            .chain(chars.iter().map(|&span| TextReference::Chars(span)))
            .chain(fill.iter().map(|f| TextReference::Chars(f.span)))
    }

    /// Checks everything that does not depend on the state of a replica.
    pub fn validate(&self) -> Result<(), TextError> {
        match self {
            Self::Insert {
                id,
                parent,
                side,
                body,
            } => {
                let len = body.char_len().ok_or(TextError::TooLong)?;
                let span = IdSpan::new(*id, len);
                span.validate()?;
                match parent {
                    None if *side == TextSide::Left => {
                        Err(TextError::InvalidOp("the document root has no left side"))
                    }
                    Some(p) if p.seq == 0 || span.contains(*p) => {
                        Err(TextError::InvalidOp("insert has an impossible parent"))
                    }
                    _ => Ok(()),
                }
            }
            Self::Delete { steps, spans, .. } => {
                if spans.is_empty() || (*steps != DeleteSteps::Once && spans.len() != 1) {
                    return Err(TextError::InvalidOp("delete has the wrong number of spans"));
                }
                let ids = self.op_ids();
                ids.validate()?;
                validate_spans(ids, spans)
            }
            Self::Mark { op, start, end, .. } => {
                IdSpan::new(*op, 1).validate()?;
                if (start.id.seq == 0 && !start.is_edge()) || (end.id.seq == 0 && !end.is_edge()) {
                    return Err(TextError::InvalidOp("mark anchor has sequence number 0"));
                }
                Ok(())
            }
            Self::TakeBack {
                op,
                taken,
                targets,
                chars,
                fill,
            } => {
                let ids = IdSpan::new(*op, 1);
                ids.validate()?;
                validate_spans(ids, targets)?;
                validate_spans(ids, chars)?;
                for TextFill { span, text } in fill {
                    span.validate()?;
                    // Nobody may put words into someone else's mouth.
                    if !taken
                        || span.id.peer != op.peer
                        || text.chars().count() != span.len as usize
                    {
                        return Err(TextError::InvalidOp("returning text is not the author's"));
                    }
                }
                Ok(())
            }
        }
    }
}

/// Checks a list of ids: each one once, and none that the operation creates itself.
fn validate_spans(own: IdSpan, spans: &[IdSpan]) -> Result<(), TextError> {
    spans.iter().try_for_each(IdSpan::validate)?;
    let mut sorted: Vec<&IdSpan> = spans.iter().chain([&own]).collect();
    sorted.sort_unstable_by_key(|s| (s.id.peer.0, s.id.seq));
    let apart = |w: &[&IdSpan]| w[0].id.peer != w[1].id.peer || w[0].last().seq < w[1].id.seq;
    if sorted.windows(2).all(apart) {
        Ok(())
    } else {
        Err(TextError::InvalidOp("an id is listed twice"))
    }
}

/// Adds `span` to a list, joining it with the last entry when both are neighbours.
pub(super) fn push_span(spans: &mut Vec<IdSpan>, span: IdSpan) {
    if let Some(last) = spans.last_mut()
        && last.id.peer == span.id.peer
        && let Some(len) = last.len.checked_add(span.len)
    {
        if last.id.seq + u64::from(last.len) == span.id.seq {
            last.len = len;
            return;
        }
        if span.id.seq + u64::from(span.len) == last.id.seq {
            *last = IdSpan::new(span.id, len);
            return;
        }
    }
    spans.push(span);
}

/// Structural position of a local insert. `Copy`, so typing allocates nothing until the caller
/// decides to build the [`TextOp`] it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextInsert {
    /// Ids of the inserted characters.
    pub span: IdSpan,
    /// Fugue parent of the first character.
    pub parent: Option<OpId>,
    /// Side below `parent`.
    pub side: TextSide,
}

impl TextInsert {
    /// Builds the operation for the inserted `text`.
    pub fn into_op(self, text: impl Into<String>) -> TextOp {
        TextOp::Insert {
            id: self.span.id,
            parent: self.parent,
            side: self.side,
            body: TextBody::Text(text.into()),
        }
    }
}

/// Visible effect of an operation, in UTF-8 bytes of the text at the time it was applied.
///
/// Applying the splices of a list in order turns the old text into the new one, so an editor can
/// move carets instead of comparing whole strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextChange {
    /// `removed` bytes at `at` were replaced by `inserted` bytes.
    Splice {
        /// Byte offset of the change.
        at: usize,
        /// Bytes removed at `at`.
        removed: usize,
        /// Bytes inserted at `at` afterwards.
        inserted: usize,
    },
    /// Formatting between `start` and `end` may have changed.
    Format {
        /// Start byte offset.
        start: usize,
        /// End byte offset.
        end: usize,
    },
}

impl TextChange {
    /// Moves an offset of the text before this change to the text after it, for a caret or
    /// selection an editor keeps itself. `bias` decides where it goes when text is inserted
    /// exactly there; inside removed text it moves to the place of the change.
    pub fn map_offset(&self, offset: usize, bias: AnchorBias) -> usize {
        match *self {
            Self::Splice {
                at,
                removed,
                inserted,
            } => {
                if offset < at || (offset == at && bias == AnchorBias::Left) {
                    offset
                } else if offset >= at + removed {
                    offset - removed + inserted
                } else {
                    at
                }
            }
            Self::Format { .. } => offset,
        }
    }
}

/// Appends a splice, joining it with the previous one when both describe one replacement.
pub(super) fn push_splice(out: &mut Vec<TextChange>, at: usize, removed: usize, inserted: usize) {
    if removed == 0 && inserted == 0 {
        return;
    }
    if let Some(TextChange::Splice {
        at: last_at,
        removed: last_removed,
        inserted: last_inserted,
    }) = out.last_mut()
    {
        if removed == 0 && at == *last_at + *last_inserted {
            *last_inserted += inserted;
            return;
        }
        if *last_inserted == 0 && (at == *last_at || at + removed == *last_at) {
            *last_at = at;
            *last_removed += removed;
            *last_inserted = inserted;
            return;
        }
    }
    out.push(TextChange::Splice {
        at,
        removed,
        inserted,
    });
}

/// Log entry for the deletes of one peer: consecutive single-character deletes share an entry.
#[derive(Debug, Clone)]
pub(super) struct DeleteEntry {
    pub(super) steps: DeleteSteps,
    pub(super) spans: Vec<IdSpan>,
    /// Who has taken it back, by deleted character: within one entry, a character belongs to one
    /// operation.
    pub(super) votes: Votes,
}

impl DeleteEntry {
    pub(super) fn new(steps: DeleteSteps, spans: Vec<IdSpan>) -> Self {
        Self {
            steps,
            spans,
            votes: Votes::default(),
        }
    }

    pub(super) fn ops(&self) -> u32 {
        match self.steps {
            DeleteSteps::Once => 1,
            DeleteSteps::Forward | DeleteSteps::Backward => self.spans.first().map_or(1, |s| s.len),
        }
    }

    /// Characters deleted by the operations `skip..skip + take`.
    pub(super) fn chars_of(&self, skip: u32, take: u32) -> Vec<IdSpan> {
        match (self.steps, self.spans.as_slice()) {
            (DeleteSteps::Forward | DeleteSteps::Backward, [span]) => {
                let len = (span.len - skip).min(take);
                let first = match self.steps {
                    DeleteSteps::Backward => span.len - skip - len,
                    _ => skip,
                };
                vec![IdSpan::new(id_add(span.id, first), len)]
            }
            _ => self.spans.clone(),
        }
    }

    /// Entry without its first `skip` operations and at most `take` of the rest.
    pub(super) fn slice(&self, skip: u32, take: u32) -> Self {
        let spans = self.chars_of(skip, take);
        Self {
            steps: self.steps,
            votes: self.votes.part(&spans),
            spans,
        }
    }

    /// Appends the entry `next`, whose operations directly follow, when both form one key-repeat.
    pub(super) fn try_append(&mut self, next: &Self) -> bool {
        let ([a], [b]) = (self.spans.as_mut_slice(), next.spans.as_slice()) else {
            return false;
        };
        let single = |steps, len| steps == DeleteSteps::Once && len == 1;
        let runs = |e: DeleteSteps, len, want| e == want || single(e, len);
        if a.id.peer != b.id.peer || a.len.checked_add(b.len).is_none() {
            return false;
        }
        if runs(self.steps, a.len, DeleteSteps::Forward)
            && runs(next.steps, b.len, DeleteSteps::Forward)
            && a.id.seq + u64::from(a.len) == b.id.seq
        {
            self.steps = DeleteSteps::Forward;
        } else if runs(self.steps, a.len, DeleteSteps::Backward)
            && runs(next.steps, b.len, DeleteSteps::Backward)
            && b.id.seq + u64::from(b.len) == a.id.seq
        {
            self.steps = DeleteSteps::Backward;
            a.id = b.id;
        } else {
            return false;
        }
        a.len += b.len;
        self.votes.append(&next.votes);
        true
    }
}
