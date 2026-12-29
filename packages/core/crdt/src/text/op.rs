//! Operations of a [`super::TextSeq`] as they travel between replicas.

use nativeview_codec::NvCodec;

use super::anchor::{AnchorBias, TextAnchor};
use super::switch::DeleteEntry;
use super::{TextError, id_add};
use crate::hlc::{HlcTimestamp, OpId, PeerId};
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

    /// Validates that this span is non-empty, has `seq > 0`, and does not overflow.
    pub fn validate(&self) -> Result<(), TextError> {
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
    /// text follows in a [`TextOp::Fill`] if the author wants it back.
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
    /// Text of own characters that were sent as [`TextBody::Withheld`], because their author wants
    /// them back after all.
    Fill {
        /// Operation id.
        op: OpId,
        /// The text. Empty when it is deleted again: then there is nothing to tell.
        parts: Vec<TextFill>,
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

impl TextOp {
    /// Ids this operation takes from its author's sequence.
    pub fn op_ids(&self) -> IdSpan {
        match self {
            Self::Insert { id, body, .. } => IdSpan::new(*id, body.char_len().unwrap_or(u32::MAX)),
            Self::Delete { op, steps, spans } => match (steps, spans.as_slice()) {
                (DeleteSteps::Once, _) | (_, []) => IdSpan::new(*op, 1),
                (_, [span, ..]) => IdSpan::new(*op, span.len),
            },
            Self::Mark { op, .. } | Self::Fill { op, .. } => IdSpan::new(*op, 1),
        }
    }

    /// Bytes held by its text, values, and lists.
    pub fn heap_bytes(&self) -> usize {
        let spans = |spans: &[IdSpan]| core::mem::size_of_val(spans);
        match self {
            Self::Insert { body, .. } => match body {
                TextBody::Text(text) => text.len(),
                _ => 0,
            },
            Self::Delete { spans: chars, .. } => spans(chars),
            Self::Mark { value, .. } => value.as_ref().map_or(0, CrdtValue::heap_bytes),
            Self::Fill { parts, .. } => parts.iter().map(|f| f.text.len()).sum(),
        }
    }

    /// The part of this operation that takes the ids `skip..skip + take` of [`Self::op_ids`].
    ///
    /// `skip` must be smaller than their number.
    #[doc(hidden)]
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
            Self::Mark { .. } | Self::Fill { .. } => self.clone(),
        }
    }

    /// Joins `next` into this operation when it directly continues it: more characters typed at
    /// the end, or another step of a held-down delete key. Returns `false` and changes nothing
    /// otherwise.
    #[doc(hidden)]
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
                Self::Insert {
                    body: TextBody::Refused(len),
                    ..
                },
                Self::Insert {
                    parent: Some(parent),
                    side: TextSide::Right,
                    body: TextBody::Refused(tail),
                    ..
                },
            ) if *parent == ids.last() => {
                *len += tail;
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

    /// Text this operation brings into the document, whatever form it takes. A rule about what
    /// may be written asks for this instead of looking at inserts: text of characters that were
    /// sent without it arrives in a [`Self::Fill`].
    pub fn added_text(&self) -> impl Iterator<Item = &str> {
        let (insert, fill): (Option<&str>, &[TextFill]) = match self {
            Self::Insert {
                body: TextBody::Text(text),
                ..
            } => (Some(text), &[]),
            Self::Fill { parts, .. } => (None, parts),
            _ => (None, &[]),
        };
        let texts = insert.into_iter().chain(fill.iter().map(|f| &*f.text));
        texts.filter(|text| !text.is_empty())
    }

    /// Whether this operation can make text disappear. So can a statement about one
    /// ([`crate::Say`]).
    pub fn hides_text(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }

    /// Whether this operation changes something other people wrote. Formatting always may, because a
    /// range names only its ends.
    ///
    /// `is_same_person` tells whether another peer is the author as well, on a second device or in
    /// an earlier session. Without it, their own text would count as somebody else's there.
    pub fn concerns_others(&self, is_same_person: impl Fn(PeerId) -> bool) -> bool {
        let author = self.op_ids().id.peer;
        let is_other = |span: &IdSpan| span.id.peer != author && !is_same_person(span.id.peer);
        match self {
            Self::Insert { .. } | Self::Fill { .. } => false,
            Self::Delete { spans, .. } => spans.iter().any(is_other),
            Self::Mark { .. } => true,
        }
    }

    /// Every character this operation refers to but does not create. It waits for those that are
    /// missing.
    pub fn references(&self) -> impl Iterator<Item = IdSpan> + '_ {
        let mut single: [Option<OpId>; 2] = [None, None];
        let (mut spans, mut fill): (&[IdSpan], &[TextFill]) = (&[], &[]);
        match self {
            Self::Insert { parent, .. } => single[0] = *parent,
            Self::Delete { spans: chars, .. } => spans = chars,
            Self::Mark { start, end, .. } => {
                single = [start, end].map(|a| (!a.is_edge()).then_some(a.id));
            }
            Self::Fill { parts, .. } => fill = parts,
        }
        let single = single.into_iter().flatten();
        single
            .map(|id| IdSpan::new(id, 1))
            .chain(spans.iter().copied())
            .chain(fill.iter().map(|f| f.span))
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
            Self::Fill { op, parts } => {
                let ids = IdSpan::new(*op, 1);
                ids.validate()?;
                let spans: Vec<IdSpan> = parts.iter().map(|part| part.span).collect();
                validate_spans(ids, &spans)?;
                // Nobody may put words into someone else's mouth.
                let is_own = |part: &TextFill| {
                    part.span.id.peer == op.peer
                        && part.text.chars().count() == part.span.len as usize
                };
                if parts.iter().all(is_own) {
                    Ok(())
                } else {
                    Err(TextError::InvalidOp("returning text is not the author's"))
                }
            }
        }
    }
}

/// Checks a list of ids: each one once, and none that the operation creates itself.
pub(crate) fn validate_spans(own: IdSpan, spans: &[IdSpan]) -> Result<(), TextError> {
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
pub(crate) fn push_span(spans: &mut Vec<IdSpan>, span: IdSpan) {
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
