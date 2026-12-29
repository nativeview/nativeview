//! Stable positions ([`TextAnchor`]).

use nativeview_codec::NvCodec;

use super::order::RunBody;
use super::{IdSpan, TextError, TextSeq, id_add};
use crate::hlc::OpId;

/// Edge of a character an anchor sticks to.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
pub enum AnchorSide {
    /// In front of the character.
    Before = 0,
    /// Behind the character.
    After = 1,
}

/// Position tied to a character id. It stays valid on every replica and in every later version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub struct TextAnchor {
    /// Character the anchor sticks to ([`OpId::ZERO`] = edge of the whole text).
    pub id: OpId,
    /// Edge of that character.
    pub side: AnchorSide,
}

impl TextAnchor {
    /// Start of the text, in front of everything ever inserted there.
    pub const START: Self = Self::before(OpId::ZERO);
    /// End of the text, behind everything ever appended.
    pub const END: Self = Self::after(OpId::ZERO);

    /// Anchor in front of `id`.
    #[inline]
    pub const fn before(id: OpId) -> Self {
        Self {
            id,
            side: AnchorSide::Before,
        }
    }

    /// Anchor behind `id`.
    #[inline]
    pub const fn after(id: OpId) -> Self {
        Self {
            id,
            side: AnchorSide::After,
        }
    }

    /// Returns `true` for [`Self::START`] and [`Self::END`].
    #[inline]
    pub const fn is_edge(&self) -> bool {
        self.id.seq == 0 && self.id.peer.0 == 0
    }
}

/// Neighbour an anchor follows when text is inserted exactly at its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnchorBias {
    /// Stay with the character on the left; text inserted here ends up behind the anchor.
    Left,
    /// Stay with the character on the right; text inserted here ends up in front of the anchor.
    Right,
}

/// Current place of a [`TextAnchor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchorPosition {
    /// UTF-8 byte offset.
    pub offset: usize,
    /// `true` when the character the anchor sticks to was deleted; `offset` is then the place
    /// where it used to be.
    pub gone: bool,
}

/// Place of a character in the document order. Comparable until the text changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition((u32, u32), u32);

impl TextPosition {
    /// Past the end of every character in the text.
    pub const END: Self = Self((u32::MAX, u32::MAX), u32::MAX);
}

/// One occurrence of a character ([`TextSeq::occurrences`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOccurrence {
    /// Its id.
    pub id: OpId,
    /// Its place among all characters.
    pub position: TextPosition,
    /// Its bytes in the visible text; empty at the place where it was when it is deleted.
    pub bytes: core::ops::Range<usize>,
}

impl TextSeq {
    /// Creates an anchor at byte `offset`.
    pub fn anchor(&self, offset: usize, bias: AnchorBias) -> Result<TextAnchor, TextError> {
        self.check_offset(offset)?;
        Ok(match bias {
            AnchorBias::Left => self
                .char_before(offset)
                .map_or(TextAnchor::START, TextAnchor::after),
            AnchorBias::Right => self
                .char_after(offset)
                .map_or(TextAnchor::END, TextAnchor::before),
        })
    }

    /// Finds the current place of `anchor`, or `None` when its character has not arrived yet.
    pub fn resolve(&self, anchor: &TextAnchor) -> Option<AnchorPosition> {
        if anchor.is_edge() {
            return Some(AnchorPosition {
                offset: match anchor.side {
                    AnchorSide::Before => 0,
                    AnchorSide::After => self.len(),
                },
                gone: false,
            });
        }
        let (ix, off) = self.store.find(anchor.id)?;
        let start = self.store.start_byte(ix);
        let visible = self.store.run(ix).visible();
        let off = match anchor.side {
            AnchorSide::Before => off,
            AnchorSide::After => off + 1,
        };
        Some(AnchorPosition {
            offset: start + self.char_bytes(ix, start, off),
            gone: !visible,
        })
    }

    /// Resolves a range. `None` while an end is unknown; an inverted range collapses to its start.
    pub fn resolve_range(
        &self,
        start: &TextAnchor,
        end: &TextAnchor,
    ) -> Option<core::ops::Range<usize>> {
        let (start, end) = (self.resolve(start)?.offset, self.resolve(end)?.offset);
        Some(start..end.max(start))
    }

    /// Id of the visible character ending at byte `offset`.
    pub(super) fn char_before(&self, offset: usize) -> Option<OpId> {
        let (ix, start) = self.store.run_ending_at_or_over(offset)?;
        Some(id_add(
            self.store.run(ix).id,
            self.chars_in(ix, start, offset - start) - 1,
        ))
    }

    /// Id of the visible character starting at byte `offset`.
    pub(super) fn char_after(&self, offset: usize) -> Option<OpId> {
        if offset >= self.len() {
            return None;
        }
        // `offset + 1` lies inside or at the end of that character, so its run is the one found.
        let (ix, start) = self.store.run_ending_at_or_over(offset + 1)?;
        Some(id_add(
            self.store.run(ix).id,
            self.chars_in(ix, start, offset - start),
        ))
    }

