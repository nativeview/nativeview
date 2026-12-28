//! Variable-length zero-copy [`GridTracks`] `FlatResource` (`nv.res.grid_tracks`) supporting
//! dynamic `repeat(auto-fill | auto-fit | N, tracks...)`, `minmax()`, nested `min()`/`max()`,
//! `fit-content()`, `min-content`/`max-content`, `grid-auto-*`, and the `subgrid` sentinel (S6).

mod wire;

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::layout_ext::{GridSingleTrack, GridTrack, RepeatCount};

use super::MAX_ITEMS;
use wire::{
    decode_single, is_valid_track, single_uses_container, single_uses_viewport, single_word_len,
    unit_payload_len, validate_single_words, write_single, REPEAT_AUTO_FILL, REPEAT_AUTO_FIT,
    REPEAT_FIXED, TAG_REPEAT,
};

/// Header flag bit 31 reserving the `subgrid` sentinel (`words == [GRID_TRACKS_FLAG_SUBGRID]`).
pub const GRID_TRACKS_FLAG_SUBGRID: u32 = 1u32 << 31;

/// Maximum number of tracks permitted inside one `repeat(...)` pattern.
pub const MAX_REPEAT_TRACKS: usize = 64;

/// Owned CSS Grid track list (`FlatResource` backed by flat validated `[u32]` words).
#[derive(Debug, Clone, PartialEq)]
pub struct GridTracks {
    tracks: Arc<[GridTrack]>,
    subgrid: bool,
}

impl GridTracks {
    /// Wraps a sequence of [`GridTrack`] definitions in a [`GridTracks`] resource.
    pub fn new(tracks: impl Into<Arc<[GridTrack]>>) -> Self {
        Self { tracks: tracks.into(), subgrid: false }
    }

    /// Constructs a `GridTracks` resource from single auto tracks (`grid-auto-columns` / `rows`).
    pub fn from_single(tracks: &[GridSingleTrack]) -> Self {
        Self::new(tracks.iter().copied().map(GridTrack::from).collect::<Vec<_>>())
    }

    /// Constructs the `subgrid` sentinel resource (`grid-template-columns: subgrid` / `rows`).
    #[inline]
    pub fn subgrid() -> Self {
        Self { tracks: Arc::from([]), subgrid: true }
    }

    /// Returns `true` if this resource represents CSS `subgrid`.
    #[inline]
    pub fn is_subgrid(&self) -> bool {
        self.subgrid
    }

    /// Returns the track list slice (empty when [`Self::is_subgrid`] is `true`).
    #[inline]
    pub fn tracks(&self) -> &[GridTrack] {
        &self.tracks
    }

    /// Returns `true` when neither `subgrid` nor any explicit tracks are present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.subgrid && self.tracks.is_empty()
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct PatternLen(u8);

/// Zero-copy borrowed view of one `repeat(...)` pattern inside [`GridTracksView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridRepeatView<'a> {
    count: RepeatCount,
    pattern_len: PatternLen,
    words: &'a [u32],
}

impl<'a> GridRepeatView<'a> {
    /// Returns the repetition count (`Fixed(n)`, `AutoFill`, or `AutoFit`).
    #[inline]
    pub const fn count(self) -> RepeatCount {
        self.count
    }

    /// Returns the number of tracks in the repeat pattern (`1..=64`).
    #[inline]
    pub const fn len(self) -> usize {
        self.pattern_len.0 as usize
    }

    /// Returns `true` if the repeat pattern has zero tracks (always `false` for validated views).
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.pattern_len.0 == 0
    }

    /// Returns a zero-allocation `ExactSizeIterator` over every [`GridSingleTrack`] in the pattern.
    #[inline]
    pub fn iter(self) -> GridSingleTracksIter<'a> {
        GridSingleTracksIter {
            words: self.words,
            pos: 0,
            remaining: usize::from(self.pattern_len.0),
        }
    }
}

/// Zero-copy decoded component yielded by [`GridTracksIter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridTrackView<'a> {
    /// Single track sizing function.
    Single(GridSingleTrack),
    /// Multi-track or dynamic `repeat(...)` pattern.
    Repeat(GridRepeatView<'a>),
}

