//! Stable positions ([`TextAnchor`]).

use nativeview_codec::NvCodec;

use super::{TextError, TextSeq, id_add};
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
}