    /// Place of a character among all characters, deleted ones included. `None` while it is unknown.
    pub fn position(&self, id: OpId) -> Option<TextPosition> {
        let (ix, off) = self.store.find(id)?;
        Some(TextPosition(self.store.rank(ix), off))
    }

    /// Canonical gap position of `anchor` in all-character tree order (skipping refused
    /// placeholders), so `After(left)` and `Before(right)` for adjacent characters compare equal.
    /// `None` while the anchored character is unknown.
    pub fn anchor_position(&self, anchor: &TextAnchor) -> Option<TextPosition> {
        let next_real = |mut ix: Option<super::order::RunIx>| -> TextPosition {
            while let Some(cur) = ix {
                if self.store.run(cur).state.body != RunBody::Refused {
                    return TextPosition(self.store.rank(cur), 0);
                }
                ix = self.store.next(cur);
            }
            TextPosition::END
        };
        if anchor.is_edge() {
            return Some(match anchor.side {
                AnchorSide::Before => next_real(self.store.first()),
                AnchorSide::After => TextPosition::END,
            });
        }
        let (ix, off) = self.store.find(anchor.id)?;
        let run = self.store.run(ix);
        match anchor.side {
            AnchorSide::Before => {
                if run.state.body != RunBody::Refused {
                    Some(TextPosition(self.store.rank(ix), off))
                } else {
                    Some(next_real(self.store.next(ix)))
                }
            }
            AnchorSide::After => {
                if run.state.body != RunBody::Refused && off + 1 < run.len {
                    Some(TextPosition(self.store.rank(ix), off + 1))
                } else {
                    Some(next_real(self.store.next(ix)))
                }
            }
        }
    }

    /// Every visible occurrence of `wanted` in document order: an application can divide a text with
    /// a separator character. Deleted ones are not among them, because not every replica knows what
    /// deleted characters say; ask for those by id ([`Self::occurrence`]).
    pub fn occurrences(&self, wanted: char) -> Vec<TextOccurrence> {
        let mut buf = [0u8; 4];
        let encoded = wanted.encode_utf8(&mut buf).as_bytes();
        if !self.text.as_bytes().contains(&encoded[0]) || !self.text.contains(wanted) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut start = 0usize;
        for (ix, run) in self.store.iter().filter(|(_, run)| run.visible()) {
            let rank = self.store.rank(ix);
            let text = &self.text[start..start + run.bytes as usize];
            let (mut chars, mut seen) = (0u32, 0usize);
            for (at, found) in text.match_indices(wanted) {
                chars += text[seen..at].chars().count() as u32;
                out.push(TextOccurrence {
                    id: id_add(run.id, chars),
                    position: TextPosition(rank, chars),
                    bytes: start + at..start + at + found.len(),
                });
                seen = at + found.len();
                chars += 1;
            }
            start += run.bytes as usize;
        }
        out
    }

    /// Where the character `id` is, or was when it is deleted. `None` while it is unknown, and when
    /// its insert was refused.
    pub fn occurrence(&self, id: OpId) -> Option<TextOccurrence> {
        let mut found = None;
        self.for_each_piece(IdSpan::new(id, 1), |piece| {
            if piece.state.body != RunBody::Refused {
                found = Some(piece.bytes);
            }
        });
        Some(TextOccurrence {
            id,
            position: self.position(id)?,
            bytes: found?,
        })
    }

    /// Every character between two anchors in document order, deleted ones included. Characters
    /// whose insert was refused are left out. Empty when an anchor is unknown or `end` is not behind
    /// `start`.
    pub fn chars_between(&self, start: &TextAnchor, end: &TextAnchor) -> Vec<IdSpan> {
        let (Some(from), Some(to)) = (self.anchor_position(start), self.anchor_position(end))
        else {
            return Vec::new();
        };
        if from >= to {
            return Vec::new();
        }
        let (mut cur, mut first) = if start.is_edge() {
            if start.side == AnchorSide::After {
                return Vec::new();
            }
            (self.store.first(), 0u32)
        } else {
            let Some((ix, off)) = self.store.find(start.id) else {
                return Vec::new();
            };
            match start.side {
                AnchorSide::Before => (Some(ix), off),
                AnchorSide::After if off + 1 < self.store.run(ix).len => (Some(ix), off + 1),
                AnchorSide::After => (self.store.next(ix), 0),
            }
        };
        let mut out: Vec<IdSpan> = Vec::new();
        while let Some(ix) = cur {
            let rank = self.store.rank(ix);
            if rank > to.0 {
                break;
            }
            let run = self.store.run(ix);
            let last = if rank == to.0 {
                to.1.min(run.len)
            } else {
                run.len
            };
            if first < last && run.state.body != RunBody::Refused {
                let span = IdSpan::new(id_add(run.id, first), last - first);
                match out.last_mut() {
                    Some(prev)
                        if id_add(prev.last(), 1) == span.id
                            && prev.len.checked_add(span.len).is_some() =>
                    {
                        prev.len += span.len;
                    }
                    _ => out.push(span),
                }
            }
            if rank == to.0 {
                break;
            }
            first = 0;
            cur = self.store.next(ix);
        }
        out
    }
}
