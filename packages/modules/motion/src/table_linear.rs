//! Self-contained trailing stop-pool wire codec for [`EasingCurve::LinearStops`] shared by
//! `Transitions`, `Animations`, `PresenceMotion`, and `ScrollAnimations` flat resources.
//!
//! When no `LinearStops` easing appears in a resource, the trailing pool is empty and the wire
//! encoding stays bit-for-bit identical to the pre-existing format. When one or more
//! `LinearStops` easings appear, each 4-word easing payload stores `[stop_offset, stop_count, 0, 0]`
//! (word offset into the trailing pool and stop count) and the deduplicated `[input_bits,
//! output_bits]` stop pairs are appended after the resource body.

use nativeview_abi::DurationMs;
use nativeview_physics::{EasingCurve, LinearCurve, LinearStop, MAX_LINEAR_STOPS};

use crate::table::{
    decode_non_linear_easing_words, encode_non_linear_easing_words, TransitionProperty,
    TransitionSpec, TRANSITION_STRIDE,
};

/// Wire easing tag for [`EasingCurve::LinearStops`].
pub(crate) const EASING_LINEAR_STOPS: u32 = 8;

/// Maximum trailing linear stop-pool size in `u32` words (`32,768` stops / 256 KiB).
pub(crate) const MAX_LINEAR_POOL_WORDS: usize = 65_536;

#[inline]
fn canon_bits(v: f32) -> u32 {
    if !v.is_finite() || v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() }
}

/// Accumulates deduplicated `[input_bits, output_bits]` word pairs for one `FlatResource` write.
#[derive(Default)]
pub(crate) struct LinearStopPoolWriter {
    words: Vec<u32>,
    entries: Vec<(u32, u32)>,
}

impl LinearStopPoolWriter {
    #[inline]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    #[inline]
    pub(crate) fn words(&self) -> &[u32] {
        &self.words
    }

    /// Encodes `curve` into the trailing pool (reusing an identical earlier entry if present) and
    /// returns the 4-word payload `[stop_offset, stop_count, 0, 0]`.
    pub(crate) fn push_curve(&mut self, curve: LinearCurve) -> [u32; 4] {
        curve.sanitized().with_stops(|stops| {
            let count = stops.len() as u32;
            for &(off, cnt) in &self.entries {
                if cnt == count
                    && stops_match_words(
                        stops,
                        &self.words[off as usize..off as usize + (cnt as usize) * 2],
                    )
                {
                    return [off, cnt, 0, 0];
                }
            }
            let offset = self.words.len() as u32;
            self.words.reserve(stops.len() * 2);
            for s in stops {
                self.words.push(canon_bits(s.input));
                self.words.push(canon_bits(s.output));
            }
            self.entries.push((offset, count));
            [offset, count, 0, 0]
        })
    }
}

#[inline]
fn stops_match_words(stops: &[LinearStop], words: &[u32]) -> bool {
    stops.len() * 2 == words.len()
        && stops
            .iter()
            .zip(words.as_chunks::<2>().0)
            .all(|(s, &[ib, ob])| canon_bits(s.input) == ib && canon_bits(s.output) == ob)
}

/// Validates every word in `slice` as monotonic finite `[input_bits, output_bits]` pairs.
pub(crate) fn validate_linear_stop_words(slice: &[u32]) -> bool {
    let count = slice.len() / 2;
    if !(2..=MAX_LINEAR_STOPS).contains(&count) || !slice.len().is_multiple_of(2) {
        return false;
    }
    let mut prev = f32::NEG_INFINITY;
    for &[in_bits, out_bits] in slice.as_chunks::<2>().0 {
        let input = f32::from_bits(in_bits);
        let output = f32::from_bits(out_bits);
        if !input.is_finite() || !output.is_finite() || input < prev {
            return false;
        }
        prev = input;
    }
    true
}

/// Validates native-endian `[input_f32, output_f32]` pairs directly from raw bytes without
/// heap allocation or alignment assumptions.
fn validate_linear_stop_ne_bytes(slice: &[u8]) -> bool {
    let count = slice.len() / 8;
    if !(2..=MAX_LINEAR_STOPS).contains(&count) || !slice.len().is_multiple_of(8) {
        return false;
    }
    let mut prev = f32::NEG_INFINITY;
    for c in slice.as_chunks::<8>().0 {
        let input = f32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
        let output = f32::from_ne_bytes([c[4], c[5], c[6], c[7]]);
        if !input.is_finite() || !output.is_finite() || input < prev {
            return false;
        }
        prev = input;
    }
    true
}