/// Zero-alloc `ExactSizeIterator` over the single tracks in a [`GridRepeatView`].
#[derive(Debug, Clone)]
pub struct GridSingleTracksIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl Iterator for GridSingleTracksIter<'_> {
    type Item = GridSingleTrack;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 || self.pos >= self.words.len() {
            return None;
        }
        self.remaining -= 1;
        Some(decode_single(self.words, &mut self.pos))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for GridSingleTracksIter<'_> {}

/// Zero-copy borrowed view over flat [`GridTracks`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridTracksView<'a>(&'a [u32]);

impl<'a> GridTracksView<'a> {
    /// Empty [`GridTracksView`] with zero tracks.
    pub const EMPTY: Self = Self(&[0]);

    /// Returns `true` when this view encodes the `subgrid` sentinel (`GRID_TRACKS_FLAG_SUBGRID`).
    #[inline(always)]
    pub const fn is_subgrid(self) -> bool {
        !self.0.is_empty() && (self.0[0] & GRID_TRACKS_FLAG_SUBGRID) != 0
    }

    /// Returns the number of top-level track components in this view (`0` for `subgrid`).
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() || self.is_subgrid() {
            0
        } else {
            (self.0[0] & 0xFFFF) as usize
        }
    }

    /// Returns `true` when neither `subgrid` nor any explicit tracks are present.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        !self.is_subgrid() && self.len() == 0
    }

    /// Returns a zero-allocation `ExactSizeIterator` over every [`GridTrackView`] in this view.
    #[inline]
    pub fn iter(self) -> GridTracksIter<'a> {
        GridTracksIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }

    /// Returns `true` if any track references a viewport unit (`vw`, `vh`, `dvh`, etc.).
    #[inline]
    pub fn uses_viewport_unit(self) -> bool {
        self.iter().any(|c| match c {
            GridTrackView::Single(s) => single_uses_viewport(s),
            GridTrackView::Repeat(r) => r.iter().any(single_uses_viewport),
        })
    }

    /// Returns `true` if any track references a container query unit (`cqw`, `cqh`, `cqi`, `cqb`).
    #[inline]
    pub fn uses_container_unit(self) -> bool {
        self.iter().any(|c| match c {
            GridTrackView::Single(s) => single_uses_container(s),
            GridTrackView::Repeat(r) => r.iter().any(single_uses_container),
        })
    }
}

