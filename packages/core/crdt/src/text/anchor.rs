//! Stable positions ([`TextAnchor`]) and the question "did this range change since version V?".

use core::cmp::Ordering;

use nativeview_codec::NvCodec;

use super::op::IdSpan;
use super::order::{CharRank, RunIx};
use super::{TextError, TextSeq, id_add};
use crate::hlc::{OpId, PeerId, VersionVector};
use crate::ranges::SeqRanges;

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

/// Order of an anchor among all characters, tombstones included.
pub(super) type AnchorRank = (CharRank, AnchorSide);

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

    pub(super) fn anchor_rank(&self, anchor: &TextAnchor) -> Option<AnchorRank> {
        if anchor.is_edge() {
            return Some(match anchor.side {
                AnchorSide::Before => ((0, 0, 0), AnchorSide::Before),
                AnchorSide::After => ((u32::MAX, u32::MAX, u32::MAX), AnchorSide::After),
            });
        }
        let (ix, off) = self.store.find(anchor.id)?;
        Some((self.store.rank(ix, off), anchor.side))
    }

    /// Returns `true` when text or formatting between the two anchors changed through an operation
    /// that `base` does not contain.
    ///
    /// This is what makes the base version of an edit cheap: keep the two anchors and a clone of
    /// the document's [`VersionVector`] (one entry per peer), not a copy of the text. Text inserted
    /// directly outside an anchor does not count. Returns `true` for anchors that are unknown here.
    pub fn changed_since(
        &self,
        start: &TextAnchor,
        end: &TextAnchor,
        base: &VersionVector,
    ) -> bool {
        let (Some(from), Some(to)) = (self.anchor_rank(start), self.anchor_rank(end)) else {
            return true;
        };
        // Part of run `ix` between the anchors, as sequence numbers.
        let inside = |ix: RunIx| -> (u64, u64) {
            let run = self.store.run(ix);
            let (chunk, at, _) = self.store.rank(ix, 0);
            let cut = |((c, a, off), side): AnchorRank| match (c, a).cmp(&(chunk, at)) {
                Ordering::Less => 0,
                Ordering::Greater => run.len,
                Ordering::Equal => (off + u32::from(side == AnchorSide::After)).min(run.len),
            };
            let seq = run.id.seq;
            (seq + u64::from(cut(from)), seq + u64::from(cut(to)))
        };

        let mut next = match start.id {
            OpId::ZERO => self.store.first(),
            id => self.store.find(id).map(|(ix, _)| ix),
        };
        while let Some(ix) = next {
            let run = self.store.run(ix);
            if (self.store.rank(ix, 0), AnchorSide::Before) > to {
                break;
            }
            let (lo, hi) = inside(ix);
            // Ids ascend inside a run, so the unknown part is its tail.
            if run.visible() && lo < hi && hi - 1 > base.get(run.id.peer) {
                return true;
            }
            next = self.store.next(ix);
        }

        for (&(peer, seq), entry) in &self.deletes {
            let known = base.get(PeerId(peer)).saturating_sub(seq - 1);
            if known >= u64::from(entry.ops()) {
                continue;
            }
            for span in entry.slice(known as u32, u32::MAX).spans {
                if self.hides_known_text(span, &inside, base) {
                    return true;
                }
            }
        }

        self.marks.values().any(|mark| {
            !base.contains(mark.op)
                && self.anchor_rank(&mark.start).is_none_or(|s| s < to)
                && self.anchor_rank(&mark.end).is_none_or(|e| e > from)
        })
    }

    /// Returns `true` when a delete of `span` hid text that was visible at `base`.
    fn hides_known_text(
        &self,
        span: IdSpan,
        inside: &impl Fn(RunIx) -> (u64, u64),
        base: &VersionVector,
    ) -> bool {
        let peer = span.id.peer;
        let end = span.id.seq + u64::from(span.len);
        let mut hidden = SeqRanges::new();
        let mut at = span.id.seq;
        while at < end {
            let id = OpId::new(peer, at);
            let Some((ix, off)) = self.store.find(id) else {
                match self.store.next_known(id) {
                    Some(next) => at = next,
                    None => break,
                }
                continue;
            };
            let run = self.store.run(ix);
            let (lo, hi) = inside(ix);
            hidden.insert(
                lo.max(at),
                hi.min(end).min(base.get(peer).saturating_add(1)),
            );
            at += u64::from(run.len - off);
        }
        if hidden.is_empty() {
            return false;
        }
        // Text that another delete had already hidden at `base` did not change.
        for (&(by, seq), entry) in &self.deletes {
            let known = base.get(PeerId(by)).saturating_sub(seq - 1);
            if known > 0 {
                let known = known.min(u64::from(entry.ops())) as u32;
                for s in entry.slice(0, known).spans {
                    if s.id.peer == peer {
                        hidden.remove(s.id.seq, s.id.seq + u64::from(s.len));
                    }
                }
            }
        }
        !hidden.is_empty()
    }
}