enum PoolBacking<'a> {
    Words(&'a [u32]),
    NeBytes(&'a [u8]),
}

impl PoolBacking<'_> {
    #[inline]
    fn word_len(&self) -> usize {
        match self {
            Self::Words(w) => w.len(),
            Self::NeBytes(b) => b.len() / 4,
        }
    }

    fn validate_range(&self, offset: usize, word_len: usize) -> bool {
        match self {
            Self::Words(w) => w
                .get(offset..offset + word_len)
                .is_some_and(validate_linear_stop_words),
            Self::NeBytes(b) => {
                let Some(byte_off) = offset.checked_mul(4) else {
                    return false;
                };
                let Some(byte_len) = word_len.checked_mul(4) else {
                    return false;
                };
                let Some(byte_end) = byte_off.checked_add(byte_len) else {
                    return false;
                };
                b.get(byte_off..byte_end)
                    .is_some_and(validate_linear_stop_ne_bytes)
            }
        }
    }
}

/// Inline stack capacity for exact prior-entry boundary checks (zero heap allocations for up to
/// 64 distinct `LinearStops` curves within a single flat resource).
const INLINE_POOL_ENTRIES: usize = 64;

/// Strict zero-allocation (common case) validator for a trailing linear stop pool.
///
/// Enforces:
/// - Even word offsets (every stop is 2 words = `[input_bits, output_bits]`).
/// - Sequential allocation: every new stop table starts at `cursor`, or reuses an **exact**
///   previously validated `(offset, count)` entry (rejecting sub-slices, shifted slices, and
///   cross-entry straddles).
/// - Exact coverage on [`Self::finish`] (`cursor == pool.word_len()`), rejecting both truncated
///   tables and orphan trailing garbage words.
pub(crate) struct LinearStopPoolValidator<'a> {
    backing: PoolBacking<'a>,
    cursor: usize,
    inline_entries: [(u32, u32); INLINE_POOL_ENTRIES],
    inline_len: usize,
    overflow_entries: Option<Vec<(u32, u32)>>,
}

impl<'a> LinearStopPoolValidator<'a> {
    #[inline]
    pub(crate) fn new(pool: &'a [u32]) -> Option<Self> {
        if pool.len() > MAX_LINEAR_POOL_WORDS || !pool.len().is_multiple_of(2) {
            return None;
        }
        Some(Self {
            backing: PoolBacking::Words(pool),
            cursor: 0,
            inline_entries: [(0, 0); INLINE_POOL_ENTRIES],
            inline_len: 0,
            overflow_entries: None,
        })
    }

    /// Creates a validator directly over native-endian trailing stop-pool bytes (zero allocations).
    #[inline]
    pub(crate) fn from_ne_bytes(pool_bytes: &'a [u8]) -> Option<Self> {
        if !pool_bytes.len().is_multiple_of(8) || pool_bytes.len() / 4 > MAX_LINEAR_POOL_WORDS {
            return None;
        }
        Some(Self {
            backing: PoolBacking::NeBytes(pool_bytes),
            cursor: 0,
            inline_entries: [(0, 0); INLINE_POOL_ENTRIES],
            inline_len: 0,
            overflow_entries: None,
        })
    }

    #[inline]
    fn has_prior_entry(&self, entry: (u32, u32)) -> bool {
        // `record_entry` appends entries only when `offset == self.cursor` with `count >= 2`, so
        // `inline_entries[..self.inline_len]` followed by `overflow_entries` is strictly ascending
        // by unique `offset` (`entry.0`) — giving exact `O(log N)` verification.
        let inline = &self.inline_entries[..self.inline_len];
        if let Some(&last_inline) = inline.last()
            && entry.0 <= last_inline.0
        {
            return inline
                .binary_search_by_key(&entry.0, |&(off, _)| off)
                .is_ok_and(|idx| inline[idx] == entry);
        }
        self.overflow_entries.as_ref().is_some_and(|v| {
            v.binary_search_by_key(&entry.0, |&(off, _)| off)
                .is_ok_and(|idx| v[idx] == entry)
        })
    }

    #[inline]
    fn record_entry(&mut self, entry: (u32, u32)) {
        if self.inline_len < INLINE_POOL_ENTRIES {
            self.inline_entries[self.inline_len] = entry;
            self.inline_len += 1;
        } else {
            self.overflow_entries.get_or_insert_with(Vec::new).push(entry);
        }
    }

    pub(crate) fn validate_payload(&mut self, payload: [u32; 4]) -> bool {
        if payload[2] != 0 || payload[3] != 0 {
            return false;
        }
        let offset = payload[0] as usize;
        let count = payload[1] as usize;
        if !offset.is_multiple_of(2) || !(2..=MAX_LINEAR_STOPS).contains(&count) {
            return false;
        }
        let Some(word_len) = count.checked_mul(2) else {
            return false;
        };
        let Some(end) = offset.checked_add(word_len) else {
            return false;
        };
        if end > self.backing.word_len() {
            return false;
        }
        let entry = (payload[0], payload[1]);
        if offset == self.cursor {
            if !self.backing.validate_range(offset, word_len) {
                return false;
            }
            self.cursor = end;
            self.record_entry(entry);
            true
        } else {
            self.has_prior_entry(entry)
        }
    }