/// Zero-alloc `ExactSizeIterator` over [`GridTrackView`] components in a [`GridTracksView`].
#[derive(Debug, Clone)]
pub struct GridTracksIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for GridTracksIter<'a> {
    type Item = GridTrackView<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 || self.pos >= self.words.len() {
            return None;
        }
        self.remaining -= 1;
        let hdr = self.words[self.pos];
        if (hdr & 0xF) == TAG_REPEAT {
            let kind = (hdr >> 4) & 0x3;
            let pattern_len = ((hdr >> 6) & 0xFF) as u8;
            let rep = (hdr >> 16) as u16;
            let count = match kind {
                REPEAT_AUTO_FILL => RepeatCount::AutoFill,
                REPEAT_AUTO_FIT => RepeatCount::AutoFit,
                _ => RepeatCount::Fixed(rep.max(1)),
            };
            let payload_words = self.words[self.pos + 1] as usize;
            let start = self.pos + 2;
            let end = start + payload_words;
            self.pos = end;
            Some(GridTrackView::Repeat(GridRepeatView {
                count,
                pattern_len: PatternLen(pattern_len),
                words: &self.words[start..end],
            }))
        } else {
            Some(GridTrackView::Single(decode_single(self.words, &mut self.pos)))
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for GridTracksIter<'_> {}

impl<'a> IntoIterator for GridTracksView<'a> {
    type Item = GridTrackView<'a>;
    type IntoIter = GridTracksIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl FlatResource for GridTracks {
    const KIND: Key64 = Key64::of("nv.res.grid_tracks");
    type View<'a> = GridTracksView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.subgrid {
            if !self.tracks.is_empty() {
                return false;
            }
            out.push(GRID_TRACKS_FLAG_SUBGRID);
            return true;
        }
        if self.tracks.len() > MAX_ITEMS || !self.tracks.iter().all(is_valid_track) {
            return false;
        }
        let mut total_words = 1usize;
        for track in self.tracks.iter() {
            let w = match track {
                GridTrack::Auto | GridTrack::MinContent | GridTrack::MaxContent => 1,
                GridTrack::Px(_)
                | GridTrack::Percent(_)
                | GridTrack::Fr(_)
                | GridTrack::FitContentPx(_)
                | GridTrack::FitContentPercent(_) => 2,
                GridTrack::Min(_, _) | GridTrack::Max(_, _) => 3,
                GridTrack::MinMax(min, max) => 1 + unit_payload_len(*min) + unit_payload_len(*max),
                GridTrack::Repeat(_, pattern) => {
                    2 + pattern.iter().copied().map(single_word_len).sum::<usize>()
                }
            };
            let Some(next) = total_words.checked_add(w) else {
                return false;
            };
            total_words = next;
        }
        let start = out.len();
        out.reserve(total_words);
        out.push(self.tracks.len() as u32);
        for track in self.tracks.iter() {
            match track {
                GridTrack::Auto => write_single(GridSingleTrack::Auto, out),
                GridTrack::Px(v) => write_single(GridSingleTrack::Px(*v), out),
                GridTrack::Percent(v) => write_single(GridSingleTrack::Percent(*v), out),
                GridTrack::Fr(v) => write_single(GridSingleTrack::Fr(*v), out),
                GridTrack::MinContent => write_single(GridSingleTrack::MinContent, out),
                GridTrack::MaxContent => write_single(GridSingleTrack::MaxContent, out),
                GridTrack::FitContentPx(v) => write_single(GridSingleTrack::FitContentPx(*v), out),
                GridTrack::FitContentPercent(v) => {
                    write_single(GridSingleTrack::FitContentPercent(*v), out);
                }
                GridTrack::Min(a, b) => write_single(GridSingleTrack::Min(*a, *b), out),
                GridTrack::Max(a, b) => write_single(GridSingleTrack::Max(*a, *b), out),
                GridTrack::MinMax(min, max) => {
                    write_single(GridSingleTrack::MinMax(*min, *max), out);
                }
                GridTrack::Repeat(count, pattern) => {
                    let (kind, rep) = match *count {
                        RepeatCount::Fixed(n) => (REPEAT_FIXED, u32::from(n)),
                        RepeatCount::AutoFill => (REPEAT_AUTO_FILL, 0),
                        RepeatCount::AutoFit => (REPEAT_AUTO_FIT, 0),
                    };
                    let payload_words: usize = pattern.iter().copied().map(single_word_len).sum();
                    out.push(TAG_REPEAT | (kind << 4) | ((pattern.len() as u32) << 6) | (rep << 16));
                    out.push(payload_words as u32);
                    for &s in pattern.iter() {
                        write_single(s, out);
                    }
                }
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&header) = words.first() else {
            return false;
        };
        if (header & GRID_TRACKS_FLAG_SUBGRID) != 0 {
            return header == GRID_TRACKS_FLAG_SUBGRID && words.len() == 1;
        }
        if (header & 0xFFFF_0000) != 0 {
            return false;
        }
        let count = header as usize;
        if count > MAX_ITEMS {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&hdr) = words.get(pos) else {
                return false;
            };
            if (hdr & 0xF) == TAG_REPEAT {
                if ((hdr >> 14) & 0x3) != 0 {
                    return false;
                }
                let kind = (hdr >> 4) & 0x3;
                let pattern_len = ((hdr >> 6) & 0xFF) as usize;
                let rep = hdr >> 16;
                let count_ok = match kind {
                    REPEAT_FIXED => rep >= 1,
                    REPEAT_AUTO_FILL | REPEAT_AUTO_FIT => rep == 0,
                    _ => false,
                };
                if !count_ok || pattern_len == 0 || pattern_len > MAX_REPEAT_TRACKS {
                    return false;
                }
                let Some(&payload_words_u32) = words.get(pos + 1) else {
                    return false;
                };
                let start = pos + 2;
                let Some(end) = start.checked_add(payload_words_u32 as usize) else {
                    return false;
                };
                if end > words.len() {
                    return false;
                }
                let mut inner = 0usize;
                let sub = &words[start..end];
                for _ in 0..pattern_len {
                    if !validate_single_words(sub, &mut inner) {
                        return false;
                    }
                }
                if inner != sub.len() {
                    return false;
                }
                pos = end;
            } else if !validate_single_words(words, &mut pos) {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> GridTracksView<'_> {
        GridTracksView(words.as_slice())
    }
}
