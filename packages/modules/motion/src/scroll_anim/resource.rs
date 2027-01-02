//! Flat-word [`ScrollAnimations`] (`nv.res.scroll_animations`) [`FlatResource`] codec and
//! zero-copy [`ScrollAnimationsView`] / [`ScrollAnimationSpecView`] readers.

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_physics::{evaluate_keyframes, KeyframeStop, ViewTimelineRange};
use nativeview_store::{FlatResource, ValidatedWords};

use crate::table_linear::{
    decode_easing_words_pooled, encode_easing_words_pooled, validate_easing_words_pooled,
    LinearStopPoolValidator, LinearStopPoolWriter, MAX_LINEAR_POOL_WORDS,
};

use super::{ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource};

const MAX_SCROLL_ANIMATIONS: usize = 256;
const MAX_KEYFRAME_STOPS: usize = 256;
const SPEC_HEADER_WORDS: usize = 6;
const STOP_STRIDE: usize = 7;
const MAX_WORDS: usize =
    1 + MAX_SCROLL_ANIMATIONS * (SPEC_HEADER_WORDS + MAX_KEYFRAME_STOPS * STOP_STRIDE);
const TIMELINE_NEAREST_SCROLL: u32 = 0;
const TIMELINE_VIEW: u32 = 1;
const TIMELINE_NAMED: u32 = 2;
const FLAG_HORIZONTAL: u32 = 1 << 0;
const FLAG_REDUCED_MOTION_INSTANT: u32 = 1 << 1;

/// Owned declarative scroll-driven animation list (`nv.res.scroll_animations`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollAnimations(
    /// Ordered slice of declarative scroll-driven animation tracks.
    pub Arc<[ScrollAnimationSpec]>,
);

impl ScrollAnimations {
    /// Wraps `specs` into an immutable [`ScrollAnimations`] flat resource.
    pub fn new(specs: impl Into<Arc<[ScrollAnimationSpec]>>) -> Self {
        Self(specs.into())
    }
}

#[inline]
fn decode_stop_words(w: [u32; STOP_STRIDE], pool: &[u32]) -> Option<KeyframeStop> {
    let hdr = w[0];
    if (hdr >> 8) != 0 {
        return None;
    }
    let offset = f32::from_bits(w[1]);
    let value = f32::from_bits(w[2]);
    if !offset.is_finite() || !(0.0..=1.0).contains(&offset) || !value.is_finite() {
        return None;
    }
    let easing = decode_easing_words_pooled(hdr & 0xFF, [w[3], w[4], w[5], w[6]], pool)?;
    Some(KeyframeStop {
        offset,
        value,
        easing,
    })
}

fn scroll_animations_body_len(words: &[u32]) -> Option<usize> {
    let spec_count = *words.first()? as usize;
    if spec_count > MAX_SCROLL_ANIMATIONS {
        return None;
    }
    let mut cursor = 1usize;
    for _ in 0..spec_count {
        if cursor.checked_add(SPEC_HEADER_WORDS)? > words.len() {
            return None;
        }
        let stop_count = words[cursor + 3] as usize;
        if stop_count == 0 || stop_count > MAX_KEYFRAME_STOPS {
            return None;
        }
        cursor = cursor
            .checked_add(SPEC_HEADER_WORDS)?
            .checked_add(stop_count.checked_mul(STOP_STRIDE)?)?;
        if cursor > words.len() {
            return None;
        }
    }
    Some(cursor)
}

/// Zero-copy view over one validated [`ScrollAnimationSpec`] inside [`ScrollAnimationsView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollAnimationSpecView<'a> {
    property: ScrollDrivenProperty,
    timeline_tag: u8,
    horizontal: bool,
    reduced_motion_instant: bool,
    range: ViewTimelineRange,
    start_inset_bits: u32,
    end_inset_bits: u32,
    name: Key64,
    stop_words: &'a [u32],
    pool: &'a [u32],
}

impl<'a> ScrollAnimationSpecView<'a> {
    /// Animated property targeted by this spec.
    #[inline]
    pub const fn property(self) -> ScrollDrivenProperty {
        self.property
    }