    #[inline]
    pub(crate) fn finish(self) -> bool {
        self.cursor == self.backing.word_len()
    }
}

#[inline]
pub(crate) fn encode_easing_words_pooled(
    easing: EasingCurve,
    pool: &mut LinearStopPoolWriter,
) -> (u32, [u32; 4]) {
    if let EasingCurve::LinearStops(curve) = easing.sanitized() {
        (EASING_LINEAR_STOPS, pool.push_curve(curve))
    } else {
        encode_non_linear_easing_words(easing)
    }
}

#[inline]
pub(crate) fn decode_easing_words_pooled(
    tag: u32,
    payload: [u32; 4],
    pool: &[u32],
) -> Option<EasingCurve> {
    if tag != EASING_LINEAR_STOPS {
        return decode_non_linear_easing_words(tag, payload);
    }
    if payload[2] != 0 || payload[3] != 0 {
        return None;
    }
    let offset = payload[0] as usize;
    let count = payload[1] as usize;
    if !offset.is_multiple_of(2) {
        return None;
    }
    let word_len = count.checked_mul(2)?;
    let end = offset.checked_add(word_len)?;
    let slice = pool.get(offset..end)?;
    LinearCurve::intern_words(slice).map(EasingCurve::LinearStops)
}

#[inline]
pub(crate) fn decode_easing_words_bytes_pooled(
    tag: u32,
    payload: [u32; 4],
    pool_bytes: &[u8],
) -> Option<EasingCurve> {
    if tag != EASING_LINEAR_STOPS {
        return decode_non_linear_easing_words(tag, payload);
    }
    if payload[2] != 0 || payload[3] != 0 {
        return None;
    }
    let offset = payload[0] as usize;
    if !offset.is_multiple_of(2) {
        return None;
    }
    let byte_off = offset.checked_mul(4)?;
    let byte_len = (payload[1] as usize).checked_mul(8)?;
    let byte_end = byte_off.checked_add(byte_len)?;
    let slice = pool_bytes.get(byte_off..byte_end)?;
    LinearCurve::intern_ne_bytes(slice).map(EasingCurve::LinearStops)
}

#[inline]
pub(crate) fn validate_easing_words_pooled(
    tag: u32,
    payload: [u32; 4],
    validator: &mut LinearStopPoolValidator<'_>,
) -> bool {
    if tag == EASING_LINEAR_STOPS {
        validator.validate_payload(payload)
    } else {
        decode_non_linear_easing_words(tag, payload).is_some()
    }
}

#[inline]
pub(crate) fn encode_transition_words_pooled(
    t: &TransitionSpec,
    pool: &mut LinearStopPoolWriter,
) -> [u32; TRANSITION_STRIDE] {
    let (tag, payload) = encode_easing_words_pooled(t.easing, pool);
    let hdr = u32::from(t.property as u8) | (tag << 8) | (u32::from(t.reduced_motion_instant) << 16);
    [hdr, t.duration_ms.0, t.delay_ms.0, payload[0], payload[1], payload[2], payload[3]]
}

#[inline]
pub(crate) fn decode_transition_words_pooled(
    w: [u32; TRANSITION_STRIDE],
    pool: &[u32],
) -> Option<TransitionSpec> {
    let hdr = w[0];
    if ((hdr >> 16) & 0xFF) > 1 || (hdr >> 24) != 0 {
        return None;
    }
    let easing = decode_easing_words_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], pool)?;
    Some(TransitionSpec {
        property: TransitionProperty::try_from_word(u32::from(hdr as u8))?,
        duration_ms: DurationMs(w[1]),
        delay_ms: DurationMs(w[2]),
        easing,
        reduced_motion_instant: ((hdr >> 16) & 0xFF) != 0,
    })
}

#[inline]
pub(crate) fn decode_transition_words_bytes_pooled(
    w: [u32; TRANSITION_STRIDE],
    pool_bytes: &[u8],
) -> Option<TransitionSpec> {
    let hdr = w[0];
    if ((hdr >> 16) & 0xFF) > 1 || (hdr >> 24) != 0 {
        return None;
    }
    let easing =
        decode_easing_words_bytes_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], pool_bytes)?;
    Some(TransitionSpec {
        property: TransitionProperty::try_from_word(u32::from(hdr as u8))?,
        duration_ms: DurationMs(w[1]),
        delay_ms: DurationMs(w[2]),
        easing,
        reduced_motion_instant: ((hdr >> 16) & 0xFF) != 0,
    })
}

#[inline]
pub(crate) fn validate_transition_words_pooled(
    w: [u32; TRANSITION_STRIDE],
    validator: &mut LinearStopPoolValidator<'_>,
) -> bool {
    let hdr = w[0];
    TransitionProperty::try_from_word(u32::from(hdr as u8)).is_some()
        && ((hdr >> 16) & 0xFF) <= 1
        && (hdr >> 24) == 0
        && validate_easing_words_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], validator)
}