    /// Timeline source governing this spec.
    #[inline]
    pub fn timeline(self) -> ScrollTimelineSource {
        let start_inset = f32::from_bits(self.start_inset_bits);
        let end_inset = f32::from_bits(self.end_inset_bits);
        if self.timeline_tag == TIMELINE_NAMED as u8 {
            ScrollTimelineSource::Named { name: self.name, horizontal: self.horizontal, start: start_inset, end: end_inset }
        } else if self.timeline_tag == TIMELINE_VIEW as u8 {
            ScrollTimelineSource::View {
                horizontal: self.horizontal,
                range: self.range,
                start_inset,
                end_inset,
            }
        } else {
            ScrollTimelineSource::NearestScroll {
                horizontal: self.horizontal,
                start_inset,
                end_inset,
            }
        }
    }

    /// Returns `true` when `prefers-reduced-motion` disables this track.
    #[inline]
    pub const fn reduced_motion_instant(self) -> bool {
        self.reduced_motion_instant
    }

    /// Number of encoded [`KeyframeStop`] entries.
    #[inline]
    pub fn stop_count(self) -> usize {
        self.stop_words.len() / STOP_STRIDE
    }

    /// Decodes the [`KeyframeStop`] at `index`, or `None` if out of bounds.
    #[inline]
    pub fn stop(self, index: usize) -> Option<KeyframeStop> {
        let base = index.checked_mul(STOP_STRIDE)?;
        let slice = self.stop_words.get(base..base + STOP_STRIDE)?;
        decode_stop_words(slice.try_into().ok()?, self.pool)
    }

    /// Zero-allocation iterator over every decoded [`KeyframeStop`].
    #[inline]
    pub fn stops(self) -> impl ExactSizeIterator<Item = KeyframeStop> + Clone + 'a {
        (0..self.stop_count()).map(move |i| {
            self.stop(i)
                .expect("ScrollAnimationsView stop words validated at decode")
        })
    }

    /// Evaluates this spec's keyframes at `progress` (`0.0..=1.0`) via
    /// [`nativeview_physics::evaluate_keyframes`] with zero heap allocations.
    pub fn evaluate_at(self, progress: f32) -> f32 {
        let count = self.stop_count();
        if count == 0 {
            return 0.0;
        }
        if count <= 16 {
            let mut stack = [KeyframeStop::linear(0.0, 0.0); 16];
            for (i, slot) in stack.iter_mut().take(count).enumerate() {
                if let Some(s) = self.stop(i) {
                    *slot = s;
                }
            }
            return evaluate_keyframes(&stack[..count], progress);
        }
        let p = if progress.is_nan() {
            0.0
        } else {
            progress.clamp(0.0, 1.0)
        };
        let first = self.stop(0).unwrap_or_else(|| KeyframeStop::linear(0.0, 0.0));
        if p <= first.offset {
            return first.value;
        }
        let last = self
            .stop(count - 1)
            .unwrap_or_else(|| KeyframeStop::linear(1.0, first.value));
        if p >= last.offset {
            return last.value;
        }
        let mut prev = first;
        for i in 1..count {
            let Some(cur) = self.stop(i) else {
                break;
            };
            if p <= cur.offset {
                if (cur.offset - prev.offset) <= 1e-6 {
                    return cur.value;
                }
                return evaluate_keyframes(&[prev, cur], p);
            }
            prev = cur;
        }
        last.value
    }
}

/// Zero-copy view over validated [`ScrollAnimations`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollAnimationsView<'a>(&'a [u32]);

/// Zero-allocation iterator over [`ScrollAnimationSpecView`] entries in a [`ScrollAnimationsView`].
#[derive(Debug, Clone)]
pub struct ScrollAnimationsIter<'a> {
    words: &'a [u32],
    pool: &'a [u32],
    cursor: usize,
    remaining: usize,
}

impl<'a> Iterator for ScrollAnimationsIter<'a> {
    type Item = ScrollAnimationSpecView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 || self.cursor + SPEC_HEADER_WORDS > self.words.len() {
            return None;
        }
        let hdr = self.words[self.cursor];
        let start_inset_bits = self.words[self.cursor + 1];
        let end_inset_bits = self.words[self.cursor + 2];
        let stop_count = self.words[self.cursor + 3] as usize;
        let name = Key64::from_halves(self.words[self.cursor + 4], self.words[self.cursor + 5]);
        let stop_start = self.cursor + SPEC_HEADER_WORDS;
        let stop_end = stop_start.checked_add(stop_count.checked_mul(STOP_STRIDE)?)?;
        let stop_words = self.words.get(stop_start..stop_end)?;
        let property = ScrollDrivenProperty::try_from_word(hdr & 0xFF)?;
        let timeline_tag = ((hdr >> 8) & 0xFF) as u8;
        let flags = (hdr >> 16) & 0xFF;
        let range = if timeline_tag == TIMELINE_VIEW as u8 {
            ViewTimelineRange::try_from_u8(((hdr >> 24) & 0xFF) as u8)?
        } else {
            ViewTimelineRange::Cover
        };
        self.cursor = stop_end;
        self.remaining -= 1;
        Some(ScrollAnimationSpecView {
            property,
            timeline_tag,
            horizontal: (flags & FLAG_HORIZONTAL) != 0,
            reduced_motion_instant: (flags & FLAG_REDUCED_MOTION_INSTANT) != 0,
            range,
            start_inset_bits,
            end_inset_bits,
            name,
            stop_words,
            pool: self.pool,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ScrollAnimationsIter<'_> {}

impl<'a> ScrollAnimationsView<'a> {
    /// Number of encoded [`ScrollAnimationSpec`] entries.
    #[inline(always)]
    pub fn len(self) -> usize {
        self.0.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` when no scroll-driven animations are encoded.
    #[inline(always)]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Validated flat words (a content key for caches).
    #[inline(always)]
    pub fn words(self) -> &'a [u32] {
        self.0
    }

    /// Validates `words` and wraps them in a zero-copy [`ScrollAnimationsView`].
    #[inline]
    pub fn from_words(words: &'a [u32]) -> Option<Self> {
        ScrollAnimations::validate(words).then_some(Self(words))
    }

    /// Copies little-endian `u32` words from `bytes` into `out` and validates them as
    /// [`ScrollAnimations`], clearing `out` and returning `false` on malformed bytes.
    pub fn copy_validated_bytes_into(bytes: &[u8], out: &mut Vec<u32>) -> bool {
        out.clear();
        if bytes.is_empty()
            || !bytes.len().is_multiple_of(4)
            || bytes.len() / 4 > MAX_WORDS + MAX_LINEAR_POOL_WORDS
        {
            return false;
        }
        out.reserve(bytes.len() / 4);
        for &chunk in bytes.as_chunks::<4>().0 {
            out.push(u32::from_le_bytes(chunk));
        }
        if ScrollAnimations::validate(out) {
            true
        } else {
            out.clear();
            false
        }
    }

    /// Zero-allocation iterator over every decoded [`ScrollAnimationSpecView`].
    #[inline]
    pub fn iter(self) -> ScrollAnimationsIter<'a> {
        let body_len = scroll_animations_body_len(self.0).unwrap_or(self.0.len());
        ScrollAnimationsIter {
            words: self.0.get(..body_len).unwrap_or_default(),
            pool: self.0.get(body_len..).unwrap_or_default(),
            cursor: 1,
            remaining: self.len(),
        }
    }
}

impl FlatResource for ScrollAnimations {
    const KIND: Key64 = Key64::of("nv.res.scroll_animations");
    type View<'a> = ScrollAnimationsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_SCROLL_ANIMATIONS {
            return false;
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        let mut pool = LinearStopPoolWriter::new();
        for spec in self.0.iter() {
            if spec.stops.is_empty() || spec.stops.len() > MAX_KEYFRAME_STOPS {
                out.truncate(start);
                return false;
            }
            let mut name = Key64::default();
            let (timeline_tag, horizontal, range_byte, start_inset, end_inset) = match spec.timeline {
                ScrollTimelineSource::Named { name: key, horizontal, start, end } => {
                    name = key;
                    (TIMELINE_NAMED, horizontal, 0u32, start, end)
                }
                ScrollTimelineSource::NearestScroll {
                    horizontal,
                    start_inset,
                    end_inset,
                } => (TIMELINE_NEAREST_SCROLL, horizontal, 0u32, start_inset, end_inset),
                ScrollTimelineSource::View {
                    horizontal,
                    range,
                    start_inset,
                    end_inset,
                } => (TIMELINE_VIEW, horizontal, u32::from(range.as_u8()), start_inset, end_inset),
            };
            let flags = (if horizontal { FLAG_HORIZONTAL } else { 0 })
                | (if spec.reduced_motion_instant {
                    FLAG_REDUCED_MOTION_INSTANT
                } else {
                    0
                });
            let hdr = u32::from(spec.property as u8)
                | (timeline_tag << 8)
                | (flags << 16)
                | (range_byte << 24);
            out.extend_from_slice(&[
                hdr,
                start_inset.to_bits(),
                end_inset.to_bits(),
                spec.stops.len() as u32,
                name.lo(),
                name.hi(),
            ]);
            for stop in spec.stops.iter() {
                let (tag, payload) = encode_easing_words_pooled(stop.easing, &mut pool);
                out.extend_from_slice(&[tag, stop.offset.to_bits(), stop.value.to_bits()]);
                out.extend_from_slice(&payload);
            }
        }
        if !pool.is_empty() {
            out.extend_from_slice(pool.words());
        }
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(body_len) = scroll_animations_body_len(words) else {
            return false;
        };
        let Some(mut validator) = LinearStopPoolValidator::new(&words[body_len..]) else {
            return false;
        };
        let spec_count = words[0] as usize;
        let mut cursor = 1usize;
        for _ in 0..spec_count {
            let hdr = words[cursor];
            let start_inset = f32::from_bits(words[cursor + 1]);
            let end_inset = f32::from_bits(words[cursor + 2]);
            let stop_count = words[cursor + 3] as usize;
            if ScrollDrivenProperty::try_from_word(hdr & 0xFF).is_none()
                || !start_inset.is_finite()
                || !end_inset.is_finite()
            {
                return false;
            }
            let timeline_tag = (hdr >> 8) & 0xFF;
            let has_name = (words[cursor + 4] | words[cursor + 5]) != 0;
            if has_name != (timeline_tag == TIMELINE_NAMED) {
                return false;
            }
            let flags = (hdr >> 16) & 0xFF;
            let range_byte = ((hdr >> 24) & 0xFF) as u8;
            if flags > (FLAG_HORIZONTAL | FLAG_REDUCED_MOTION_INSTANT) {
                return false;
            }
            match timeline_tag {
                TIMELINE_NEAREST_SCROLL | TIMELINE_NAMED => {
                    if range_byte != 0 {
                        return false;
                    }
                }
                TIMELINE_VIEW => {
                    if ViewTimelineRange::try_from_u8(range_byte).is_none() {
                        return false;
                    }
                }
                _ => return false,
            }
            cursor += SPEC_HEADER_WORDS;
            let stops_end = cursor + stop_count * STOP_STRIDE;
            let mut prev_offset = -1.0f32;
            for stop_w in words[cursor..stops_end].as_chunks::<STOP_STRIDE>().0 {
                let stop_hdr = stop_w[0];
                if (stop_hdr >> 8) != 0 {
                    return false;
                }
                let offset = f32::from_bits(stop_w[1]);
                let value = f32::from_bits(stop_w[2]);
                if !offset.is_finite()
                    || !(0.0..=1.0).contains(&offset)
                    || offset < prev_offset
                    || !value.is_finite()
                    || !validate_easing_words_pooled(
                        stop_hdr & 0xFF,
                        [stop_w[3], stop_w[4], stop_w[5], stop_w[6]],
                        &mut validator,
                    )
                {
                    return false;
                }
                prev_offset = offset;
            }
            cursor = stops_end;
        }
        cursor == body_len && validator.finish()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> ScrollAnimationsView<'_> {
        ScrollAnimationsView(words.as_slice())
    }
}
